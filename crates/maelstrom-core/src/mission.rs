//! Mission conductor: a pure state machine that proposes one verified step at a time.
//!
//! A mission is an ordered list of steps. Each step names a card, the facts it needs before it starts and, for a
//! step that writes to the game, the facts that must hold afterwards. The conductor never sends input and owns no
//! lease: it reads the host's frames and receipts and returns a [`Move`]. The host stays the only authority that
//! can act, and it re-checks identity, freshness, the lease and cancellation before anything is dispatched.
//!
//! Rules (offline contract, not a live qualification):
//! - A write step counts as done only when a frame observed strictly after its receipt released, inside the step's
//!   verification window and for the same game and target, satisfies every expectation. A finished receipt, a cached
//!   frame or a fresh frame of an unchanged world proves nothing.
//! - Anything unexpected ends the mission with a [`PauseReason`]: a failed, cancelled, timed-out or interrupted step,
//!   a halted host, a different target, an expired window or budget, or a receipt from the future. A pause is sticky;
//!   a person starts a new conductor to continue. Nothing resumes automatically.
//! - One step is in flight at a time, and a step is proposed again only after the host reports its receipt.
//!
//! [`admission`] mirrors the host's `JobDeckRules.FactBlock` (freshness, release floor, condition order) and is held
//! to it by the shared corpus `ProjectMaelstrom.Tests/TestData/RustParity/mission-admission-v1.tsv`. The conductor has
//! no fact registry yet, so a value of the wrong kind is `Unmet` here, where the host says `Unknown`; both block.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.mission.conduct",
        inputs: &["mission-steps", "facts"],
        outputs: &["proposed-step"],
        subscribes: &[
            crate::data_service::DataTopic::Context,
            crate::data_service::DataTopic::Intent,
        ],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// A frame older than this, or stamped after "now", is stale (the host's two-second fact rule).
pub const FRESH_MS: u64 = 2_000;
pub const MAX_STEPS: usize = 64;
pub const MAX_CONDITIONS: usize = 16;
pub const MAX_TEXT_LEN: usize = 512;
pub const MAX_NAME_LEN: usize = 80;
pub const MIN_DURATION_MS: u64 = 1_000;
pub const MAX_DURATION_MS: u64 = 3_600_000;
pub const MIN_WINDOW_MS: u64 = 500;
pub const MAX_WINDOW_MS: u64 = 120_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Gte,
    Lte,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Num(f64),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub fact: String,
    pub cmp: Cmp,
    pub value: Value,
}

impl Condition {
    pub fn new(fact: &str, cmp: Cmp, value: Value) -> Self {
        Self {
            fact: fact.into(),
            cmp,
            value,
        }
    }

    pub fn eq(fact: &str, value: Value) -> Self {
        Self::new(fact, Cmp::Eq, value)
    }
}

/// One observed frame: when it was taken, for which game and target, and the facts it showed.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub game: String,
    pub target: String,
    pub observed_ms: u64,
    pub values: BTreeMap<String, Value>,
}

impl Facts {
    pub fn new(game: &str, target: &str, observed_ms: u64) -> Self {
        Self {
            game: game.into(),
            target: target.into(),
            observed_ms,
            values: BTreeMap::new(),
        }
    }

