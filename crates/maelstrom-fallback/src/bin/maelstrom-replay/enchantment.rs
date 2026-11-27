//! Stream a saved UI observation log through the same read-only hand planner.
use maelstrom_w101::combat_coach::enchantment::{EnchantmentPlan, HandCard, SHARPEN_FIREBLADE};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

pub(super) fn replay(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut pending: Option<EnchantmentPlan> = None;
    let mut last_tree = None;
    for (index, line) in BufReader::new(File::open(path)?).lines().enumerate() {
        let row: Value = serde_json::from_str(&line?)?;
        let yes = Some(true);
        match row["kind"].as_str() {
            Some("loading") if row["loading"].as_bool() == Some(false) => continue,
            Some("tree") => (),
            _ => {
                pending = None;
                continue;
            }
        }
        let ticks = row["observedUtcTicks"]
            .as_u64()
            .ok_or("missing tree timestamp")?;
        if last_tree.is_some_and(|previous| ticks <= previous || ticks - previous > 15_000_000) {
            pending = None;
        }
        last_tree = Some(ticks);
        let context = &row["combatContext"];
        if row["complete"].as_bool() != yes
            || context["handVisible"].as_bool() != yes
            || context["planningVisible"].as_bool() != yes
        {
            pending = None;
            continue;
        }
        let cards: Vec<HandCard> =
            serde_json::from_value(context["fieldCandidates"]["cards"].clone())?;
        if let Some(plan) = &pending {
            if let Some(result) = plan.verified_result(&cards) {
                println!(
                    "line {}: verified spell {} at {}%; ready for cast advice",
                    index + 1,
                    result.spell_id,
                    result.effects[0].parameter
                );
                return Ok(());
            }
            if !plan.awaiting_result(&cards) {
                pending = None;
            }
        } else if let Some(plan) = SHARPEN_FIREBLADE.plan(&cards) {
            println!(
                "line {}: apply {} to hand card {}; expect {}%",
                index + 1,
                plan.modifier_id,
                plan.target_card_id,
                plan.expected_parameter
            );
            pending = Some(plan);
        }
    }
    Err("no verified enchantment result in this recording".into())
}
