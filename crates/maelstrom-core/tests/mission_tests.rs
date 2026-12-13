//! Offline scenarios for the mission conductor. A simulated host supplies cached frames, receipts and a manual
//! clock; nothing here touches a game, a window, input or the network, and none of it is a live qualification.

use maelstrom_core::mission::{
    admission, Cmp, Condition, Conductor, Facts, Finished, Host, Mission, MissionError, Move,
    PauseReason, Receipt, Step, Value, Verdict, View, WaitReason,
};

const GAME: &str = "w101";
const TARGET: &str = "t1";

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn flag(fact: &str, v: bool) -> Condition {
    Condition::eq(fact, Value::Bool(v))
}

fn arrived() -> Condition {
    Condition::eq("navigation.arrived", text("pavilion"))
}

fn write_step(id: &str, requires: Vec<Condition>, expects: Vec<Condition>, window_ms: u64) -> Step {
    Step {
        id: id.into(),
        card: id.into(),
        requires,
        expects,
        verify_window_ms: window_ms,
        writes: true,
    }
}

fn mission_of(steps: Vec<Step>, duration_ms: u64) -> Mission {
    Mission {
        id: "m1".into(),
        game: GAME.into(),
        steps,
        duration_ms,
    }
}

fn one_write() -> Mission {
    mission_of(
        vec![write_step("go", vec![], vec![arrived()], 1_000)],
        60_000,
    )
}

fn frame(observed: u64) -> Facts {
    Facts::new(GAME, TARGET, observed)
}

fn arrived_frame(observed: u64) -> Facts {
    frame(observed).with("navigation.arrived", text("pavilion"))
}

fn view(now: u64, facts: Option<&Facts>) -> View<'_> {
    View {
        now_ms: now,
        host: Host::Ready,
        facts,
        finished: None,
    }
}

fn finished(now: u64, facts: Option<&Facts>, receipt: Receipt, released: u64) -> View<'_> {
    View {
        now_ms: now,
        host: Host::Ready,
        facts,
        finished: Some(Finished {
            receipt,
            released_ms: released,
        }),
    }
}

fn go_start() -> Move {
    Move::Start {
        step: 0,
        id: "go".into(),
        card: "go".into(),
    }
}

/// A conductor over `one_write()` that has proposed its step at t=1000.
fn in_flight() -> Conductor {
    let mut c = Conductor::new(one_write()).unwrap();
    let f = frame(1_000);
    assert_eq!(c.tick(&view(1_000, Some(&f))), go_start());
    c
}

// ---- direct edge cases -------------------------------------------------------------------------------------

#[test]
fn a_completed_receipt_alone_proves_nothing() {
    let mut c = in_flight();
    // The receipt arrives with a frame that does not show the arrival.
    let f = frame(1_600);
    assert_eq!(
        c.tick(&finished(1_600, Some(&f), Receipt::Completed, 1_500)),
        Move::Wait(WaitReason::Verifying)
    );
    assert!(!c.is_over());
}

#[test]
fn a_frame_taken_at_the_release_instant_does_not_verify_but_the_next_one_does() {
    let mut c = in_flight();
    let at_release = arrived_frame(1_500);
    assert_eq!(
        c.tick(&finished(
            1_500,
            Some(&at_release),
            Receipt::Completed,
            1_500
        )),
        Move::Wait(WaitReason::Verifying)
    );
    let after = arrived_frame(1_501);
    assert_eq!(c.tick(&view(1_501, Some(&after))), Move::Done);
}

#[test]
fn a_cached_frame_from_before_the_release_never_verifies() {
    let mut c = in_flight();
    // The cached frame already shows the arrival, but it was taken before the step released the game.
    let cached = arrived_frame(1_400);
    assert_eq!(
        c.tick(&finished(1_600, Some(&cached), Receipt::Completed, 1_500)),
        Move::Wait(WaitReason::Verifying)
    );
    assert_eq!(
        c.tick(&view(2_000, Some(&cached))),
        Move::Wait(WaitReason::Verifying)
    );
    // The window (1 000 ms from the release) ends without a newer frame.
    assert_eq!(
        c.tick(&view(2_500, Some(&cached))),
        Move::Pause(PauseReason::Unverified { step: "go".into() })
    );
}

