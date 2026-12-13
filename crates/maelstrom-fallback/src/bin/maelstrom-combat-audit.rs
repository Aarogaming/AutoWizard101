//! `maelstrom-combat-audit <run folder>... --output <new report.json>`: offline review of saved
//! combat receipts. See [`maelstrom_fallback::combat_receipt_audit`].

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(why) = maelstrom_fallback::combat_receipt_audit::run(&args) {
        eprintln!("{why}");
        std::process::exit(2);
    }
}
