//! `focus_mux`: Tactical Glass 4-mode membrane permeability policy and `FocusMux` OS input/focus
//! multiplexer (`PROP-TACTICAL-GLASS-01` & `PROP-FOCUS-MUX-01`).
//!
//! # Purpose & Safety Invariants
//! 1. **Focusless-First Hierarchy:** [`FocusMuxStateMachine::select_actuation_channel`] always
//!    prefers focusless bridges ([`ActuationChannel::VirtualGamepadViGEm`], then
//!    [`ActuationChannel::BackgroundWindowMsg`]) so the operator keeps uninterrupted keyboard/mouse
//!    ownership in another window whenever the target game accepts background or XInput events.
//! 2. **Guarded Time-Division Multiplexing (`MultiplexedSendInput`):** Foreground burst switching
//!    is permitted only after `human_quiet_threshold_ms` (`>= 3000 ms`) of zero human HID activity,
//!    snapshots [`SavedHumanContext`], and expires strictly within `max_burst_window_ms`.
//! 3. **Sub-Millisecond Human Preemption:** Any physical mouse or keyboard event calls
//!    [`FocusMuxStateMachine::preempt_on_human_hid`], immediately aborting [`FocusOwner::TargetBurst`],
//!    restoring [`SavedHumanContext`], and reporting buffered keystrokes for replay so zero user
//!    typing is dropped.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.focus.mux",
        inputs: &["hid-timestamps", "membrane-permeability", "saved-focus"],
        outputs: &["focus-mux-verdict", "actuation-channel"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Four-mode hit-test permeability of the Tactical Glass overlay (`PROP-TACTICAL-GLASS-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MembranePermeability {
    /// Mode 0: `100%` click-through (`HTTRANSPARENT`); user plays natively with AR telemetry only.
    PassThroughAr,
    /// Mode 1: Floating cards/dials capture clicks; empty glass passes straight through to the game.
    SemiPermeableWidgets,
    /// Mode 2: Holding `Alt+Shift` turns cursor clicks into non-actuating waypoint/ROI laser pins.
    TelestratorLaser,
    /// Mode 3: Full intercept (`100%` glass ownership); game input frozen/paused while editing.
    FullGlassIntercept,
}

/// Returns whether Tactical Glass should intercept a cursor event (`HTCLIENT`) rather than passing
/// it through to the underlying game window (`HTTRANSPARENT`).
///
/// /// hot_path
#[must_use]
pub const fn should_intercept_glass_point(
    permeability: MembranePermeability,
    in_widget_bounds: bool,
    alt_shift_held: bool,
) -> bool {
    match permeability {
        MembranePermeability::PassThroughAr => false,
        MembranePermeability::SemiPermeableWidgets => in_widget_bounds,
        MembranePermeability::TelestratorLaser => in_widget_bounds || alt_shift_held,
        MembranePermeability::FullGlassIntercept => true,
    }
}

/// Ordered actuation channels from zero-focus intrusion to time-sliced foreground multiplexing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActuationChannel {
    /// Focusless virtual XInput controller (`ViGEm` / virtual pad) while game runs unfocused.
    VirtualGamepadViGEm,
    /// Focusless Win32 `PostMessage` / UIA invoke where verified safe for background menus.
    BackgroundWindowMsg,
    /// Guarded time-division foreground `SendInput` burst with `< 1 ms` human preemption.
    MultiplexedSendInput,
}

/// Current owner of the OS foreground focus lease inside [`FocusMuxStateMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusOwner {
    /// Human owns foreground focus (Tactical Glass or another desktop application).
    GlassSurface,
    /// Maelstrom holds a bounded `< 45 ms` foreground `SendInput` burst on the target game HWND.
    TargetBurst,
    /// Human is actively driving the game through Tactical Glass passthrough.
    ProxyPassthrough,
}

/// Snapshot of the operator's prior foreground window, caret, and cursor before a burst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedHumanContext {
    /// Foreground `HWND` owned by the operator prior to the burst.
    pub human_hwnd: u64,
    /// Saved text caret X coordinate in client pixels.
    pub caret_x: i32,
    /// Saved text caret Y coordinate in client pixels.
    pub caret_y: i32,
    /// Saved physical desktop cursor X coordinate.
    pub cursor_x: i32,
    /// Saved physical desktop cursor Y coordinate.
    pub cursor_y: i32,
    /// Monotonic timestamp (ms) when the context was captured.
    pub saved_at_ms: u64,
}

/// Dual-cursor visual telemetry rendered on Tactical Glass so the operator never confuses physical
/// mouse ownership with Maelstrom's virtual aim/click target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DualCursorTelemetry {
    /// Physical OS cursor controlled exclusively by the human operator.
    pub human_cursor: (i32, i32),
    /// Cyan ghost reticle showing Maelstrom's virtual target coordinates on the glass.
    pub agent_ghost_reticle: (i32, i32),
    /// Active actuation channel driving the ghost reticle.
    pub agent_channel: ActuationChannel,
}

