//! Offline pet talent totals:
//! `maelstrom-pet-talents [--strength N] [--intellect N] [--agility N] [--will N] [--power N] TALENT...`
//! Prints one `kind<TAB>school<TAB>amount` line per total.

use std::process::ExitCode;

use maelstrom_w101::pet_talent_calculator::{pool_summary, PetAttributes};

fn run(args: &[String]) -> Result<String, String> {
    let mut pet = PetAttributes::default();
    let mut names = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let slot = match arg.as_str() {
            "--strength" => &mut pet.strength,
            "--intellect" => &mut pet.intellect,
            "--agility" => &mut pet.agility,
            "--will" => &mut pet.will,
            "--power" => &mut pet.power,
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            name => {
                names.push(name);
                continue;
            }
        };
        let text = rest.next().ok_or_else(|| format!("{arg} needs a number"))?;
        *slot = text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| format!("{arg} needs a non-negative number, got '{text}'"))?;
    }
    if names.is_empty() {
        return Err("name at least one talent".into());
    }
    let totals = pool_summary(&names, &pet).map_err(|name| format!("unknown talent '{name}'"))?;
    Ok(totals
        .iter()
        .map(|((kind, school), amount)| format!("{kind}\t{school}\t{amount:.2}\n"))
        .collect())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