#[test]
fn the_window_includes_its_deadline_and_a_frame_taken_after_it_does_not_count() {
    let mut on_time = in_flight();
    let at_deadline = arrived_frame(2_500);
    assert_eq!(
        on_time.tick(&finished(
            2_500,
            Some(&at_deadline),
            Receipt::Completed,
            1_500
        )),
        Move::Done
    );

    let mut late = in_flight();
    let after_deadline = arrived_frame(2_501);
    assert_eq!(
        late.tick(&finished(
            2_501,
            Some(&after_deadline),
            Receipt::Completed,
            1_500
        )),
        Move::Pause(PauseReason::Unverified { step: "go".into() })
    );
}

#[test]
fn a_late_tick_still_accepts_a_frame_taken_inside_the_window() {
    let mut c = in_flight();
    let inside = arrived_frame(2_400);
    assert_eq!(
        c.tick(&finished(2_600, Some(&inside), Receipt::Completed, 1_500)),
        Move::Done
    );
}

#[test]
fn verification_needs_the_frame_to_be_fresh() {
    let mut c = in_flight();
    // Taken inside the window but already more than two seconds old when the tick runs.
    let old = arrived_frame(1_600);
    assert_eq!(
        c.tick(&finished(3_700, Some(&old), Receipt::Completed, 1_500)),
        Move::Pause(PauseReason::Unverified { step: "go".into() })
    );
}

#[test]
fn a_frame_for_another_target_halts_the_mission_while_verifying() {
    let mut c = in_flight();
    let other = Facts::new(GAME, "t2", 1_600).with("navigation.arrived", text("pavilion"));
    assert_eq!(
        c.tick(&finished(1_600, Some(&other), Receipt::Completed, 1_500)),
        Move::Pause(PauseReason::TargetChanged)
    );
}

#[test]
fn a_frame_for_another_target_halts_the_mission_between_steps() {
    let mission = mission_of(
        vec![
            write_step("go", vec![], vec![arrived()], 1_000),
            write_step("talk", vec![], vec![flag("dialogue", true)], 1_000),
        ],
        60_000,
    );
    let mut c = Conductor::new(mission).unwrap();
    assert_eq!(c.tick(&view(1_000, Some(&frame(1_000)))), go_start());
    let verified = arrived_frame(1_600);
    let next = c.tick(&finished(1_600, Some(&verified), Receipt::Completed, 1_500));
    assert!(matches!(next, Move::Start { step: 1, .. }), "{next:?}");
    let other = Facts::new(GAME, "t2", 1_800);
    assert_eq!(
        c.tick(&view(1_800, Some(&other))),
        Move::Pause(PauseReason::TargetChanged)
    );
}

#[test]
fn a_frame_for_another_game_is_stale_not_a_target_change() {
    let mut c = in_flight();
    let other = Facts::new("other-game", "t2", 1_600).with("navigation.arrived", text("pavilion"));
    assert_eq!(
        c.tick(&finished(1_600, Some(&other), Receipt::Completed, 1_500)),
        Move::Wait(WaitReason::Verifying)
    );
}

#[test]
fn an_interrupted_receipt_halts_and_the_pause_is_sticky() {
    let mut c = in_flight();
    let pause = Move::Pause(PauseReason::Interrupted { step: "go".into() });
    assert_eq!(
        c.tick(&finished(1_500, None, Receipt::Interrupted, 1_500)),
        pause
    );
    assert!(c.is_over());
    // Perfect facts and a ready host later change nothing: only a person starting a new conductor continues.
    let good = arrived_frame(1_700);
    assert_eq!(c.tick(&view(1_700, Some(&good))), pause);
    assert_eq!(c.tick(&view(50_000, Some(&good))), pause);
}

#[test]
fn failed_cancelled_and_timed_out_receipts_halt_before_verification() {
    for receipt in [Receipt::Failed, Receipt::Cancelled, Receipt::TimedOut] {
        let mut c = in_flight();
        let good = arrived_frame(1_700);
        assert_eq!(
            c.tick(&finished(1_700, Some(&good), receipt, 1_500)),
            Move::Pause(PauseReason::StepFailed {
                step: "go".into(),
                receipt
            }),
            "{receipt:?}"
        );
    }
}