    pub fn with(mut self, fact: &str, value: Value) -> Self {
        self.values.insert(fact.into(), value);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub id: String,
    pub card: String,
    /// Facts that must hold on a fresh frame before the step is proposed.
    pub requires: Vec<Condition>,
    /// Facts that must hold on a later frame before the step counts as done. Required when `writes` is true.
    pub expects: Vec<Condition>,
    pub verify_window_ms: u64,
    /// True when the card acts on the game: it needs the bound target and a frame after the previous write.
    pub writes: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mission {
    pub id: String,
    pub game: String,
    pub steps: Vec<Step>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissionError {
    BadName(String),
    NoSteps,
    TooManySteps,
    DuplicateStep(String),
    BadBudget,
    BadWindow(String),
    TooManyConditions(String),
    BadCondition(String),
    /// A step that writes to the game declared no way for the world to prove it worked.
    UnverifiableWrite(String),
}

impl fmt::Display for MissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadName(n) => write!(f, "invalid name: {n}"),
            Self::NoSteps => write!(f, "a mission needs at least one step"),
            Self::TooManySteps => write!(f, "a mission has at most {MAX_STEPS} steps"),
            Self::DuplicateStep(s) => write!(f, "duplicate step id: {s}"),
            Self::BadBudget => write!(
                f,
                "mission duration must be {MIN_DURATION_MS}..={MAX_DURATION_MS} ms"
            ),
            Self::BadWindow(s) => write!(
                f,
                "step {s}: verification window must be {MIN_WINDOW_MS}..={MAX_WINDOW_MS} ms"
            ),
            Self::TooManyConditions(s) => {
                write!(f, "step {s}: at most {MAX_CONDITIONS} conditions per list")
            }
            Self::BadCondition(s) => write!(f, "step {s}: invalid condition"),
            Self::UnverifiableWrite(s) => {
                write!(f, "step {s}: a write step must declare expectations")
            }
        }
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn valid_condition(c: &Condition) -> bool {
    valid_name(&c.fact)
        && match (c.cmp, &c.value) {
            (Cmp::Eq, Value::Bool(_)) => true,
            (_, Value::Num(n)) => n.is_finite(),
            (Cmp::Eq, Value::Text(t)) => t.len() <= MAX_TEXT_LEN,
            _ => false,
        }
}

impl Mission {
    pub fn validate(&self) -> Result<(), MissionError> {
        if !valid_name(&self.id) {
            return Err(MissionError::BadName(self.id.clone()));
        }
        if self.game.is_empty() || self.game.len() > 64 {
            return Err(MissionError::BadName(self.game.clone()));
        }
        if self.steps.is_empty() {
            return Err(MissionError::NoSteps);
        }
        if self.steps.len() > MAX_STEPS {
            return Err(MissionError::TooManySteps);
        }
        if !(MIN_DURATION_MS..=MAX_DURATION_MS).contains(&self.duration_ms) {
            return Err(MissionError::BadBudget);
        }
        let mut seen: Vec<&str> = Vec::new();
        for step in &self.steps {
            if !valid_name(&step.id) {
                return Err(MissionError::BadName(step.id.clone()));
            }
            if !valid_name(&step.card) {
                return Err(MissionError::BadName(step.card.clone()));
            }
            if seen.contains(&step.id.as_str()) {
                return Err(MissionError::DuplicateStep(step.id.clone()));
            }
            seen.push(&step.id);
            if step.requires.len() > MAX_CONDITIONS || step.expects.len() > MAX_CONDITIONS {
                return Err(MissionError::TooManyConditions(step.id.clone()));
            }
            if !step
                .requires
                .iter()
                .chain(&step.expects)
                .all(valid_condition)
            {
                return Err(MissionError::BadCondition(step.id.clone()));
            }
            if step.writes && step.expects.is_empty() {
                return Err(MissionError::UnverifiableWrite(step.id.clone()));
            }
            if !step.expects.is_empty()
                && !(MIN_WINDOW_MS..=MAX_WINDOW_MS).contains(&step.verify_window_ms)
            {
                return Err(MissionError::BadWindow(step.id.clone()));
            }
        }
        Ok(())
    }
}

/// Why a frame does or does not admit a step (or verify one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Ready,
    /// No frame, another game, no target, older than [`FRESH_MS`] or stamped in the future.
    Stale,
    /// A write needs a frame observed strictly after the previous write released.
    AfterRelease,
    Unknown(String),
    Unmet(String),
}

fn holds(c: &Condition, v: &Value) -> bool {
    match (c.cmp, v, &c.value) {
        (Cmp::Eq, Value::Bool(a), Value::Bool(b)) => a == b,
        (Cmp::Eq, Value::Num(a), Value::Num(b)) => a.is_finite() && b.is_finite() && a == b,
        (Cmp::Eq, Value::Text(a), Value::Text(b)) => a == b,
        (Cmp::Gte, Value::Num(n), Value::Num(l)) => n.is_finite() && l.is_finite() && n >= l,
        (Cmp::Lte, Value::Num(n), Value::Num(l)) => n.is_finite() && l.is_finite() && n <= l,
        _ => false,
    }
}

fn is_fresh(f: &Facts, game: &str, now_ms: u64) -> bool {
    f.game == game
        && !f.target.trim().is_empty()
        && f.observed_ms <= now_ms
        && now_ms - f.observed_ms <= FRESH_MS
}

/// Whether `conditions` may be acted on given `facts`: the host's fact rule, in the host's order.
///
/// A read-only step with no conditions needs no frame. Otherwise the frame must be fresh and for this game and a
/// target; a write must also be observed strictly after `after_release_ms`; then the conditions are checked in
/// order and the first failure is reported.
pub fn admission(
    conditions: &[Condition],
    facts: Option<&Facts>,
    game: &str,
    now_ms: u64,
    writes: bool,
    after_release_ms: Option<u64>,
) -> Verdict {
    if !writes && conditions.is_empty() {
        return Verdict::Ready;
    }
    let Some(f) = facts else {
        return Verdict::Stale;
    };
    if !is_fresh(f, game, now_ms) {
        return Verdict::Stale;
    }
    if writes && after_release_ms.is_some_and(|floor| f.observed_ms <= floor) {
        return Verdict::AfterRelease;
    }
    for c in conditions {
        match f.values.get(&c.fact) {
            None => return Verdict::Unknown(c.fact.clone()),
            Some(v) if !holds(c, v) => return Verdict::Unmet(c.fact.clone()),
            Some(_) => {}
        }
    }
    Verdict::Ready
}

/// The host's terminal result for the step the conductor proposed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Receipt {
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    /// The user took over or the host interrupted the run.
    Interrupted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub receipt: Receipt,
    /// When the host released the game after the step (input released, work ended).
    pub released_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Ready,
    Busy,
    /// Paused, stopped, taken over or awaiting recovery.
    Halted,
}

