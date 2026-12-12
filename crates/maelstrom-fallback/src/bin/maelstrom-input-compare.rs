//! `maelstrom-input-compare <input_log> <predictions> [--tolerance-ms <n>] [--include-injected]`:
//! offline score of predicted presses. See [`maelstrom_fallback::input_comparison`].

/// Default matching window in milliseconds.
const TOLERANCE_MS: f64 = 150.0;
const USAGE: &str = "usage: maelstrom-input-compare <input_log> <predictions> [--tolerance-ms <n>] [--include-injected]";

fn run(args: &[String]) -> Result<String, String> {
    let mut files = Vec::new();
    let (mut tolerance, mut include_injected) = (TOLERANCE_MS, false);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--include-injected" => include_injected = true,
            "--tolerance-ms" => {
                tolerance = words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
            }
            option if option.starts_with("--") => return Err(USAGE.into()),
            file => files.push(std::path::Path::new(file)),
        }
    }
    let [input, predictions] = files[..] else {
        return Err(USAGE.into());
    };
    let report = maelstrom_fallback::input_comparison::compare(
        input,
        predictions,
        tolerance,
        include_injected,
    )?;
    serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => println!("{text}"),
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    }
}
