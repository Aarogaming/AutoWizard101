//! `maelstrom-agent-token`: onboard or re-mint one local agent credential.
//!
//! Bootstrap-only: reads OS random bytes, hashes the bearer secret, upserts one agent entry in the
//! loopback bridge config and writes the secret to an ACL-restricted file. It never opens the bridge,
//! the host pipe, a game process, capture or input. All config transformations are pure and tested.

#[path = "../../tests/support/agent_credentials.rs"]
mod agent_credentials;

use agent_credentials::{parse_privilege, safe_secret_name, upsert_agent};
use std::path::PathBuf;
use std::process::Command;

fn usage() -> String {
    String::from(
        "usage: maelstrom-agent-token --config PATH --secret-dir DIR --add AGENT_ID \
--privilege observe|propose|guarded-actuate",
    )
}

fn parse_args() -> Result<(PathBuf, PathBuf, String, String), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config: Option<PathBuf> = None;
    let mut secret_dir: Option<PathBuf> = None;
    let mut agent: Option<String> = None;
    let mut privilege: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let key = args[index].as_str();
        let value = args
            .get(index + 1)
            .ok_or_else(|| format!("{key} needs a value"))?;
        match key {
            "--config" => config = Some(PathBuf::from(value)),
            "--secret-dir" => secret_dir = Some(PathBuf::from(value)),
            "--add" => agent = Some(value.clone()),
            "--privilege" => privilege = Some(value.clone()),
            _ => return Err(format!("unexpected argument '{key}'")),
        }
        index += 2;
    }
    Ok((
        config.ok_or_else(|| String::from("--config is required"))?,
        secret_dir.ok_or_else(|| String::from("--secret-dir is required"))?,
        agent.ok_or_else(|| String::from("--add is required"))?,
        privilege.ok_or_else(|| String::from("--privilege is required"))?,
    ))
}

#[cfg(windows)]
#[allow(non_snake_case)]
mod win_random {
    #[link(name = "advapi32")]
    extern "system" {
        /// RtlGenRandom: BOOLEAN return, writable buffer, byte length.
        fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
    }

    /// Fills `bytes` with OS random data. Kept as direct FFI because this crate's `windows`
    /// feature set is owned by another lane and must not be edited here.
    pub fn fill(bytes: &mut [u8]) -> Result<(), String> {
        // SAFETY: `bytes` is a valid writable slice of at most u32::MAX bytes; RtlGenRandom writes
        // exactly `bytes.len()` bytes and touches no window, lease or input state.
        let ok = unsafe { SystemFunction036(bytes.as_mut_ptr(), bytes.len() as u32) };
        if ok == 0 {
            Err(String::from("RtlGenRandom failed"))
        } else {
            Ok(())
        }
    }
}

#[cfg(windows)]
fn random_hex_32() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    win_random::fill(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
fn random_hex_32() -> Result<String, String> {
    Err(String::from("agent token minting is Windows-only"))
}

fn restrict_to_current_user(path: &std::path::Path) -> Result<(), String> {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| String::from("UnknownUser"));
    let domain = std::env::var("USERDOMAIN").unwrap_or_else(|_| user.clone());
    let grant = format!("{domain}\\{user}:F");
    let status = Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant", &grant])
        .status()
        .map_err(|e| format!("icacls: {e}"))?;
    if !status.success() {
        return Err(format!("icacls failed for '{}'", path.display()));
    }
    Ok(())
}

fn main() {
    let (config_path, secret_dir, agent_id, privilege_word) = match parse_args() {
        Ok(args) => args,
        Err(err) => {
            eprintln!("ERROR: {err}\n{}", usage());
            std::process::exit(2);
        }
    };
    let privilege = match parse_privilege(&privilege_word) {
        Ok(privilege) => privilege,
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(2);
        }
    };
    let secret_name = match safe_secret_name(&agent_id) {
        Ok(name) => name,
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(2);
        }
    };
    let existing = match std::fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!(
                "ERROR: read bridge config '{}': {err}",
                config_path.display()
            );
            std::process::exit(2);
        }
    };
    let secret = match random_hex_32() {
        Ok(secret) => secret,
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(1);
        }
    };
    let digest = maelstrom_core::virtual_patch::sha256_hex(secret.as_bytes());
    let updated = match upsert_agent(&existing, &agent_id, &digest, privilege) {
        Ok(updated) => updated,
        Err(err) => {
            eprintln!("ERROR: {err}");
            std::process::exit(2);
        }
    };
    if let Err(err) = std::fs::create_dir_all(&secret_dir) {
        eprintln!("ERROR: create secret dir '{}': {err}", secret_dir.display());
        std::process::exit(1);
    }
    let secret_path = secret_dir.join(format!("{secret_name}.secret"));
    if let Err(err) = std::fs::write(&secret_path, &secret) {
        eprintln!("ERROR: write secret '{}': {err}", secret_path.display());
        std::process::exit(1);
    }
    if let Err(err) = restrict_to_current_user(&secret_path) {
        eprintln!("ERROR: {err}");
        std::process::exit(1);
    }
    if let Err(err) = std::fs::write(&config_path, &updated) {
        eprintln!(
            "ERROR: write bridge config '{}': {err}",
            config_path.display()
        );
        std::process::exit(1);
    }
    let receipt = serde_json::json!({
        "schema_version": 1,
        "agent_id": agent_id,
        "privilege": privilege.config_name(),
        "token_sha256_prefix": &digest[..12],
        "secret_file": secret_path.to_string_lossy(),
        "config": config_path.to_string_lossy(),
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&receipt).unwrap_or_default()
    );
}
