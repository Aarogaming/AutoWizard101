//! `cli_session`: Interactive CLI session executor bridging `CliCommand`s and
//! `PrimitiveCommand`s directly to `PlatformRuntimeRunner`.

use maelstrom_core::mimicry::{GenericAutoCardSynthesizer, GenericDemonstrationTrace};
use maelstrom_core::primitives::{InteractPrimitive, PrimitiveCommand};
use maelstrom_core::safety_veto::SafetyVetoFilter;

use crate::cli_dispatcher::{cli_help_text, parse_cli_command, CliCommand};
use crate::platform_runner::{PlatformCycleReport, PlatformRuntimeRunner};

/// Execution output returned after running or stepping a CLI command.
#[derive(Debug, Clone, PartialEq)]
pub struct CliExecutionReport {
    pub output_text: String,
    pub should_exit: bool,
    pub cycle_report: Option<PlatformCycleReport>,
}

/// Stateful CLI session executor that drives `PlatformRuntimeRunner` from text commands.
#[derive(Debug, Default)]
pub struct CliSessionExecutor {
    active_interact: Option<InteractPrimitive>,
    active_loop: Option<(u32, u32, PrimitiveCommand)>,
    recording_trace: Option<GenericDemonstrationTrace>,
    last_synthesized_cards: Vec<PrimitiveCommand>,
    safety_veto: SafetyVetoFilter,
}

