//! Offline planner for native Wizard101 goal cards. Plans are evidence for review.

use maelstrom_core::primitives::PrimitiveCommand;
use maelstrom_w101::intent_decomposer::{GoalIntent, IntentDecomposer, WizardProfile};
use serde::Deserialize;
use serde_json::{json, Value};
use std::error::Error;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};

const CATALOG: &str =
    include_str!("../../../../ProjectMaelstrom/ProjectMaelstrom/Resources/W101GoalCards.json");
const MAX_REQUEST: u64 = 16_384;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoalCard {
    id: String,
    intent: String,
    parameter_label: Option<String>,
    choices: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlanRequest {
    goal_id: String,
    parameter: Option<String>,
    profile: WizardProfile,
}

fn plan(request: PlanRequest) -> Result<Value, Box<dyn Error>> {
    let cards: Vec<GoalCard> = serde_json::from_str(CATALOG)?;
    let goal = cards
        .iter()
        .find(|card| card.id == request.goal_id)
        .ok_or("Unknown goal card ID.")?;
    if request.profile.level == 0 {
        return Err("The saved wizard profile must have a positive level.".into());
    }
    let intent = match (goal.parameter_label.as_ref(), request.parameter.as_deref()) {
        (None, None) => Value::String(goal.intent.clone()),
        (Some(_), Some(value))
            if !value.trim().is_empty()
                && value.len() <= 160
                && !value.chars().any(char::is_control)
                && goal
                    .choices
                    .as_ref()
                    .is_none_or(|choices| choices.iter().any(|choice| choice == value)) =>
        {
            json!({ (goal.intent.as_str()): value })
        }
        _ => return Err("The selected goal has a missing or invalid parameter.".into()),
    };
    let intent: GoalIntent = match intent {
        Value::String(name) if name == "CollectAmber" => GoalIntent::CollectAmber,
        Value::String(name) => GoalIntent::Custom(name),
        Value::Object(map) if map.len() == 1 => {
            let (key, value) = map.into_iter().next().unwrap();
            let value = value.as_str().unwrap_or_default().to_string();
            if key == "CollectAmber" {
                GoalIntent::CollectAmber
            } else {
                GoalIntent::Custom(value)
            }
        }
        _ => return Err("The selected goal has an unsupported intent shape.".into()),
    };
    let commands = match intent {
        GoalIntent::CollectAmber => IntentDecomposer::decompose_amber(&request.profile).commands,
        GoalIntent::Custom(_) => Vec::new(),
    };
    let references: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            PrimitiveCommand::RunCard(id) => Some(id.as_str()),
            _ => None,
        })
        .collect();
    Ok(json!({
        "schemaVersion": 1,
        "goalId": goal.id,
        "intent": intent,
        "commands": commands,
        "referencedCardIds": references,
        "dispatches": 0,
        "liveQualified": false,
        "qualification": "Offline proposal. Verify routes, eligibility and action bindings before use."
    }))
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--help") {
        println!("Usage: maelstrom-goal-plan <request.json> <new-plan.json>");
        return Ok(());
    }
    let [input, output] = args.as_slice() else {
        return Err("Usage: maelstrom-goal-plan <request.json> <new-plan.json>".into());
    };
    let mut bytes = Vec::new();
    File::open(input)?
        .take(MAX_REQUEST + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_REQUEST {
        return Err("Goal request exceeds the size limit.".into());
    }
    let report = plan(serde_json::from_slice(&bytes)?)?;
    let output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    let mut writer = io::BufWriter::new(output);
    serde_json::to_writer_pretty(&mut writer, &report)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Goal plan rejected: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn all_contributor_goals_produce_plans_without_dispatch() {
        let cards: Vec<GoalCard> = serde_json::from_str(CATALOG).unwrap();
        let expected: BTreeSet<_> = [
            "CollectAmber",
            "CollectSpellements",
            "CollectReagent",
            "CraftSpell",
            "FarmGold",
            "TrainPetToMega",
            "MaintainEstateGarden",
            "FarmGearTier",
            "DailyAssignments",
            "TeamUpAssist",
            "UnlockSchoolSpells",
            "AdvanceQuestChain",
            "Deckathalon",
            "BeastmoonHunt",
            "BossCheatCounter",
            "ArchmasterySwitch",
            "FeedGearToPet",
            "SharedBankDeposit",
            "Custom",
        ]
        .into_iter()
        .collect();
        assert_eq!(cards.len(), expected.len());
        assert_eq!(
            cards
                .iter()
                .map(|card| card.intent.as_str())
                .collect::<BTreeSet<_>>(),
            expected
        );
        assert_eq!(
            cards
                .iter()
                .map(|card| &card.id)
                .collect::<BTreeSet<_>>()
                .len(),
            cards.len()
        );
        for card in cards {
            let result = plan(PlanRequest {
                goal_id: card.id.clone(),
                parameter: card.parameter_label.map(|_| {
                    card.choices
                        .map_or("Example".into(), |choices| choices[0].clone())
                }),
                profile: WizardProfile::default(),
            })
            .unwrap();
            assert_eq!(result["goalId"], card.id);
            assert_eq!(result["dispatches"], 0);
            assert_eq!(result["liveQualified"], false);
            // Goals without a registered decomposer return an empty candidate plan;
            // the gate that matters here is that no dispatch or live claim is produced.
            assert!(result["commands"].as_array().unwrap().len() <= 8);
        }
    }

    #[test]
    fn rejects_missing_or_invalid_goal_parameters() {
        for parameter in [None, Some("Shadow".into()), Some("Fire\n".into())] {
            assert!(plan(PlanRequest {
                goal_id: "w101.goal.archmastery".into(),
                parameter,
                profile: WizardProfile::default(),
            })
            .is_err());
        }
    }
}
