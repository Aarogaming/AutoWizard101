//! `client_memory`: Bounded, read-only Win32 `ReadProcessMemory` transport
//! implementing `maelstrom_core::memory_reader::MemoryReader` (no writes, no injection).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.client.read-memory",
        inputs: &["pid", "addresses"],
        outputs: &["memory-bytes"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::memory_reader::MemoryReader;

pub const MAX_READ_BYTES_PER_CALL: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsPerceptionCapabilities {
    pub gdi_capture: bool,
    pub send_input_scancode: bool,
    pub os_input_lease: bool,
    pub read_process_memory: bool,
    pub winrt_wgc_wired: bool,
    pub winrt_ocr_wired: bool,
    pub wasapi_process_loopback_wired: bool,
}

impl OsPerceptionCapabilities {
    pub fn current() -> Self {
        Self {
            gdi_capture: cfg!(windows),
            send_input_scancode: cfg!(windows),
            os_input_lease: cfg!(windows),
            read_process_memory: cfg!(windows),
            // Explicit honesty flags until WinRT WGC/OCR and COM MTA WASAPI loopback are ported.
            winrt_wgc_wired: crate::wgc_capture::is_wgc_supported(),
            winrt_ocr_wired: crate::winrt_ocr::is_winrt_ocr_available(),
            wasapi_process_loopback_wired: crate::wasapi_loopback::is_process_loopback_supported(),
        }
    }
}

/// Read-only Win32 `OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION)` wrapper.
#[cfg(windows)]
pub struct Win32ReadOnlyMemoryReader {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl Win32ReadOnlyMemoryReader {
    pub fn open_pid(pid: u32) -> Result<Self, String> {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
        };
        // SAFETY: `OpenProcess` requests strictly read-only rights (`PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION`)
        // with `bInheritHandle = false`; any invalid handle is rejected below and closed on `Drop`.
        let handle = unsafe {
            OpenProcess(
                PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            )
        }
        .map_err(|e| format!("OpenProcess(pid={pid}): {e}"))?;
        if handle.is_invalid() {
            return Err(format!("OpenProcess(pid={pid}) returned invalid handle"));
        }
        Ok(Self { handle })
    }
}

#[cfg(windows)]
impl Drop for Win32ReadOnlyMemoryReader {
    fn drop(&mut self) {
        // SAFETY: `self.handle` was opened by `OpenProcess` in `open_pid` and is closed once on `Drop`.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
impl MemoryReader for Win32ReadOnlyMemoryReader {
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
        use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
        if len == 0 || len > MAX_READ_BYTES_PER_CALL {
            return Err(format!(
                "read_bytes len {len} outside 1..={MAX_READ_BYTES_PER_CALL}"
            ));
        }
        let mut buf = vec![0u8; len];
        let mut read = 0usize;
        // SAFETY: `buf` is uniquely owned with capacity `len <= MAX_READ_BYTES_PER_CALL`, and
        // `self.handle` has `PROCESS_VM_READ` only (strictly read-only).
        unsafe {
            ReadProcessMemory(
                self.handle,
                addr as usize as *const std::ffi::c_void,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                len,
                Some(&mut read),
            )
            .map_err(|e| format!("ReadProcessMemory(0x{addr:X}, {len}): {e}"))?;
        }
        if read != len {
            return Err(format!(
                "short ReadProcessMemory(0x{addr:X}): got {read}/{len}"
            ));
        }
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_honest_os_capability_matrix() {
        let caps = OsPerceptionCapabilities::current();
        assert_eq!(caps.read_process_memory, cfg!(windows));
        assert_eq!(caps.send_input_scancode, cfg!(windows));
        assert_eq!(caps.os_input_lease, cfg!(windows));
        assert_eq!(caps.winrt_wgc_wired, crate::wgc_capture::is_wgc_supported());
        assert_eq!(caps.wasapi_process_loopback_wired, cfg!(windows));
    }
}
