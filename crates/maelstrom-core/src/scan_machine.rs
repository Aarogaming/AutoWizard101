#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `scan_machine`: Deterministic IEC 61131-3 three-phase scan-cycle kernel (`PROP-PLC-01`).
//!
//! Separates input acquisition and output actuation from pure state reduction using pre-allocated
//! double buffers (`committed` vs `next`). A failed reduction rolls back scratch state without
//! exposing partial mutations; a succeeding reduction commits both state and output via O(1) swap.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.plc.scan-cycle",
        inputs: &["inputs", "reducer"],
        outputs: &["outputs"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use core::marker::PhantomData;

/// Pure deterministic transition reducer executed inside one scan cycle (`S(t+1), O(t+1) = f(S(t), I)`).
pub trait ScanReducer {
    /// Fixed-footprint state retained across committed scan cycles.
    type State: Copy;
    /// Immutable input snapshot acquired before reduction begins.
    type Input;
    /// Fixed-footprint output image flushed only after reduction succeeds.
    type Output: Copy;
    /// Domain failure reason aborting commit for the current scan cycle.
    type Error;

    /// Computes `next_state` and `next_output` from `current_state` and `input` without I/O side effects.
    fn reduce(
        current_state: &Self::State,
        input: &Self::Input,
        next_state: &mut Self::State,
        next_output: &mut Self::Output,
    ) -> Result<(), Self::Error>;
}

/// Pre-allocated double-buffered owner enforcing atomic commit-or-rollback scan semantics.
#[derive(Debug, Clone)]
pub struct ScanMachine<R: ScanReducer> {
    committed_state: R::State,
    next_state: R::State,
    committed_output: R::Output,
    next_output: R::Output,
    committed_cycles: u64,
    _reducer: PhantomData<fn() -> R>,
}

impl<R: ScanReducer> ScanMachine<R> {
    /// Initializes both committed and scratch buffers with explicit caller-supplied values.
    #[must_use]
    pub const fn new(initial_state: R::State, initial_output: R::Output) -> Self {
        Self {
            committed_state: initial_state,
            next_state: initial_state,
            committed_output: initial_output,
            next_output: initial_output,
            committed_cycles: 0,
            _reducer: PhantomData,
        }
    }

    /// hot_path
    ///
    /// Executes one scan cycle and commits only when [`ScanReducer::reduce`] returns `Ok(())`.
    pub fn tick(&mut self, input: &R::Input) -> Result<u64, R::Error> {
        self.next_state = self.committed_state;
        self.next_output = self.committed_output;

        if let Err(err) = R::reduce(
            &self.committed_state,
            input,
            &mut self.next_state,
            &mut self.next_output,
        ) {
            self.next_state = self.committed_state;
            self.next_output = self.committed_output;
            return Err(err);
        }

        core::mem::swap(&mut self.committed_state, &mut self.next_state);
        core::mem::swap(&mut self.committed_output, &mut self.next_output);
        self.committed_cycles = self.committed_cycles.saturating_add(1);
        Ok(self.committed_cycles)
    }

    /// Returns the last committed state snapshot.
    #[must_use]
    pub const fn state(&self) -> &R::State {
        &self.committed_state
    }

    /// Returns the output image produced by the last committed scan cycle.
    #[must_use]
    pub const fn output(&self) -> &R::Output {
        &self.committed_output
    }

    /// Returns the count of committed scan cycles since initialization or reset.
    #[must_use]
    pub const fn committed_cycles(&self) -> u64 {
        self.committed_cycles
    }

    /// Resets committed/scratch buffers and cycle counter to explicit baseline values.
    pub fn reset(&mut self, state: R::State, output: R::Output) {
        self.committed_state = state;
        self.next_state = state;
        self.committed_output = output;
        self.next_output = output;
        self.committed_cycles = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CounterState {
        sum: i32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CoilOutput {
        pulsed: bool,
        latched_sum: i32,
    }

    struct BoundedAdder;

    impl ScanReducer for BoundedAdder {
        type State = CounterState;
        type Input = (i32, bool);
        type Output = CoilOutput;
        type Error = &'static str;

        fn reduce(
            current: &Self::State,
            input: &Self::Input,
            next_state: &mut Self::State,
            next_output: &mut Self::Output,
        ) -> Result<(), Self::Error> {
            // Mutate scratch buffers BEFORE checking veto to prove rollback cleans both.
            next_state.sum = current.sum + input.0;
            next_output.pulsed = true;
            next_output.latched_sum = next_state.sum;
            if input.1 {
                return Err("interlock_veto");
            }
            Ok(())
        }
    }

    #[test]
    fn scan_machine_commits_atomically_and_rolls_back_partial_mutations_on_error() {
        let mut machine = ScanMachine::<BoundedAdder>::new(
            CounterState { sum: 10 },
            CoilOutput {
                pulsed: false,
                latched_sum: 10,
            },
        );
        assert_eq!(machine.tick(&(5, false)), Ok(1));
        assert_eq!(machine.state().sum, 15);
        assert_eq!(machine.output().latched_sum, 15);

        // Vetoed cycle mutates scratch buffers mid-flight, then errors: committed state stays 15.
        assert_eq!(machine.tick(&(99, true)), Err("interlock_veto"));
        assert_eq!(machine.committed_cycles(), 1);
        assert_eq!(machine.state().sum, 15);
        assert_eq!(machine.output().latched_sum, 15);
    }
}
