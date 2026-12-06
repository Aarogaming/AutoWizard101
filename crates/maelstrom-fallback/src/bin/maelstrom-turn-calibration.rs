//! `maelstrom-turn-calibration <encounter folder>`: offline turn-observation coverage of a saved
//! recording. See [`maelstrom_fallback::turn_calibration`].

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [session] = args.as_slice() else {
        eprintln!("usage: maelstrom-turn-calibration <encounter folder>");
        std::process::exit(2);
    };
    let printed = maelstrom_fallback::turn_calibration::report(std::path::Path::new(session))
        .and_then(|report| serde_json::to_string_pretty(&report).map_err(|e| e.to_string()));
    match printed {
        Ok(text) => println!("{text}"),
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    }
}
