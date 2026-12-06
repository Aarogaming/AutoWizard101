//! `cli_dispatcher`: Interactive CLI command & card REPL for driving Maelstrom end-to-end.
//!
//! Parses human-readable commands (`goto`, `interact`, `card run`, `loop`, `pause`,
//! `resume`, `stop`, `status`) into `PrimitiveCommand`s and `PlatformRuntimeRunner` actions.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.cli.parse",
        inputs: &["command-line"],
        outputs: &["cli-command"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::primitives::{InteractFilter, ObservePredicate, PathTarget, PrimitiveCommand};

/// Parsed CLI command for controlling the Maelstrom runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum CliCommand {
    Attach(String),
    Primitive(PrimitiveCommand),
    RecordStart(String),
    RecordStop,
    RecordSave(String),
    RecordLoad(String),
    Intent(String),
    CombatDeckBuild(String),
    JobDeckBuild(String),
    Replay,
    Pause,
    Resume,
    Stop,
    Status,
    Help,
}

/// Parses a single CLI input line into a `CliCommand`.
pub fn parse_cli_command(line: &str) -> Result<CliCommand, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("Empty command".to_string());
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let verb = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest = parts.next().unwrap_or("").trim();

    match verb.as_str() {
        "attach" => {
            let title = if rest.is_empty() {
                "WizardGraphicalClient"
            } else {
                rest.trim_matches('"')
            };
            Ok(CliCommand::Attach(title.to_string()))
        }
        "goto" => {
            if rest.is_empty() {
                return Err("Usage: goto <zone_or_npc>".to_string());
            }
            Ok(CliCommand::Primitive(PrimitiveCommand::SoftPath(
                PathTarget::Zone(rest.trim_matches('"').to_string()),
            )))
        }
        "interact" => {
            let filter = if rest.is_empty() {
                InteractFilter::AnyPrompt
            } else {
                InteractFilter::Contains(rest.trim_matches('"').to_string())
            };
            Ok(CliCommand::Primitive(PrimitiveCommand::Interact(filter)))
        }
        "card" => {
            let card_name = rest
                .strip_prefix("run")
                .unwrap_or(rest)
                .trim()
                .trim_matches('"');
            if card_name.is_empty() {
                return Err("Usage: card run <card_name>".to_string());
            }
            Ok(CliCommand::Primitive(PrimitiveCommand::RunCard(
                card_name.to_string(),
            )))
        }
        "loop" => {
            let mut lparts = rest.splitn(2, char::is_whitespace);
            let max_iters: u32 = lparts
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| "Usage: loop <max_iterations> <command>".to_string())?;
            let inner_str = lparts.next().unwrap_or("").trim();
            let inner_cmd = parse_cli_command(inner_str)?;
            match inner_cmd {
                CliCommand::Primitive(p) => {
                    Ok(CliCommand::Primitive(PrimitiveCommand::LoopUntil {
                        condition: ObservePredicate::AlwaysTrue,
                        max_iterations: max_iters,
                        body: vec![p],
                    }))
                }
                _ => Err("Loop body must be a primitive or card command".to_string()),
            }
        }
        "pause" => Ok(CliCommand::Pause),
        "resume" => Ok(CliCommand::Resume),
        "record" => {
            if let Some(name) = rest.strip_prefix("start") {
                let session = name.trim().trim_matches('"');
                let final_name = if session.is_empty() {
                    "default"
                } else {
                    session
                };
                Ok(CliCommand::RecordStart(final_name.to_string()))
            } else if rest.eq_ignore_ascii_case("stop") {
                Ok(CliCommand::RecordStop)
            } else if let Some(path) = rest.strip_prefix("save") {
                let p = path.trim().trim_matches('"');
                if p.is_empty() {
                    Err("Usage: record save <path>".to_string())
                } else {
                    Ok(CliCommand::RecordSave(p.to_string()))
                }
            } else if let Some(path) = rest.strip_prefix("load") {
                let p = path.trim().trim_matches('"');
                if p.is_empty() {
                    Err("Usage: record load <path>".to_string())
                } else {
                    Ok(CliCommand::RecordLoad(p.to_string()))
                }
            } else {
                Err("Usage: record start <name> | record stop | record save <path> | record load <path>".to_string())
            }
        }
        "replay" => Ok(CliCommand::Replay),
        "intent" => {
            if rest.is_empty() {
                Err("Usage: intent <amber|...>".to_string())
            } else {
                Ok(CliCommand::Intent(rest.trim_matches('"').to_string()))
            }
        }
        "combat-deck" => {
            let arg = rest
                .strip_prefix("build")
                .unwrap_or(rest)
                .trim()
                .trim_matches('"');
            Ok(CliCommand::CombatDeckBuild(if arg.is_empty() {
                "mob".into()
            } else {
                arg.to_string()
            }))
        }
        "job-deck" => {
            let arg = rest
                .strip_prefix("build")
                .unwrap_or(rest)
                .trim()
                .trim_matches('"');
            Ok(CliCommand::JobDeckBuild(if arg.is_empty() {
                "amber".into()
            } else {
                arg.to_string()
            }))
        }
        "stop" | "quit" | "exit" => Ok(CliCommand::Stop),
        "status" => Ok(CliCommand::Status),
        "help" | "?" => Ok(CliCommand::Help),
        other => Err(format!(
            "Unknown command '{}'. Type 'help' for available commands.",
            other
        )),
    }
}

/// Returns the CLI help banner.
pub fn cli_help_text() -> &'static str {
    "Maelstrom CLI Commands:\n\
     \x20 attach [window_title]       Attach to Wizard101 window (default: WizardGraphicalClient)\n\
     \x20 goto <zone_or_npc>          Soft-path to a zone or NPC\n\
     \x20 interact [prompt_filter]    Interact with world prompt (Crown-vetoed)\n\
     \x20 card run <card_name>        Execute a prebuilt Spellbook card\n\
     \x20 loop <N> <command>          Repeat a primitive/card command up to N times\n\
     \x20 status                      Print engine, supervisor, and subsystem telemetry\n\
     \x20 pause | resume | stop       Supervisory control & fail-safe key release\n\
     \x20 help                        Show this help"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_goto_and_interact() {
        assert_eq!(
            parse_cli_command("goto \"Unicorn Way\"").unwrap(),
            CliCommand::Primitive(PrimitiveCommand::SoftPath(PathTarget::Zone(
                "Unicorn Way".into()
            )))
        );
        assert_eq!(
            parse_cli_command("interact Lotus").unwrap(),
            CliCommand::Primitive(PrimitiveCommand::Interact(InteractFilter::Contains(
                "Lotus".into()
            )))
        );
    }

    #[test]
    fn test_parse_card_and_loop() {
        assert_eq!(
            parse_cli_command("card run \"Mob AoE\"").unwrap(),
            CliCommand::Primitive(PrimitiveCommand::RunCard("Mob AoE".into()))
        );
        let looped = parse_cli_command("loop 5 interact").unwrap();
        assert!(matches!(
            looped,
            CliCommand::Primitive(PrimitiveCommand::LoopUntil {
                max_iterations: 5,
                ..
            })
        ));
    }

    #[test]
    fn test_parse_control_commands() {
        assert_eq!(parse_cli_command("pause").unwrap(), CliCommand::Pause);
        assert_eq!(parse_cli_command("resume").unwrap(), CliCommand::Resume);
        assert_eq!(parse_cli_command("stop").unwrap(), CliCommand::Stop);
        assert_eq!(parse_cli_command("status").unwrap(), CliCommand::Status);
    }
}