#[test]
fn a_halted_host_stops_the_mission_and_names_the_step_in_flight() {
    let mut c = in_flight();
    let halted = View {
        now_ms: 1_200,
        host: Host::Halted,
        facts: None,
        finished: None,
    };
    let pause = Move::Pause(PauseReason::HostHalted {
        step: Some("go".into()),
    });
    assert_eq!(c.tick(&halted), pause);
    assert_eq!(c.tick(&view(1_300, Some(&arrived_frame(1_300)))), pause);

    let mut idle = Conductor::new(one_write()).unwrap();
    let halted_idle = View {
        now_ms: 1_000,
        host: Host::Halted,
        facts: None,
        finished: None,
    };
    assert_eq!(
        idle.tick(&halted_idle),
        Move::Pause(PauseReason::HostHalted { step: None })
    );
}

#[test]
fn a_receipt_that_arrives_with_a_halt_is_named_but_a_completed_one_is_not_trusted() {
    let mut interrupted = in_flight();
    let halted_with_interrupt = View {
        now_ms: 1_500,
        host: Host::Halted,
        facts: None,
        finished: Some(Finished {
            receipt: Receipt::Interrupted,
            released_ms: 1_500,
        }),
    };
    assert_eq!(
        interrupted.tick(&halted_with_interrupt),
        Move::Pause(PauseReason::Interrupted { step: "go".into() })
    );

    let mut completed = in_flight();
    let halted_with_completed = View {
        now_ms: 1_500,
        host: Host::Halted,
        facts: None,
        finished: Some(Finished {
            receipt: Receipt::Completed,
            released_ms: 1_500,
        }),
    };
    assert_eq!(
        completed.tick(&halted_with_completed),
        Move::Pause(PauseReason::HostHalted {
            step: Some("go".into())
        })
    );
}

#[test]
fn the_budget_ends_the_mission_even_when_the_world_would_verify() {
    let mut c = Conductor::new(mission_of(
        vec![write_step("go", vec![], vec![arrived()], 120_000)],
        5_000,
    ))
    .unwrap();
    assert_eq!(c.tick(&view(1_000, Some(&frame(1_000)))), go_start());
    let good = arrived_frame(6_000);
    assert_eq!(
        c.tick(&finished(6_000, Some(&good), Receipt::Completed, 5_900)),
        Move::Pause(PauseReason::BudgetExhausted)
    );
}

#[test]
fn nothing_starts_after_the_budget() {
    let mut c = Conductor::new(mission_of(
        vec![write_step("go", vec![], vec![arrived()], 1_000)],
        5_000,
    ))
    .unwrap();
    assert_eq!(
        c.tick(&view(1_000, None)),
        Move::Wait(WaitReason::Observation)
    );
    let f = frame(7_000);
    assert_eq!(
        c.tick(&view(7_000, Some(&f))),
        Move::Pause(PauseReason::BudgetExhausted)
    );
}

#[test]
fn stale_and_future_frames_wait_and_a_two_second_old_frame_starts() {
    let cases = [
        (7_999_u64, false),
        (8_000, true),
        (10_000, true),
        (10_001, false),
    ];
    for (observed, starts) in cases {
        let mut c = Conductor::new(one_write()).unwrap();
        let f = frame(observed);
        let mv = c.tick(&view(10_000, Some(&f)));
        if starts {
            assert_eq!(mv, go_start(), "observed {observed}");
        } else {
            assert_eq!(
                mv,
                Move::Wait(WaitReason::Observation),
                "observed {observed}"
            );
        }
    }
}

#[test]
fn only_one_step_is_in_flight_and_a_busy_host_blocks_a_start() {
    let mut c = in_flight();
    let good = arrived_frame(1_100);
    for now in [1_100_u64, 1_200, 1_300] {
        let busy = View {
            now_ms: now,
            host: Host::Busy,
            facts: Some(&good),
            finished: None,
        };
        assert_eq!(c.tick(&busy), Move::Wait(WaitReason::InFlight));
    }
    let mut fresh = Conductor::new(one_write()).unwrap();
    let f = frame(1_000);
    let busy = View {
        now_ms: 1_000,
        host: Host::Busy,
        facts: Some(&f),
        finished: None,
    };
    assert_eq!(fresh.tick(&busy), Move::Wait(WaitReason::HostBusy));
}