impl CliSessionExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a live or replayed input + observation sample into the active demonstration trace
    /// when `record start` is active. Returns `true` if recorded, `false` if not recording.
    pub fn record_input_observation(
        &mut self,
        timestamp_ms: f64,
        event: maelstrom_core::InputEvent,
        observation: maelstrom_core::mimicry::ObservationSnapshot,
    ) -> bool {
        if let Some(ref mut trace) = self.recording_trace {
            trace.record(timestamp_ms, event, observation);
            true
        } else {
            false
        }
    }

    /// Parses and executes a single CLI command line against `runner`.
    pub fn execute_line(
        &mut self,
        runner: &mut PlatformRuntimeRunner,
        line: &str,
        now_ms: f64,
    ) -> Result<CliExecutionReport, String> {
        let cmd = parse_cli_command(line)?;
        match cmd {
            CliCommand::Help => Ok(CliExecutionReport {
                output_text: cli_help_text().to_string(),
                should_exit: false,
                cycle_report: None,
            }),
            CliCommand::Attach(title) => {
                let res = runner.attach();
                let msg = match res {
                    Ok(hwnd) => format!("Attached to '{}' (hwnd=0x{:X})", title, hwnd),
                    Err(e) => format!("Attach failed for '{}': {:?}", title, e),
                };
                Ok(CliExecutionReport {
                    output_text: msg,
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::Pause => {
                runner.engine_mut().supervisor_mut().stop(now_ms);
                Ok(CliExecutionReport {
                    output_text: "Supervisor paused; held inputs released.".to_string(),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::Resume => {
                runner.engine_mut().supervisor_mut().start(now_ms);
                Ok(CliExecutionReport {
                    output_text: "Supervisor resumed.".to_string(),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::RecordStart(name) => {
                self.recording_trace = Some(GenericDemonstrationTrace::new(&name));
                Ok(CliExecutionReport {
                    output_text: format!("Recording demonstration '{}' started.", name),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::RecordStop => {
                let Some(trace) = self.recording_trace.take() else {
                    return Err("No active recording.".to_string());
                };
                let cards = GenericAutoCardSynthesizer::decompose_to_primitives(&trace);
                let count = cards.len();
                self.last_synthesized_cards = cards;
                Ok(CliExecutionReport {
                    output_text: format!(
                        "Recording '{}' stopped; synthesized {} primitive card(s).",
                        trace.session_name, count
                    ),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::RecordSave(path) => {
                let mut lines = Vec::with_capacity(self.last_synthesized_cards.len());
                for c in &self.last_synthesized_cards {
                    match c {
                        PrimitiveCommand::SoftPath(
                            maelstrom_core::primitives::PathTarget::Zone(z),
                        ) => {
                            lines.push(format!("goto \"{}\"", z));
                        }
                        PrimitiveCommand::Interact(_) => lines.push("interact".to_string()),
                        PrimitiveCommand::RunCard(name) => {
                            lines.push(format!("card run \"{}\"", name))
                        }
                        _ => {}
                    }
                }
                std::fs::write(&path, lines.join("\n"))
                    .map_err(|e| format!("Write error: {}", e))?;
                Ok(CliExecutionReport {
                    output_text: format!(
                        "Saved {} synthesized card(s) to '{}'.",
                        lines.len(),
                        path
                    ),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::RecordLoad(path) => {
                let data =
                    std::fs::read_to_string(&path).map_err(|e| format!("Read error: {}", e))?;
                let mut cards = Vec::new();
                for l in data.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    if let Ok(CliCommand::Primitive(p)) = parse_cli_command(l) {
                        cards.push(p);
                    }
                }
                let count = cards.len();
                self.last_synthesized_cards = cards;
                Ok(CliExecutionReport {
                    output_text: format!("Loaded {} synthesized card(s) from '{}'.", count, path),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::Replay => {
                if self.last_synthesized_cards.is_empty() {
                    return Err("No synthesized cards available to replay.".to_string());
                }
                let first = self.last_synthesized_cards[0].clone();
                let mut out = self.execute_primitive(runner, first, now_ms)?;
                out.output_text = format!(
                    "Replaying {} card(s): {}",
                    self.last_synthesized_cards.len(),
                    out.output_text
                );
                Ok(out)
            }
            CliCommand::Intent(goal) => {
                if goal.eq_ignore_ascii_case("amber") {
                    let profile = maelstrom_w101::intent_decomposer::WizardProfile::default();
                    let plan = maelstrom_w101::intent_decomposer::IntentDecomposer::decompose_amber(
                        &profile,
                    );
                    let count = plan.commands.len();
                    self.last_synthesized_cards = plan.commands;
                    Ok(CliExecutionReport {
                        output_text: format!(
                            "Intent 'amber' decomposed to {:?} ({} step(s) queued; run 'replay' to start).",
                            plan.selected_tier, count
                        ),
                        should_exit: false,
                        cycle_report: None,
                    })
                } else if goal.eq_ignore_ascii_case("combat-farm") {
                    // One card that starts the existing combat_farming_loop subsystem on replay.
                    self.last_synthesized_cards =
                        vec![PrimitiveCommand::RunCard("combat_farming_loop".into())];
                    Ok(CliExecutionReport {
                        output_text: "Intent 'combat-farm' decomposed (1 step(s) queued; run 'replay' to start).".to_string(),
                        should_exit: false,
                        cycle_report: None,
                    })
                } else if goal.eq_ignore_ascii_case("spellements") {
                    // No decomposition has been written for this goal yet: queue nothing rather than guess.
                    self.last_synthesized_cards = Vec::new();
                    Ok(CliExecutionReport {
                        output_text: format!(
                            "Intent '{}' has no qualified decomposition yet; nothing queued.",
                            goal
                        ),
                        should_exit: false,
                        cycle_report: None,
                    })
                } else {
                    Err(format!("Unknown intent '{}'. Try 'intent amber', 'intent spellements', or 'intent combat-farm'.", goal))
                }
            }
            CliCommand::Stop => {
                let ev = runner.engine_mut().emergency_stop(now_ms);

                self.active_interact = None;
                self.active_loop = None;
                Ok(CliExecutionReport {
                    output_text: format!("Emergency stop executed ({} release events).", ev.len()),
                    should_exit: true,
                    cycle_report: None,
                })
            }
            CliCommand::Status => {
                let rep = runner.tick(now_ms, None, &[], None, None, None, None, false, true);
                let sub_count = runner.engine().subsystem_telemetry().len();
                let msg = format!(
                    "State={:?} | Supervisor={:?} | Zone='{}' | Subsystems={} | Clean={}",
                    rep.engine_state,
                    rep.supervisor_state,
                    rep.current_zone,
                    sub_count,
                    rep.is_clean
                );
                Ok(CliExecutionReport {
                    output_text: msg,
                    should_exit: false,
                    cycle_report: Some(rep),
                })
            }
            CliCommand::CombatDeckBuild(tag_str) => {
                use maelstrom_core::goap::DeckProfileTag;
                use maelstrom_w101::combat_deck_builder::CombatDeckBuilder;
                use maelstrom_w101::intent_decomposer::WizardProfile;
                let tag = match tag_str.to_ascii_lowercase().as_str() {
                    "boss" => DeckProfileTag::BossFeint,
                    "prism" => DeckProfileTag::SchoolPrism,
                    _ => DeckProfileTag::MobAoE,
                };
                let deck = CombatDeckBuilder::build_for(&WizardProfile::default(), tag);
                Ok(CliExecutionReport {
                    output_text: format!(
                        "Combat deck '{:?}' built ({} card entries).",
                        tag,
                        deck.main_deck.len()
                    ),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::JobDeckBuild(goal) => {
                use maelstrom_w101::intent_decomposer::{
                    GoalIntent, IntentDecomposer, WizardProfile,
                };
                let cmds = IntentDecomposer::decompose(
                    &GoalIntent::Custom(goal.clone()),
                    &WizardProfile::default(),
                );
                let count = cmds.len();
                self.last_synthesized_cards = cmds;
                Ok(CliExecutionReport {
                    output_text: format!("Job deck '{}' built ({} card(s)).", goal, count),
                    should_exit: false,
                    cycle_report: None,
                })
            }
            CliCommand::Primitive(prim) => self.execute_primitive(runner, prim, now_ms),
        }
    }

    fn execute_primitive(
        &mut self,
        runner: &mut PlatformRuntimeRunner,
        prim: PrimitiveCommand,
        now_ms: f64,
    ) -> Result<CliExecutionReport, String> {
        match prim {
            PrimitiveCommand::SoftPath(target) => {
                let maelstrom_core::primitives::PathTarget::Zone(destination) = target else {
                    return Err(format!("No route resolver for {target:?}"));
                };
                let plan = runner.route_to(&destination, now_ms)?;
                let msg = format!("Route to {destination} planned ({} hops).", plan.hops.len());
                Ok(CliExecutionReport {
                    output_text: msg,
                    should_exit: false,
                    cycle_report: None,
                })
            }
            PrimitiveCommand::Interact(filter) => {
                let mut interact = InteractPrimitive::new(filter.clone());
                let rep = runner.tick(now_ms, None, &[], None, None, None, None, false, true);
                let prompt = rep.visual.prompt_text.as_ref().map(|b| b.as_str());
                let ev = interact.step(
                    prompt,
                    runner.engine().supervisor(),
                    &mut self.safety_veto,
                    true,
                );
                let msg = format!(
                    "Interact({:?}) -> {:?} ({} events).",
                    filter,
                    interact.phase,
                    ev.len()
                );
                self.active_interact = Some(interact);
                Ok(CliExecutionReport {
                    output_text: msg,
                    should_exit: false,
                    cycle_report: Some(rep),
                })
            }
            PrimitiveCommand::RunCard(name) => {
                if let Some(idx) = name
                    .strip_prefix("auto_card_")
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1))
                {
                    if let Some(cmd) = self.last_synthesized_cards.get(idx).cloned() {
                        let mut out = self.execute_primitive(runner, cmd, now_ms)?;
                        out.output_text =
                            format!("Executed synthesized card '{}': {}", name, out.output_text);
                        return Ok(out);
                    }
                }
                if name == "combat_farming_loop" {
                    runner.start_combat_farming(None);
                }
                let rep = runner.tick(now_ms, None, &[], None, None, None, None, false, true);
                Ok(CliExecutionReport {
                    output_text: format!(
                        "Card '{}' dispatched (state={:?}).",
                        name, rep.engine_state
                    ),
                    should_exit: false,
                    cycle_report: Some(rep),
                })
            }
            PrimitiveCommand::WaitUntil(pred) => Ok(CliExecutionReport {
                output_text: format!("Waiting until predicate {:?}.", pred),
                should_exit: false,
                cycle_report: None,
            }),
            PrimitiveCommand::LoopUntil {
                condition,
                max_iterations,
                body,
            } => {
                let inner = body
                    .into_iter()
                    .next()
                    .ok_or_else(|| "Loop body cannot be empty".to_string())?;
                self.active_loop = Some((0, max_iterations, inner.clone()));
                let mut out = self.execute_primitive(runner, inner, now_ms)?;
                out.output_text = format!(
                    "Loop(1/{}, cond={:?}): {}",
                    max_iterations, condition, out.output_text
                );
                Ok(out)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;
    use maelstrom_core::normalized_interaction::{
        InteractionViewport, NormalizedInteractionScaler,
    };
    use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
    use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};
    use std::sync::Arc;

    use crate::platform_runner::{MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig};
    use crate::safe_input_actuator::{FailSafeInputActuator, RawInputBackend, SafeActuatorConfig};

    #[derive(Default)]
    struct NoopRawBackend;
    impl RawInputBackend for NoopRawBackend {
        fn post_key_down(&self, _hwnd: u64, _key_code: u32) -> Result<(), crate::PlatformError> {
            Ok(())
        }
        fn post_key_up(&self, _hwnd: u64, _key_code: u32) -> Result<(), crate::PlatformError> {
            Ok(())
        }
        fn post_mouse_move(
            &self,
            _hwnd: u64,
            _x: i32,
            _y: i32,
        ) -> Result<(), crate::PlatformError> {
            Ok(())
        }
        fn post_mouse_down(
            &self,
            _hwnd: u64,
            _button: u8,
            _x: i32,
            _y: i32,
        ) -> Result<(), crate::PlatformError> {
            Ok(())
        }
        fn post_mouse_up(
            &self,
            _hwnd: u64,
            _button: u8,
            _x: i32,
            _y: i32,
        ) -> Result<(), crate::PlatformError> {
            Ok(())
        }
        fn is_window_foreground(&self, _hwnd: u64) -> bool {
            true
        }
    }

    fn make_runner() -> (
        PlatformRuntimeRunner,
        Arc<MockWindowTracker>,
        Arc<MockScreenCapturer>,
    ) {
        let wt = Arc::new(MockWindowTracker::new());
        let cap = Arc::new(MockScreenCapturer::new());
        let act = Arc::new(FailSafeInputActuator::new_with_backend(
            Arc::new(NoopRawBackend),
            SafeActuatorConfig::default(),
        ));
        let runner = PlatformRuntimeRunner::new(
            PlatformRunnerConfig::default(),
            wt.clone(),
            cap.clone(),
            act,
            AutonomousEngineConfig::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
            OperatingMode::Normal,
            42,
        );
        (runner, wt, cap)
    }

    #[test]
    fn test_cli_session_attach_status_and_control() {
        let (mut runner, wt, cap) = make_runner();
        wt.register_window("WizardGraphicalClient", 0x1234, (0, 0, 1280, 720));
        wt.set_foreground(Some(0x1234));
        cap.set_scene_frame(1280, 720, false, false, 1.0, 1.0);

        let mut session = CliSessionExecutor::new();

        let attach_rep = session.execute_line(&mut runner, "attach", 0.0).unwrap();
        assert!(attach_rep.output_text.contains("0x1234"));

        let resume_rep = session.execute_line(&mut runner, "resume", 10.0).unwrap();
        assert!(resume_rep.output_text.contains("resumed"));

        let status_rep = session.execute_line(&mut runner, "status", 20.0).unwrap();
        assert!(status_rep.output_text.contains("Clean=true"));
        assert!(!status_rep.should_exit);

        let stop_rep = session.execute_line(&mut runner, "stop", 30.0).unwrap();
        assert!(stop_rep.should_exit);
    }

    #[test]
    fn test_cli_session_soft_path_and_loop_execution() {
        let (mut runner, wt, cap) = make_runner();
        wt.register_window("WizardGraphicalClient", 0x5678, (0, 0, 1280, 720));
        wt.set_foreground(Some(0x5678));
        cap.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        runner.engine_mut().supervisor_mut().start(0.0);

        let mut session = CliSessionExecutor::new();

        runner.set_current_zone("TheCommons");
        let goto_rep = session
            .execute_line(&mut runner, "goto \"Ravenwood\"", 100.0)
            .unwrap();
        assert!(goto_rep.output_text.contains("Ravenwood"));
        assert_eq!(runner.active_route_plan().unwrap().hops.len(), 1);

        let loop_rep = session
            .execute_line(&mut runner, "loop 3 card run \"Mob AoE\"", 200.0)
            .unwrap();
        assert!(loop_rep.output_text.contains("Loop(1/3"));
        assert!(loop_rep.output_text.contains("Mob AoE"));
    }

    #[test]
    fn test_cli_session_record_synthesize_and_replay() {
        let (mut runner, wt, cap) = make_runner();
        wt.register_window("WizardGraphicalClient", 0x9999, (0, 0, 1280, 720));
        wt.set_foreground(Some(0x9999));
        cap.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        runner.engine_mut().supervisor_mut().start(0.0);

        let mut session = CliSessionExecutor::new();
        let start_rep = session
            .execute_line(&mut runner, "record start \"FarmLoop\"", 100.0)
            .unwrap();
        assert!(start_rep.output_text.contains("FarmLoop"));

        // Inject a recorded interact event into the active trace
        if let Some(ref mut trace) = session.recording_trace {
            trace.record(
                150.0,
                maelstrom_core::InputEvent::KeyDown { key_code: 0x58 },
                maelstrom_core::mimicry::ObservationSnapshot {
                    timestamp_ms: 150.0,
                    prompt_text: Some("Harvest".into()),
                    ..Default::default()
                },
            );
        }

        let stop_rep = session
            .execute_line(&mut runner, "record stop", 200.0)
            .unwrap();
        assert!(stop_rep
            .output_text
            .contains("synthesized 1 primitive card(s)"));

        let replay_rep = session.execute_line(&mut runner, "replay", 300.0).unwrap();
        assert!(replay_rep.output_text.contains("Replaying 1 card(s)"));
    }

    #[test]
    fn test_cli_session_intent_combat_farm_registers_and_runs_subsystem() {
        let (mut runner, wt, cap) = make_runner();
        wt.register_window("WizardGraphicalClient", 0xABCD, (0, 0, 1280, 720));
        wt.set_foreground(Some(0xABCD));
        cap.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
        runner.engine_mut().supervisor_mut().start(0.0);

        let mut session = CliSessionExecutor::new();
        let intent_rep = session
            .execute_line(&mut runner, "intent combat-farm", 50.0)
            .unwrap();
        assert!(intent_rep.output_text.contains("combat-farm"));

        let replay_rep = session.execute_line(&mut runner, "replay", 100.0).unwrap();
        assert!(replay_rep.output_text.contains("Replaying 1 card(s)"));
        assert!(runner
            .engine()
            .subsystem_telemetry()
            .iter()
            .any(|t| t.subsystem_name == "combat_farming_loop" && t.is_active));

        // In a duel with pixels only, pips, wizard and enemies are unread: no turn is planned.
        cap.set_scene_frame(1280, 720, true, false, 0.9, 0.9);
        for step_idx in 0..40 {
            let t = 200.0 + (step_idx as f64) * 50.0;
            let rep = runner.tick(t, None, &[], None, None, None, None, false, true);
            assert_eq!(
                rep.engine_state,
                maelstrom_w101::autonomous_game_engine::EngineState::TurnBasedCombat
            );
            assert!(rep.combat_decision.is_none() && !rep.combat_action_submitted);
        }

        // With a host supplying that data, the registered loop's turn reaches the actuator.
        use maelstrom_w101::combat_turn_evaluator::{
            CombatCardCandidate, CombatPips, CombatantState, MagicSchool, SpellCardType,
        };
        let pips = CombatPips::new(4, 0, 0);
        let hand = vec![CombatCardCandidate::new(
            0,
            "Firecat",
            MagicSchool::Fire,
            1,
            SpellCardType::DamageSingle,
        )];
        let player = CombatantState::new(0, "Wizard", MagicSchool::Fire, 450.0);
        let enemies = vec![CombatantState::new(4, "Gobbler", MagicSchool::Ice, 300.0)];
        let mut saw_dispatch = false;
        let mut saw_submission = false;
        for step_idx in 0..30 {
            let t = 2200.0 + (step_idx as f64) * 50.0;
            let rep = runner.tick(
                t,
                None,
                &[],
                Some(&pips),
                Some(&hand),
                Some(&player),
                Some(&enemies),
                false,
                true,
            );
            if rep.dispatched_events_count > 0 {
                saw_dispatch = true;
            }
            if rep.combat_action_submitted {
                saw_submission = true;
                break;
            }
        }
        assert!(saw_dispatch, "Expected card cast mouse events");
        assert!(saw_submission, "Expected the combat turn to commit");
    }
}
