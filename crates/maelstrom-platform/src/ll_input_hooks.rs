//! `ll_input_hooks`: Low-level Windows keyboard & mouse hook (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`)
//! takeover detector with `dwExtraInfo` self-exemption matching
//! `ProjectMaelstrom.Utilities.DesktopActivityMonitor`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

pub const VK_ESCAPE: u32 = 0x1B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEventVerdict {
    /// Event carries Maelstrom's own `dwExtraInfo` tag; ignore.
    ExemptSelfInjected,
    /// Untagged human input detected; yield ownership immediately.
    HumanTakeover,
    /// Untagged Escape key pressed; trigger hard stop.
    HardStopEscape,
}

/// Pure, deterministic classifier for LL hook events (`dwExtraInfo` self-exemption).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumanInputHookFilter {
    pub exempt_tag: usize,
}

impl HumanInputHookFilter {
    pub fn new(exempt_tag: usize) -> Self {
        Self { exempt_tag }
    }

    pub fn classify_keyboard(&self, vk: u32, extra_info: usize) -> HookEventVerdict {
        if self.exempt_tag != 0 && extra_info == self.exempt_tag {
            return HookEventVerdict::ExemptSelfInjected;
        }
        if vk == VK_ESCAPE {
            return HookEventVerdict::HardStopEscape;
        }
        HookEventVerdict::HumanTakeover
    }

    pub fn classify_mouse(&self, extra_info: usize) -> HookEventVerdict {
        if self.exempt_tag != 0 && extra_info == self.exempt_tag {
            return HookEventVerdict::ExemptSelfInjected;
        }
        HookEventVerdict::HumanTakeover
    }
}

/// Shared atomic flags updated by the low-level Win32 hook thread.
#[derive(Debug, Default)]
pub struct LlHookSharedState {
    pub human_takeover: AtomicBool,
    pub hard_stop: AtomicBool,
    pub exempt_tag: AtomicUsize,
}

impl LlHookSharedState {
    pub fn new(exempt_tag: usize) -> Arc<Self> {
        Arc::new(Self {
            human_takeover: AtomicBool::new(false),
            hard_stop: AtomicBool::new(false),
            exempt_tag: AtomicUsize::new(exempt_tag),
        })
    }

    pub fn record_keyboard(&self, vk: u32, extra_info: usize) {
        let filter = HumanInputHookFilter::new(self.exempt_tag.load(Ordering::Acquire));
        match filter.classify_keyboard(vk, extra_info) {
            HookEventVerdict::ExemptSelfInjected => {}
            HookEventVerdict::HumanTakeover => self.human_takeover.store(true, Ordering::Release),
            HookEventVerdict::HardStopEscape => {
                self.human_takeover.store(true, Ordering::Release);
                self.hard_stop.store(true, Ordering::Release);
            }
        }
    }

    pub fn record_mouse(&self, extra_info: usize) {
        let filter = HumanInputHookFilter::new(self.exempt_tag.load(Ordering::Acquire));
        if filter.classify_mouse(extra_info) == HookEventVerdict::HumanTakeover {
            self.human_takeover.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ll_hook_filter_exempts_tagged_sendinput_and_catches_human_takeover_and_escape() {
        let tag = 0x5A3C_19F0usize;
        let state = LlHookSharedState::new(tag);

        // Self-injected W key and mouse move must be ignored.
        state.record_keyboard(0x57, tag);
        state.record_mouse(tag);
        assert!(!state.human_takeover.load(Ordering::Acquire));
        assert!(!state.hard_stop.load(Ordering::Acquire));

        // Untagged human mouse move triggers takeover (not hard stop).
        state.record_mouse(0);
        assert!(state.human_takeover.load(Ordering::Acquire));
        assert!(!state.hard_stop.load(Ordering::Acquire));

        // Untagged Escape triggers hard stop.
        state.record_keyboard(VK_ESCAPE, 0);
        assert!(state.hard_stop.load(Ordering::Acquire));
    }
}