#[test]
fn a_receipt_from_the_future_is_rejected() {
    let mut c = in_flight();
    let good = arrived_frame(1_600);
    assert_eq!(
        c.tick(&finished(1_500, Some(&good), Receipt::Completed, 2_000)),
        Move::Pause(PauseReason::BadReceipt { step: "go".into() })
    );
}

#[test]
fn an_unmet_requirement_waits_and_does_not_halt() {
    let mission = mission_of(
        vec![write_step(
            "talk",
            vec![flag("dialogue", true)],
            vec![flag("dialogue", false)],
            1_000,
        )],
        60_000,
    );
    let mut c = Conductor::new(mission).unwrap();
    let closed = frame(1_000).with("dialogue", Value::Bool(false));
    assert_eq!(
        c.tick(&view(1_000, Some(&closed))),
        Move::Wait(WaitReason::Requirement)
    );
    let unknown = frame(1_100);
    assert_eq!(
        c.tick(&view(1_100, Some(&unknown))),
        Move::Wait(WaitReason::Requirement)
    );
    let open = frame(1_200).with("dialogue", Value::Bool(true));
    assert!(matches!(
        c.tick(&view(1_200, Some(&open))),
        Move::Start { .. }
    ));
}

#[test]
fn a_read_only_step_needs_no_frame_and_advances_on_its_receipt() {
    let observe = Step {
        id: "look".into(),
        card: "look".into(),
        requires: vec![],
        expects: vec![],
        verify_window_ms: 0,
        writes: false,
    };
    let go = write_step("go", vec![], vec![arrived()], 1_000);
    let mut c = Conductor::new(mission_of(vec![observe, go], 60_000)).unwrap();
    assert_eq!(
        c.tick(&view(1_000, None)),
        Move::Start {
            step: 0,
            id: "look".into(),
            card: "look".into()
        }
    );
    // The read-only step finished; the write step still needs a frame.
    assert_eq!(
        c.tick(&finished(1_100, None, Receipt::Completed, 1_100)),
        Move::Wait(WaitReason::Observation)
    );
    let f = frame(1_200);
    assert_eq!(
        c.tick(&view(1_200, Some(&f))),
        Move::Start {
            step: 1,
            id: "go".into(),
            card: "go".into()
        }
    );
}

#[test]
fn a_verified_step_starts_the_next_one_on_the_same_frame() {
    let mission = mission_of(
        vec![
            write_step("go", vec![], vec![arrived()], 1_000),
            write_step("talk", vec![arrived()], vec![flag("dialogue", true)], 1_000),
        ],
        60_000,
    );
    let mut c = Conductor::new(mission).unwrap();
    assert_eq!(c.tick(&view(1_000, Some(&frame(1_000)))), go_start());
    let verifying = arrived_frame(1_600);
    assert_eq!(
        c.tick(&finished(
            1_600,
            Some(&verifying),
            Receipt::Completed,
            1_500
        )),
        Move::Start {
            step: 1,
            id: "talk".into(),
            card: "talk".into()
        }
    );
}

#[test]
fn a_write_still_waits_if_the_host_hands_back_a_frame_older_than_the_previous_release() {
    // Frames normally only move forward, so verification already guarantees the next frame is newer. A host bug
    // that swaps in an older cached frame must still not admit a write on it.
    let look = Step {
        id: "look".into(),
        card: "look".into(),
        requires: vec![],
        expects: vec![],
        verify_window_ms: 0,
        writes: false,
    };
    let go = write_step("go", vec![], vec![arrived()], 1_000);
    let talk = write_step("talk", vec![], vec![flag("dialogue", true)], 1_000);
    let mut c = Conductor::new(mission_of(vec![go, look, talk], 60_000)).unwrap();
    assert_eq!(c.tick(&view(1_000, Some(&frame(1_000)))), go_start());
    let verified = arrived_frame(1_600);
    let next = c.tick(&finished(1_600, Some(&verified), Receipt::Completed, 1_500));
    assert!(matches!(next, Move::Start { step: 1, .. }), "{next:?}");
    // The read-only step finishes while the host serves a frame taken before "go" released the game.
    let regressed = frame(1_450);
    assert_eq!(
        c.tick(&finished(
            1_700,
            Some(&regressed),
            Receipt::Completed,
            1_700
        )),
        Move::Wait(WaitReason::AfterRelease)
    );
    let newer = frame(1_800);
    assert!(matches!(
        c.tick(&view(1_800, Some(&newer))),
        Move::Start { step: 2, .. }
    ));
}