/// Timing and safety policy for [`FocusMuxStateMachine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusMuxConfig {
    /// Prefer focusless gamepad/message bridges whenever supported by the target workspace.
    pub prefer_focusless_bridge: bool,
    /// Minimum sustained human HID quiet window (ms) required before a foreground burst (`>= 3000`).
    pub human_quiet_threshold_ms: u64,
    /// Maximum duration (ms) of a single foreground `SendInput` burst (`<= 50`).
    pub max_burst_window_ms: u64,
}

impl Default for FocusMuxConfig {
    fn default() -> Self {
        Self {
            prefer_focusless_bridge: true,
            human_quiet_threshold_ms: 3_000,
            max_burst_window_ms: 45,
        }
    }
}

/// Outcome of a focus-multiplexing request or human preemption interrupt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusMuxVerdict {
    /// Focusless actuation channel selected; human window focus remains untouched.
    FocuslessSelected(ActuationChannel),
    /// Bounded foreground burst granted until `expires_at_ms`.
    BurstGranted {
        /// Operator `HWND` that will be restored as soon as the burst finishes or preempts.
        restore_hwnd: u64,
        /// Monotonic deadline (ms) at which the burst must yield focus back.
        expires_at_ms: u64,
    },
    /// Foreground burst denied because the operator used mouse/keyboard within the quiet window.
    DeniedQuietWindowNotMet {
        /// Observed quiet duration (ms).
        elapsed_quiet_ms: u64,
        /// Required quiet duration (ms).
        required_ms: u64,
    },
    /// Human HID activity preempted an active burst; restore `restore_hwnd` and replay keys.
    PreemptedRestoreHuman {
        /// Operator `HWND` to restore immediately.
        restore_hwnd: u64,
        /// Buffered human scancodes captured during the sub-millisecond handoff for replay.
        replayed_scancodes: alloc::vec::Vec<u16>,
    },
}

/// Deterministic state machine arbitrating OS focus between the human desktop and target game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusMuxStateMachine {
    /// Policy configuration.
    pub config: FocusMuxConfig,
    /// Current focus lease owner.
    pub owner: FocusOwner,
    /// Active membrane permeability mode on Tactical Glass.
    pub permeability: MembranePermeability,
    /// Saved human window/cursor snapshot while `owner == FocusOwner::TargetBurst`.
    pub saved_context: Option<SavedHumanContext>,
    /// Monotonic expiration timestamp (ms) for the active burst, if any.
    pub burst_expires_at_ms: Option<u64>,
    /// Cumulative human-HID preemptions executed.
    pub preemption_count: u64,
}

impl Default for FocusMuxStateMachine {
    fn default() -> Self {
        Self::new(FocusMuxConfig::default())
    }
}

impl FocusMuxStateMachine {
    /// Creates a new multiplexer in [`FocusOwner::GlassSurface`] and [`MembranePermeability::PassThroughAr`].
    #[must_use]
    pub const fn new(config: FocusMuxConfig) -> Self {
        Self {
            config,
            owner: FocusOwner::GlassSurface,
            permeability: MembranePermeability::PassThroughAr,
            saved_context: None,
            burst_expires_at_ms: None,
            preemption_count: 0,
        }
    }

    /// Selects the least-intrusive actuation channel available for the workspace.
    #[must_use]
    pub const fn select_actuation_channel(
        &self,
        supports_vigem_gamepad: bool,
        supports_background_window_msg: bool,
    ) -> ActuationChannel {
        if self.config.prefer_focusless_bridge {
            if supports_vigem_gamepad {
                return ActuationChannel::VirtualGamepadViGEm;
            }
            if supports_background_window_msg {
                return ActuationChannel::BackgroundWindowMsg;
            }
        }
        ActuationChannel::MultiplexedSendInput
    }

