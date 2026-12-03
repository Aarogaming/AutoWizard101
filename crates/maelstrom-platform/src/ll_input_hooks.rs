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
    /// True only while installed hooks feed this state; clear latches mean nothing otherwise.
    pub attached: AtomicBool,
}

impl LlHookSharedState {
    pub fn new(exempt_tag: usize) -> Arc<Self> {
        Arc::new(Self {
            human_takeover: AtomicBool::new(false),
            hard_stop: AtomicBool::new(false),
            exempt_tag: AtomicUsize::new(exempt_tag),
            attached: AtomicBool::new(false),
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

/// Dedicated Win32 message-pump thread hosting `WH_KEYBOARD_LL` and `WH_MOUSE_LL`
/// global hooks with RAII teardown (`PostThreadMessageW(WM_QUIT)` + `UnhookWindowsHookEx`).
#[cfg(windows)]
pub struct LlHookThreadGuard {
    state: Arc<LlHookSharedState>,
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
static GLOBAL_LL_HOOK_STATE: std::sync::Mutex<Option<Arc<LlHookSharedState>>> =
    std::sync::Mutex::new(None);

#[cfg(windows)]
impl LlHookThreadGuard {
    pub fn start(exempt_tag: usize) -> Result<Self, String> {
        Self::start_shared(LlHookSharedState::new(exempt_tag))
    }

    /// Installs the hooks and feeds the caller's `state`, so whoever checks those latches sees
    /// physical Escape and takeover.
    pub fn start_shared(state: Arc<LlHookSharedState>) -> Result<Self, String> {
        use std::sync::mpsc;
        use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, KBDLLHOOKSTRUCT,
            MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL,
        };

        // SAFETY: Win32 `WH_KEYBOARD_LL` callback ABI; `lparam` is dereferenced only when `code >= 0 && lparam.0 != 0`.
        unsafe extern "system" fn kb_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            if code >= 0 && lparam.0 != 0 {
                // SAFETY: `code >= 0` guarantees `lparam` points to a valid `KBDLLHOOKSTRUCT` for `WH_KEYBOARD_LL`.
                let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
                if let Ok(guard) = GLOBAL_LL_HOOK_STATE.lock() {
                    if let Some(ref st) = *guard {
                        st.record_keyboard(kb.vkCode, kb.dwExtraInfo);
                    }
                }
            }
            // SAFETY: Always chain to the next hook in the Win32 LL hook chain.
            CallNextHookEx(None, code, wparam, lparam)
        }

        unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            if code >= 0 && lparam.0 != 0 {
                // SAFETY: `code >= 0` guarantees `lparam` points to a valid `MSLLHOOKSTRUCT` for `WH_MOUSE_LL`.
                let ms = &*(lparam.0 as *const MSLLHOOKSTRUCT);
                if let Ok(guard) = GLOBAL_LL_HOOK_STATE.lock() {
                    if let Some(ref st) = *guard {
                        st.record_mouse(ms.dwExtraInfo);
                    }
                }
            }
            // SAFETY: Always chain to the next hook in the Win32 LL hook chain.
            CallNextHookEx(None, code, wparam, lparam)
        }

        {
            let mut slot = GLOBAL_LL_HOOK_STATE
                .lock()
                .map_err(|_| "ll hook mutex poisoned")?;
            *slot = Some(Arc::clone(&state));
        }

        let (tx, rx) = mpsc::channel::<Result<u32, String>>();
        let join = std::thread::Builder::new()
            .name("maelstrom-ll-hooks".into())
            .spawn(move || {
                // SAFETY: Dedicated hook thread owns `WH_KEYBOARD_LL` / `WH_MOUSE_LL`, pumps `GetMessageW`,
                // and unhooks both handles before exiting.
                unsafe {
                    let tid = GetCurrentThreadId();
                    let hk_kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), None, 0);
                    let hk_ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0);
                    match (hk_kb, hk_ms) {
                        (Ok(kb), Ok(ms)) => {
                            let _ = tx.send(Ok(tid));
                            let mut msg = MSG::default();
                            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                            let _ = UnhookWindowsHookEx(kb);
                            let _ = UnhookWindowsHookEx(ms);
                        }
                        (kb_res, ms_res) => {
                            if let Ok(kb) = kb_res {
                                let _ = UnhookWindowsHookEx(kb);
                            }
                            if let Ok(ms) = ms_res {
                                let _ = UnhookWindowsHookEx(ms);
                            }
                            let _ = tx.send(Err("SetWindowsHookExW failed".into()));
                        }
                    }
                }
            })
            .map_err(|e| format!("spawn ll hook thread: {e}"))?;

        let thread_id = rx
            .recv()
            .map_err(|e| format!("ll hook init channel: {e}"))??;
        state.attached.store(true, Ordering::Release);
        Ok(Self {
            state,
            thread_id,
            join: Some(join),
        })
    }

    pub fn state(&self) -> &Arc<LlHookSharedState> {
        &self.state
    }
}

#[cfg(windows)]
impl Drop for LlHookThreadGuard {
    fn drop(&mut self) {
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        // SAFETY: Posts `WM_QUIT` to the dedicated hook thread ID captured at `start()`, waking `GetMessageW` cleanly.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        self.state.attached.store(false, Ordering::Release);
        if let Ok(mut slot) = GLOBAL_LL_HOOK_STATE.lock() {
            *slot = None;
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