#[test]
fn a_finished_mission_stays_done() {
    let mut c = in_flight();
    let good = arrived_frame(1_600);
    assert_eq!(
        c.tick(&finished(1_600, Some(&good), Receipt::Completed, 1_500)),
        Move::Done
    );
    assert!(c.is_over());
    assert_eq!(c.tick(&view(900_000, None)), Move::Done);
}

// ---- validation --------------------------------------------------------------------------------------------

fn check(edit: impl Fn(&mut Mission)) -> Result<(), MissionError> {
    let mut m = one_write();
    edit(&mut m);
    m.validate()
}

#[test]
fn validation_accepts_the_boundaries_and_rejects_what_is_outside_them() {
    assert_eq!(one_write().validate(), Ok(()));
    assert_eq!(check(|m| m.duration_ms = 1_000), Ok(()));
    assert_eq!(check(|m| m.duration_ms = 3_600_000), Ok(()));
    assert_eq!(check(|m| m.duration_ms = 999), Err(MissionError::BadBudget));
    assert_eq!(
        check(|m| m.duration_ms = 3_600_001),
        Err(MissionError::BadBudget)
    );
    assert_eq!(check(|m| m.steps[0].verify_window_ms = 500), Ok(()));
    assert_eq!(check(|m| m.steps[0].verify_window_ms = 120_000), Ok(()));
    assert_eq!(
        check(|m| m.steps[0].verify_window_ms = 499),
        Err(MissionError::BadWindow("go".into()))
    );
    assert_eq!(
        check(|m| m.steps[0].verify_window_ms = 120_001),
        Err(MissionError::BadWindow("go".into()))
    );
}

#[test]
fn validation_rejects_bad_names_missing_steps_and_duplicates() {
    assert_eq!(
        check(|m| m.id = String::new()),
        Err(MissionError::BadName(String::new()))
    );
    assert_eq!(
        check(|m| m.id = "has space".into()),
        Err(MissionError::BadName("has space".into()))
    );
    assert_eq!(
        check(|m| m.game = String::new()),
        Err(MissionError::BadName(String::new()))
    );
    assert_eq!(check(|m| m.steps.clear()), Err(MissionError::NoSteps));
    assert_eq!(
        check(|m| m.steps[0].card = "bad card".into()),
        Err(MissionError::BadName("bad card".into()))
    );
    assert_eq!(
        check(|m| {
            let again = m.steps[0].clone();
            m.steps.push(again);
        }),
        Err(MissionError::DuplicateStep("go".into()))
    );
    assert_eq!(
        check(|m| {
            m.steps = (0..65)
                .map(|i| write_step(&format!("s{i}"), vec![], vec![arrived()], 1_000))
                .collect();
        }),
        Err(MissionError::TooManySteps)
    );
    assert_eq!(
        check(|m| {
            m.steps = (0..64)
                .map(|i| write_step(&format!("s{i}"), vec![], vec![arrived()], 1_000))
                .collect();
        }),
        Ok(())
    );
}

#[test]
fn a_write_step_must_declare_how_the_world_proves_it() {
    assert_eq!(
        check(|m| m.steps[0].expects.clear()),
        Err(MissionError::UnverifiableWrite("go".into()))
    );
    assert_eq!(
        check(|m| {
            m.steps[0].expects.clear();
            m.steps[0].writes = false;
            m.steps[0].verify_window_ms = 0;
        }),
        Ok(())
    );
}