    /// Requests a bounded foreground `SendInput` burst when no focusless bridge is available.
    pub fn try_begin_target_burst(
        &mut self,
        now_ms: u64,
        last_human_hid_ms: u64,
        human_ctx: SavedHumanContext,
        supports_vigem_gamepad: bool,
        supports_background_window_msg: bool,
    ) -> FocusMuxVerdict {
        let channel =
            self.select_actuation_channel(supports_vigem_gamepad, supports_background_window_msg);
        if channel != ActuationChannel::MultiplexedSendInput {
            return FocusMuxVerdict::FocuslessSelected(channel);
        }

        let elapsed_quiet_ms = now_ms.saturating_sub(last_human_hid_ms);
        if elapsed_quiet_ms < self.config.human_quiet_threshold_ms {
            return FocusMuxVerdict::DeniedQuietWindowNotMet {
                elapsed_quiet_ms,
                required_ms: self.config.human_quiet_threshold_ms,
            };
        }

        let expires_at_ms = now_ms.saturating_add(self.config.max_burst_window_ms);
        self.owner = FocusOwner::TargetBurst;
        self.saved_context = Some(human_ctx);
        self.burst_expires_at_ms = Some(expires_at_ms);
        FocusMuxVerdict::BurstGranted {
            restore_hwnd: human_ctx.human_hwnd,
            expires_at_ms,
        }
    }

    /// Completes a scheduled burst cleanly and returns the `SavedHumanContext` to restore.
    pub fn complete_target_burst(&mut self) -> Option<SavedHumanContext> {
        self.owner = FocusOwner::GlassSurface;
        self.burst_expires_at_ms = None;
        self.saved_context.take()
    }

    /// Immediately aborts any active [`FocusOwner::TargetBurst`] upon physical human HID input,
    /// returning the operator's saved HWND and buffered scancodes for lossless replay.
    pub fn preempt_on_human_hid(&mut self, buffered_scancodes: &[u16]) -> FocusMuxVerdict {
        self.preemption_count = self.preemption_count.saturating_add(1);
        let restore_hwnd = self.saved_context.take().map_or(0, |ctx| ctx.human_hwnd);
        self.owner = FocusOwner::GlassSurface;
        self.burst_expires_at_ms = None;
        FocusMuxVerdict::PreemptedRestoreHuman {
            restore_hwnd,
            replayed_scancodes: buffered_scancodes.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_mux_prefers_focusless_enforces_quiet_window_and_preempts_with_key_replay() {
        let mut mux = FocusMuxStateMachine::default();
        let ctx = SavedHumanContext {
            human_hwnd: 0xABCD,
            caret_x: 12,
            caret_y: 34,
            cursor_x: 500,
            cursor_y: 400,
            saved_at_ms: 5_000,
        };

        // 1. Focusless ViGEm bridge wins whenever supported.
        assert_eq!(
            mux.try_begin_target_burst(5_000, 4_900, ctx, true, false),
            FocusMuxVerdict::FocuslessSelected(ActuationChannel::VirtualGamepadViGEm)
        );

        // 2. Multiplexed SendInput is denied when human typed 500 ms ago (< 3000 ms quiet threshold).
        assert_eq!(
            mux.try_begin_target_burst(5_000, 4_500, ctx, false, false),
            FocusMuxVerdict::DeniedQuietWindowNotMet {
                elapsed_quiet_ms: 500,
                required_ms: 3_000,
            }
        );

        // 3. After 3.2 s quiet, burst is granted for 45 ms and preempts cleanly on human keystrokes.
        assert_eq!(
            mux.try_begin_target_burst(8_200, 5_000, ctx, false, false),
            FocusMuxVerdict::BurstGranted {
                restore_hwnd: 0xABCD,
                expires_at_ms: 8_245,
            }
        );
        assert_eq!(mux.owner, FocusOwner::TargetBurst);

        let preempt = mux.preempt_on_human_hid(&[0x1E, 0x30]);
        assert_eq!(
            preempt,
            FocusMuxVerdict::PreemptedRestoreHuman {
                restore_hwnd: 0xABCD,
                replayed_scancodes: alloc::vec![0x1E, 0x30],
            }
        );
        assert_eq!(mux.owner, FocusOwner::GlassSurface);
        assert_eq!(mux.preemption_count, 1);

        // 4. Tactical Glass 4-mode membrane permeability truth table.
        assert!(!should_intercept_glass_point(
            MembranePermeability::PassThroughAr,
            true,
            true
        ));
        assert!(should_intercept_glass_point(
            MembranePermeability::SemiPermeableWidgets,
            true,
            false
        ));
        assert!(!should_intercept_glass_point(
            MembranePermeability::SemiPermeableWidgets,
            false,
            false
        ));
        assert!(should_intercept_glass_point(
            MembranePermeability::TelestratorLaser,
            false,
            true
        ));
        assert!(should_intercept_glass_point(
            MembranePermeability::FullGlassIntercept,
            false,
            false
        ));
    }
}
