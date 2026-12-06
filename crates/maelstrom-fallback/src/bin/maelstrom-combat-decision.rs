//! `maelstrom-combat-decision --observation <json> --decision <json>`: offline join of a combat
//! decision with a reader observation. Exit 0 all checks pass, 1 a check fails, 2 bad input. See
//! [`maelstrom_fallback::combat_decision_check`].

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let printed = maelstrom_fallback::combat_decision_check::run(&args).and_then(|verdict| {
        let text = serde_json::to_string_pretty(&verdict).map_err(|e| e.to_string())?;
        println!("{text}");
        Ok(verdict.ok)
    });
    match printed {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(why) => {
            eprintln!("ERROR: {why}");
            std::process::exit(2);
        }
    }
}