#[test]
fn validation_rejects_unusable_conditions() {
    let bad = |c: Condition| check(move |m| m.steps[0].requires = vec![c.clone()]);
    let invalid = || Err(MissionError::BadCondition("go".into()));
    assert_eq!(
        bad(Condition::eq("energy", Value::Num(f64::NAN))),
        invalid()
    );
    assert_eq!(
        bad(Condition::new(
            "energy",
            Cmp::Gte,
            Value::Num(f64::INFINITY)
        )),
        invalid()
    );
    assert_eq!(
        bad(Condition::new("energy", Cmp::Gte, text("5"))),
        invalid()
    );
    assert_eq!(
        bad(Condition::new("dialogue", Cmp::Lte, Value::Bool(true))),
        invalid()
    );
    assert_eq!(bad(Condition::eq("bad name", Value::Bool(true))), invalid());
    assert_eq!(
        bad(Condition::eq("dialogue", text(&"x".repeat(513)))),
        invalid()
    );
    assert_eq!(
        bad(Condition::eq("dialogue", text(&"x".repeat(512)))),
        Ok(())
    );
    assert_eq!(
        bad(Condition::new("energy", Cmp::Lte, Value::Num(-1.5))),
        Ok(())
    );
    assert_eq!(
        check(|m| m.steps[0].requires = (0..17).map(|_| flag("dialogue", true)).collect()),
        Err(MissionError::TooManyConditions("go".into()))
    );
    assert_eq!(
        check(|m| m.steps[0].requires = (0..16).map(|_| flag("dialogue", true)).collect()),
        Ok(())
    );
}

#[test]
fn the_conductor_refuses_an_invalid_mission() {
    let mut m = one_write();
    m.steps.clear();
    assert_eq!(Conductor::new(m).err(), Some(MissionError::NoSteps));
}

// ---- simulated host: travel -> interact -> conversation ----------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct Admitted {
    card: String,
    at: u64,
    prompt: bool,
    dialogue: bool,
    arrived: bool,
}

/// A host that caches its last frame (as the real one does), runs one card at a time and reports receipts.
struct Sim {
    now: u64,
    // The world. It starts at the source NPC with a prompt open, so a frame cached before travel shows a prompt.
    prompt: bool,
    dialogue: bool,
    arrived: bool,
    arrive_at: Option<u64>,
    // The host's cached frame and its refresh policy (None: never refresh after the first frame).
    cache: Option<Facts>,
    last_frame: Option<u64>,
    frame_period: Option<u64>,
    running: Option<(String, u64)>,
    arrival_delay: u64,
    interact_noop: bool,
    supply_arrival: bool,
    admitted: Vec<Admitted>,
}

impl Sim {
    fn new(frame_period: Option<u64>) -> Self {
        Self {
            now: 0,
            prompt: true,
            dialogue: false,
            arrived: false,
            arrive_at: None,
            cache: None,
            last_frame: None,
            frame_period,
            running: None,
            arrival_delay: 700,
            interact_noop: false,
            supply_arrival: true,
            admitted: Vec::new(),
        }
    }

    fn take_frame(&mut self) {
        let mut f = frame(self.now)
            .with("interactionPrompt", Value::Bool(self.prompt))
            .with("dialogue", Value::Bool(self.dialogue));
        if self.arrived && self.supply_arrival {
            f = f.with("navigation.arrived", text("pavilion"));
        }
        self.cache = Some(f);
        self.last_frame = Some(self.now);
    }

    fn start(&mut self, card: &str) {
        assert!(
            self.running.is_none(),
            "a second card started while one was in flight"
        );
        self.admitted.push(Admitted {
            card: card.into(),
            at: self.now,
            prompt: self.prompt,
            dialogue: self.dialogue,
            arrived: self.arrived,
        });
        let duration = match card {
            "travel" => {
                self.prompt = false;
                self.arrive_at = Some(self.now + self.arrival_delay);
                300
            }
            _ => 200,
        };
        self.running = Some((card.into(), self.now + duration));
    }

    fn tick(&mut self, conductor: &mut Conductor, halted: bool) -> Move {
        self.now += 100;
        if self.arrive_at.is_some_and(|t| self.now >= t) && !self.arrived {
            self.arrived = true;
            self.prompt = true;
        }
        let mut finished = None;
        if let Some((card, done_at)) = self.running.clone() {
            if self.now >= done_at {
                match card.as_str() {
                    "interact" if !self.interact_noop => {
                        self.dialogue = true;
                        self.prompt = false;
                    }
                    "conversation" => self.dialogue = false,
                    _ => {}
                }
                self.running = None;
                finished = Some(Finished {
                    receipt: Receipt::Completed,
                    released_ms: self.now,
                });
            }
        }
        let due = match (self.last_frame, self.frame_period) {
            (None, _) => true,
            (Some(last), Some(period)) => self.now - last >= period,
            (Some(_), None) => false,
        };
        if due {
            self.take_frame();
        }
        let host = if halted {
            Host::Halted
        } else if self.running.is_some() {
            Host::Busy
        } else {
            Host::Ready
        };
        let seen = View {
            now_ms: self.now,
            host,
            facts: self.cache.as_ref(),
            finished,
        };
        let mv = conductor.tick(&seen);
        if let Move::Start { card, .. } = &mv {
            self.start(card);
        }
        mv
    }