/// Everything the conductor reads on one tick. `now_ms` must come from one monotonic clock shared with the frames
/// and receipts.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    pub now_ms: u64,
    pub host: Host,
    pub facts: Option<&'a Facts>,
    /// Reported once, on the tick the host finishes the step in flight.
    pub finished: Option<Finished>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitReason {
    /// No fresh frame for this game and target yet.
    Observation,
    /// The only frames are from before the previous write released.
    AfterRelease,
    /// A required fact is missing or does not hold.
    Requirement,
    HostBusy,
    InFlight,
    /// Waiting for a frame that proves the step's expectations.
    Verifying,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseReason {
    StepFailed {
        step: String,
        receipt: Receipt,
    },
    Interrupted {
        step: String,
    },
    HostHalted {
        step: Option<String>,
    },
    Unverified {
        step: String,
    },
    BudgetExhausted,
    TargetChanged,
    /// The receipt claims a release time after "now": clocks disagree, so nothing can be trusted.
    BadReceipt {
        step: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Move {
    Wait(WaitReason),
    /// Propose this card to the host. The host decides whether to run it.
    Start {
        step: usize,
        id: String,
        card: String,
    },
    /// The mission ended abnormally. Sticky.
    Pause(PauseReason),
    /// Every step ran and was verified.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Next(usize),
    InFlight(usize),
    Verifying {
        step: usize,
        released_ms: u64,
        deadline_ms: u64,
    },
    Halted(PauseReason),
    Finished,
}

#[derive(Debug)]
pub struct Conductor {
    mission: Mission,
    phase: Phase,
    begun_ms: Option<u64>,
    target: Option<String>,
    floor_ms: Option<u64>,
}

impl Conductor {
    pub fn new(mission: Mission) -> Result<Self, MissionError> {
        mission.validate()?;
        Ok(Self {
            mission,
            phase: Phase::Next(0),
            begun_ms: None,
            target: None,
            floor_ms: None,
        })
    }

    pub fn mission(&self) -> &Mission {
        &self.mission
    }

    /// True once the mission ended (done or paused); a finished conductor never proposes anything again.
    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Halted(_) | Phase::Finished)
    }

    fn halt(&mut self, reason: PauseReason) -> Move {
        self.phase = Phase::Halted(reason.clone());
        Move::Pause(reason)
    }

    fn step_id(&self, index: usize) -> String {
        self.mission.steps[index].id.clone()
    }

    fn in_progress_step(&self) -> Option<String> {
        match self.phase {
            Phase::InFlight(i) | Phase::Verifying { step: i, .. } => Some(self.step_id(i)),
            _ => None,
        }
    }

    /// A fresh frame for this game but another target means the selected window changed under the mission.
    fn target_changed(&self, view: &View<'_>) -> bool {
        match (view.facts, &self.target) {
            (Some(f), Some(bound)) => {
                is_fresh(f, &self.mission.game, view.now_ms) && f.target != *bound
            }
            _ => false,
        }
    }

    pub fn tick(&mut self, view: &View<'_>) -> Move {
        match &self.phase {
            Phase::Halted(reason) => return Move::Pause(reason.clone()),
            Phase::Finished => return Move::Done,
            _ => {}
        }
        let begun = *self.begun_ms.get_or_insert(view.now_ms);
        if view.now_ms.saturating_sub(begun) >= self.mission.duration_ms {
            return self.halt(PauseReason::BudgetExhausted);
        }
        if view.host == Host::Halted {
            // A failed or interrupted receipt that arrives with the halt names the cause better than the halt does.
            if let (Phase::InFlight(step), Some(done)) = (self.phase.clone(), view.finished) {
                if done.receipt != Receipt::Completed {
                    return self.settle(step, view);
                }
            }
            let step = self.in_progress_step();
            return self.halt(PauseReason::HostHalted { step });
        }
        if self.target_changed(view) {
            return self.halt(PauseReason::TargetChanged);
        }
        match self.phase.clone() {
            Phase::Next(step) => self.propose(step, view),
            Phase::InFlight(step) => self.settle(step, view),
            Phase::Verifying {
                step,
                released_ms,
                deadline_ms,
            } => self.verify(step, released_ms, deadline_ms, view),
            Phase::Halted(reason) => Move::Pause(reason),
            Phase::Finished => Move::Done,
        }
    }

    fn propose(&mut self, step: usize, view: &View<'_>) -> Move {
        if step >= self.mission.steps.len() {
            self.phase = Phase::Finished;
            return Move::Done;
        }
        if view.host == Host::Busy {
            return Move::Wait(WaitReason::HostBusy);
        }
        let s = &self.mission.steps[step];
        match admission(
            &s.requires,
            view.facts,
            &self.mission.game,
            view.now_ms,
            s.writes,
            self.floor_ms,
        ) {
            Verdict::Ready => {
                if let Some(f) = view.facts {
                    self.target.get_or_insert_with(|| f.target.clone());
                }
                let (id, card) = (s.id.clone(), s.card.clone());
                self.phase = Phase::InFlight(step);
                Move::Start { step, id, card }
            }
            Verdict::Stale => Move::Wait(WaitReason::Observation),
            Verdict::AfterRelease => Move::Wait(WaitReason::AfterRelease),
            Verdict::Unknown(_) | Verdict::Unmet(_) => Move::Wait(WaitReason::Requirement),
        }
    }

    fn settle(&mut self, step: usize, view: &View<'_>) -> Move {
        let Some(finished) = view.finished else {
            return Move::Wait(WaitReason::InFlight);
        };
        let id = self.step_id(step);
        if finished.released_ms > view.now_ms {
            return self.halt(PauseReason::BadReceipt { step: id });
        }
        match finished.receipt {
            Receipt::Interrupted => self.halt(PauseReason::Interrupted { step: id }),
            Receipt::Failed | Receipt::Cancelled | Receipt::TimedOut => {
                self.halt(PauseReason::StepFailed {
                    step: id,
                    receipt: finished.receipt,
                })
            }
            Receipt::Completed => {
                let s = &self.mission.steps[step];
                if s.writes {
                    self.floor_ms = Some(finished.released_ms);
                }
                if s.expects.is_empty() {
                    self.phase = Phase::Next(step + 1);
                    return self.propose(step + 1, view);
                }
                let deadline_ms = finished.released_ms.saturating_add(s.verify_window_ms);
                self.phase = Phase::Verifying {
                    step,
                    released_ms: finished.released_ms,
                    deadline_ms,
                };
                self.verify(step, finished.released_ms, deadline_ms, view)
            }
        }
    }

    fn verify(&mut self, step: usize, released_ms: u64, deadline_ms: u64, view: &View<'_>) -> Move {
        let s = &self.mission.steps[step];
        let proven = admission(
            &s.expects,
            view.facts,
            &self.mission.game,
            view.now_ms,
            true,
            Some(released_ms),
        ) == Verdict::Ready
            && view.facts.is_some_and(|f| f.observed_ms <= deadline_ms);
        if proven {
            if let Some(f) = view.facts {
                self.target.get_or_insert_with(|| f.target.clone());
            }
            self.phase = Phase::Next(step + 1);
            return self.propose(step + 1, view);
        }
        if view.now_ms >= deadline_ms {
            let step = self.step_id(step);
            return self.halt(PauseReason::Unverified { step });
        }
        Move::Wait(WaitReason::Verifying)
    }
}
