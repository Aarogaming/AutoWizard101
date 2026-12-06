use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, error::Error, fs, path::Path, time::Duration};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Job = (String, String, String);

fn jobs(input: &str) -> Result<BTreeMap<String, Job>> {
    let mut jobs = BTreeMap::new();
    let mut section: Option<(&str, Vec<&str>)> = None;
    for line in input
        .trim_start_matches('\u{feff}')
        .lines()
        .chain(["## P-0"])
    {
        let heading = line.strip_prefix("## ").and_then(|s| {
            let digits = s
                .strip_prefix("P-")?
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            let tail = &s[2 + digits..];
            (digits > 0 && !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
                .then_some(s)
        });
        if let Some(title) = heading {
            if let Some((prev, lines)) = section.take() {
                let id = &prev[..2 + prev[2..].bytes().take_while(u8::is_ascii_digit).count()];
                let body = lines.join("\n");
                let stage = lines
                    .iter()
                    .find_map(|l| {
                        l.strip_prefix("Stage: ")
                            .and_then(|s| s.split_whitespace().next())
                    })
                    .ok_or("missing stage")?;
                let spec = body.split("Codex result:").next().unwrap().trim();
                let rev = format!("{:x}", Sha256::digest(spec.as_bytes()));
                if jobs
                    .insert(id.into(), (prev.trim().into(), stage.into(), rev))
                    .is_some()
                {
                    return Err("duplicate job".into());
                }
            }
            section = Some((title, Vec::new()));
        } else if let Some((_, lines)) = section.as_mut() {
            lines.push(line);
        }
    }
    if jobs.is_empty() {
        return Err("empty pipeline".into());
    }
    Ok(jobs)
}

fn run() -> Result<Value> {
    let mut args = env::args().skip(1);
    let op = args.next().ok_or("expected operation")?;
    let repo = args
        .next()
        .ok_or("expected canonical checkout or disposable snapshot root")?;
    let path = Path::new(&repo).join(".local/repo-ops/queue.sqlite3");
    if op == "snapshot" {
        let dest = args.next().ok_or("expected fresh destination")?;
        if Path::new(&dest).exists() {
            return Err("destination already exists".into());
        }
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute("VACUUM INTO ?1", [dest])?;
        return Ok(json!({"snapshot":true}));
    }
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::from_secs(10))?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = jobs(&fs::read_to_string(
        Path::new(&repo).join("docs/coordination/PIPELINE.md"),
    )?)?;
    for (id, (title, stage, rev)) in &current {
        let changed=tx.execute("INSERT INTO jobs(id,title,stage,rev) VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET title=excluded.title,stage=excluded.stage,rev=excluded.rev WHERE jobs.stage<>excluded.stage OR jobs.rev<>excluded.rev",params![id,title,stage,rev])?;
        if changed > 0 {
            tx.execute(
                "INSERT INTO events(event,id,rev,detail) VALUES('sync',?,?,?)",
                params![id, rev, stage],
            )?;
        }
    }
    let stored = tx
        .prepare("SELECT id,rev FROM jobs WHERE stage!='removed'")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, rev) in stored {
        if !current.contains_key(&id) {
            tx.execute("UPDATE jobs SET stage='removed' WHERE id=?", [&id])?;
            tx.execute(
                "INSERT INTO events(event,id,rev) VALUES('removed',?,?)",
                params![id, rev],
            )?;
        }
    }
    let lease: Option<(String, String, String, String)> = tx
        .query_row(
            "SELECT id,rev,owner,token FROM lease WHERE resource='live-controller'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let ready=tx.prepare("SELECT j.id,j.rev FROM jobs j WHERE stage='ready-for-live' AND NOT EXISTS(SELECT 1 FROM events e WHERE e.id=j.id AND e.rev=j.rev AND e.event='finish') ORDER BY CAST(substr(j.id,3) AS INTEGER)")?.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let result = match op.as_str() {
        "history" => {
            let rows=tx.prepare("SELECT seq,at,event,id,rev,owner,detail FROM events ORDER BY seq")?.query_map([],|r|Ok(json!({"seq":r.get::<_,i64>(0)?,"at":r.get::<_,String>(1)?,"event":r.get::<_,String>(2)?,"id":r.get::<_,String>(3)?,"rev":r.get::<_,String>(4)?,"owner":r.get::<_,Option<String>>(5)?,"detail":r.get::<_,Option<String>>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            json!(rows)
        }
        "list" => {
            json!({"ready":ready.iter().filter(|(id,_)|lease.as_ref().is_none_or(|l|l.0!=*id)).map(|(id,rev)|json!({"id":id,"rev":rev,"title":current[id].0,"stage":current[id].1})).collect::<Vec<_>>(),"controller":lease.map(|(id,rev,owner,_)|json!({ "id":id,"owner":owner,"rev":rev}))})
        }
        "claim" => {
            let id = args.next().ok_or("expected item")?;
            let owner = args
                .next()
                .filter(|s| !s.trim().is_empty())
                .ok_or("expected owner")?;
            let (_, rev) = ready
                .iter()
                .find(|(key, _)| *key == id)
                .ok_or("item unavailable")?;
            if lease.is_some() {
                return Err("controller busy".into());
            }
            let token: String =
                tx.query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))?;
            tx.execute(
                "INSERT INTO lease(resource,id,rev,owner,token) VALUES('live-controller',?,?,?,?)",
                params![id, rev, owner, token],
            )?;
            tx.execute(
                "INSERT INTO events(event,id,rev,owner) VALUES('claim',?,?,?)",
                params![id, rev, owner],
            )?;
            json!({"item":id,"revision":rev,"token":token})
        }
        "recover" | "release" | "finish" => {
            let owner = args.next().ok_or("expected owner")?;
            let mut token = String::new();
            std::io::stdin().read_line(&mut token)?;
            let (id, rev, held_by, secret) = lease.ok_or("no reservation")?;
            if owner != held_by || token.trim_end() != secret {
                return Err("lease mismatch".into());
            }
            let eligible = current
                .get(&id)
                .is_some_and(|j| j.1 == "ready-for-live" && j.2 == rev);
            if op == "recover" {
                json!({"item":id,"revision":rev,"owner":owner,"eligible":eligible})
            } else {
                let receipt = args.next();
                if op == "finish"
                    && (!eligible || receipt.as_deref().unwrap_or("").trim().is_empty())
                {
                    return Err("receipt required or handoff changed".into());
                }
                tx.execute(
                    "INSERT INTO events(event,id,rev,owner,detail) VALUES(?,?,?,?,?)",
                    params![op, id, rev, owner, receipt],
                )?;
                tx.execute(
                    "DELETE FROM lease WHERE resource='live-controller' AND token=?",
                    [secret],
                )?;
                json!({"item":id,"event":op,"receipt":receipt})
            }
        }
        _ => return Err("unsupported operation".into()),
    };
    tx.commit()?;
    Ok(result)
}
fn main() {
    match run() {
        Ok(result) => println!("{result}"),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1)
        }
    }
}