    fn run(&mut self, conductor: &mut Conductor, max_ticks: usize) -> Move {
        let mut last = Move::Wait(WaitReason::Observation);
        for _ in 0..max_ticks {
            last = self.tick(conductor, false);
            if conductor.is_over() {
                break;
            }
        }
        last
    }

    fn cards(&self) -> Vec<&str> {
        self.admitted.iter().map(|a| a.card.as_str()).collect()
    }

    /// Cards admitted into a world that did not show what they act on.
    fn misfires(&self) -> Vec<&Admitted> {
        self.admitted
            .iter()
            .filter(|a| match a.card.as_str() {
                "interact" => !(a.prompt && a.arrived),
                "conversation" => !a.dialogue,
                _ => false,
            })
            .collect()
    }
}

fn chain(travel_window_ms: u64) -> Mission {
    mission_of(
        vec![
            write_step("travel", vec![], vec![arrived()], travel_window_ms),
            write_step(
                "interact",
                vec![flag("interactionPrompt", true), arrived()],
                vec![flag("dialogue", true)],
                5_000,
            ),
            write_step(
                "conversation",
                vec![flag("dialogue", true)],
                vec![flag("dialogue", false)],
                5_000,
            ),
        ],
        60_000,
    )
}

#[test]
fn verified_arrival_advances_travel_interact_and_conversation_automatically() {
    let mut sim = Sim::new(Some(200));
    let mut c = Conductor::new(chain(10_000)).unwrap();
    assert_eq!(sim.run(&mut c, 400), Move::Done);
    assert_eq!(sim.cards(), ["travel", "interact", "conversation"]);
    assert!(sim.misfires().is_empty(), "{:?}", sim.misfires());
    // Interact was not proposed until the arrival was seen on a frame, 700 ms after travel started.
    let travel_at = sim.admitted[0].at;
    assert!(sim.admitted[1].at >= travel_at + 700, "{:?}", sim.admitted);
}

#[test]
fn a_frame_cached_before_travel_neither_verifies_arrival_nor_admits_interact() {
    // The host never refreshes after its first frame, which shows the source prompt open.
    let mut sim = Sim::new(None);
    let mut c = Conductor::new(chain(3_000)).unwrap();
    assert_eq!(
        sim.run(&mut c, 400),
        Move::Pause(PauseReason::Unverified {
            step: "travel".into()
        })
    );
    assert_eq!(sim.cards(), ["travel"]);
    assert!(sim.misfires().is_empty());
}

#[test]
fn fresh_frames_of_an_unchanged_world_do_not_prove_the_transition() {
    let mut sim = Sim::new(Some(200));
    sim.interact_noop = true; // Interact "completes" but the prompt stays open and no dialogue appears.
    let mut c = Conductor::new(chain(10_000)).unwrap();
    assert_eq!(
        sim.run(&mut c, 600),
        Move::Pause(PauseReason::Unverified {
            step: "interact".into()
        })
    );
    assert_eq!(sim.cards(), ["travel", "interact"]);
    assert!(sim.misfires().is_empty());
}

#[test]
fn an_arrival_no_observer_supplies_fails_closed() {
    let mut sim = Sim::new(Some(200));
    sim.supply_arrival = false; // The player arrives, but nothing qualified reports it.
    let mut c = Conductor::new(chain(3_000)).unwrap();
    assert_eq!(
        sim.run(&mut c, 400),
        Move::Pause(PauseReason::Unverified {
            step: "travel".into()
        })
    );
    // The interact prompt is open on every fresh frame, yet interact is never proposed.
    assert_eq!(sim.cards(), ["travel"]);
}

#[test]
fn a_frame_on_the_release_tick_is_not_enough_and_the_next_tick_is() {
    let mut sim = Sim::new(Some(100));
    sim.arrival_delay = 0;
    let mut c = Conductor::new(chain(10_000)).unwrap();
    assert_eq!(sim.run(&mut c, 200), Move::Done);
    let release = sim.admitted[0].at + 300;
    assert_eq!(sim.admitted[1].card, "interact");
    assert_eq!(sim.admitted[1].at, release + 100, "{:?}", sim.admitted);
}

#[test]
fn takeover_mid_chain_halts_and_nothing_resumes_when_the_world_looks_good_again() {
    let mut sim = Sim::new(Some(200));
    let mut c = Conductor::new(chain(10_000)).unwrap();
    while sim.admitted.len() < 2 {
        sim.tick(&mut c, false);
        assert!(sim.now < 20_000, "interact never started");
    }
    let pause = Move::Pause(PauseReason::HostHalted {
        step: Some("interact".into()),
    });
    assert_eq!(sim.tick(&mut c, true), pause);
    for _ in 0..80 {
        assert_eq!(sim.tick(&mut c, false), pause);
    }
    assert_eq!(sim.cards(), ["travel", "interact"]);
}

// ---- shared corpus: the conductor's fact rule and the host's must agree ------------------------------------

const CORPUS: &str = include_str!(
    "../../../ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/RustParity/mission-admission-v1.tsv"
);

fn parse_value(token: &str) -> Value {
    let (kind, raw) = token.split_once(':').expect("kind:value");
    match kind {
        "b" => Value::Bool(raw.parse().expect("bool")),
        "n" => Value::Num(raw.parse().expect("number")),
        "s" => Value::Text(raw.into()),
        other => panic!("unknown kind {other}"),
    }
}

fn parse_conditions(column: &str) -> Vec<Condition> {
    if column == "-" {
        return vec![];
    }
    column
        .split(';')
        .map(|part| {
            let mut pieces = part.splitn(3, ' ');
            let fact = pieces.next().expect("fact");
            let cmp = match pieces.next().expect("operator") {
                "eq" => Cmp::Eq,
                "gte" => Cmp::Gte,
                "lte" => Cmp::Lte,
                other => panic!("unknown operator {other}"),
            };
            Condition::new(fact, cmp, parse_value(pieces.next().expect("value")))
        })
        .collect()
}

fn verdict_token(v: &Verdict) -> &'static str {
    match v {
        Verdict::Ready => "ready",
        Verdict::Stale => "stale",
        Verdict::AfterRelease => "after-release",
        Verdict::Unknown(_) => "unknown",
        Verdict::Unmet(_) => "unmet",
    }
}

#[test]
fn shared_admission_contract_matches_the_host_fact_rule() {
    let lines: Vec<&str> = CORPUS.lines().collect();
    assert_eq!(lines[0], "# maelstrom-mission-admission-v1");
    let mut ids = std::collections::HashSet::new();
    let mut seen = std::collections::HashSet::new();
    for (index, line) in lines.iter().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let row: Vec<&str> = line.split('\t').collect();
        assert_eq!(row[0], "case", "line {}", index + 1);
        assert_eq!(row.len(), 12, "line {}", index + 1);
        let id = row[1];
        assert!(ids.insert(id), "duplicate case {id}");
        let (game, writes) = (row[2], row[3].parse::<bool>().expect("writes"));
        let now: u64 = row[4].parse().expect("now");
        let floor = (row[5] != "-").then(|| row[5].parse::<u64>().expect("floor"));
        let facts = (row[6] != "@none").then(|| {
            let mut f = Facts::new(
                if row[6] == "-" { "" } else { row[6] },
                if row[7] == "-" { "" } else { row[7] },
                row[8].parse().expect("observed"),
            );
            if row[9] != "-" {
                for pair in row[9].split(';') {
                    let (name, value) = pair.split_once('=').expect("fact=value");
                    f = f.with(name, parse_value(value));
                }
            }
            f
        });
        let conditions = parse_conditions(row[10]);
        let actual = admission(&conditions, facts.as_ref(), game, now, writes, floor);
        assert_eq!(verdict_token(&actual), row[11], "case {id}: {actual:?}");
        seen.insert(row[11]);
    }
    assert!(ids.len() >= 30, "corpus too small: {}", ids.len());
    for verdict in ["ready", "stale", "after-release", "unknown", "unmet"] {
        assert!(seen.contains(verdict), "no case yields {verdict}");
    }
}
