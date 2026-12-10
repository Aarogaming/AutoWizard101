//! `memory_scan`: read-only value scanning of a game client's memory, for Marionette to find
//! where the client keeps facts Maelstrom can already see (the player's position first).
//!
//! Why: the codex says what each kind of creature *is*; augmented vision also needs where each
//! one *is* and how hurt it is, live. The client holds that in memory. The method is
//! differential and grounded: scan writable memory for three consecutive `f32`s matching the
//! position the screen shows (`read-position`), move, keep only addresses that moved with the
//! screen, repeat. What survives is an address the screen independently confirms, never a
//! guess. From the player's record, the entity list and other entities follow by structure.
//!
//! Scope and safety: owner grant 2026-12-09 (AGENTS.md, "Marionette scope beyond W101"). The
//! host refuses to scan unless Stage-0 anti-cheat detection allows Detent 2 or more. The process
//! handle has only `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION`: no writes, no injection.
//! Reads are bounded (1 MiB chunks, a total byte budget, a hit cap), and a region that cannot be
//! read is skipped, not retried.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};

/// Registered so Marionette's memory search is an accountable capability.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.marionette.memory-scan",
        inputs: &["process", "screen-position"],
        outputs: &["candidate-addresses"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.vision.position-hud"],
};

/// Bytes read per `ReadProcessMemory` call while scanning: large enough to keep call
/// overhead small over gigabytes, small enough to bound the host's transient allocation.
pub const SCAN_CHUNK_BYTES: usize = 1 << 20;
/// Most bytes one scan pass reads (the client's writable memory is a few GB).
pub const SCAN_BUDGET_BYTES: u64 = 16 << 30;
/// Most candidates one pass keeps; a first pass over a common value can match millions.
pub const MAX_HITS: usize = 2_000_000;

/// Inclusive per-axis bounds for a position triple.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TripleBounds {
    pub lo: [f32; 3],
    pub hi: [f32; 3],
}

impl TripleBounds {
    /// Bounds for the true position behind on-screen block coordinates `xyz`. The screen shows
    /// whole blocks, and Bedrock's shown `y` may be the feet or the eyes (1.62 above), so `x`
    /// and `z` allow `[v - 1, v + 2]` (floor and either rounding) and `y` allows
    /// `[v - 2, v + 3]`.
    pub fn around_block(xyz: [i32; 3]) -> Self {
        let f = |v: i32| v as f32;
        Self {
            lo: [f(xyz[0]) - 1.0, f(xyz[1]) - 2.0, f(xyz[2]) - 1.0],
            hi: [f(xyz[0]) + 2.0, f(xyz[1]) + 3.0, f(xyz[2]) + 2.0],
        }
    }

    fn contains(&self, v: [f32; 3]) -> bool {
        (0..3).all(|i| v[i].is_finite() && v[i] >= self.lo[i] && v[i] <= self.hi[i])
    }
}

fn f32_at(buf: &[u8], at: usize) -> Option<f32> {
    let b = buf.get(at..at + 4)?;
    Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Appends to `out` the address of every 4-byte-aligned offset in `buf` (mapped at `base`)
/// where three consecutive `f32`s fall inside `bounds`. Stops at `cap` total entries.
/// hot_path
pub fn match_triples(buf: &[u8], base: u64, bounds: &TripleBounds, cap: usize, out: &mut Vec<u64>) {
    let mut at = 0;
    while at + 12 <= buf.len() && out.len() < cap {
        if let (Some(x), Some(y), Some(z)) =
            (f32_at(buf, at), f32_at(buf, at + 4), f32_at(buf, at + 8))
        {
            if bounds.contains([x, y, z]) {
                out.push(base + at as u64);
            }
        }
        at += 4;
    }
}

/// Keeps the candidates whose triple (read by `read12`) is now inside `bounds`.
pub fn refine(
    candidates: &[u64],
    bounds: &TripleBounds,
    mut read12: impl FnMut(u64) -> Option<[u8; 12]>,
) -> Vec<u64> {
    candidates
        .iter()
        .copied()
        .filter(|&a| {
            read12(a).is_some_and(|b| {
                let v = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
                bounds.contains([v(0), v(4), v(8)])
            })
        })
        .collect()
}

/// A read-only scanning handle on one process.
#[cfg(windows)]
pub struct ProcessScanner {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl ProcessScanner {
    /// Opens `pid` with `PROCESS_VM_READ | PROCESS_QUERY_INFORMATION` only.
    pub fn open(pid: u32) -> Result<Self, String> {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
        };
        // SAFETY: read and query rights only, not inheritable; closed in `Drop`.
        let handle =
            unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_INFORMATION, false, pid) }
                .map_err(|e| format!("OpenProcess(pid={pid}): {e}"))?;
        if handle.is_invalid() {
            return Err(format!("OpenProcess(pid={pid}) returned an invalid handle"));
        }
        Ok(Self { handle })
    }

    /// Committed, readable-and-writable, non-guard regions (`(base, size)`): where a running
    /// game keeps changing state. Executable and read-only image pages are skipped.
    pub fn writable_regions(&self) -> Vec<(u64, u64)> {
        use windows::Win32::System::Memory::{
            VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_READWRITE,
            PAGE_WRITECOPY,
        };
        let mut out = Vec::new();
        let mut addr: usize = 0;
        loop {
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: `mbi` is a correctly sized out-struct; the handle has query rights; a
            // zero return ends the walk at the top of the address space.
            let n = unsafe {
                VirtualQueryEx(
                    self.handle,
                    Some(addr as *const std::ffi::c_void),
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if n == 0 {
                break;
            }
            let base = mbi.BaseAddress as usize;
            let size = mbi.RegionSize;
            let prot = mbi.Protect.0;
            if mbi.State == MEM_COMMIT
                && prot & PAGE_GUARD.0 == 0
                && (prot & (PAGE_READWRITE.0 | PAGE_WRITECOPY.0)) != 0
            {
                out.push((base as u64, size as u64));
            }
            match base.checked_add(size) {
                Some(next) if next > addr => addr = next,
                _ => break,
            }
        }
        out
    }

    /// Reads `buf.len()` bytes at `addr`; `false` if any part is unreadable.
    pub fn read_into(&self, addr: u64, buf: &mut [u8]) -> bool {
        use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
        let mut read = 0usize;
        // SAFETY: `buf` is a uniquely borrowed slice of exactly the requested length; the
        // handle is read-only; failure leaves `buf` unspecified and is reported as `false`.
        let ok = unsafe {
            ReadProcessMemory(
                self.handle,
                addr as usize as *const std::ffi::c_void,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                buf.len(),
                Some(&mut read),
            )
        }
        .is_ok();
        ok && read == buf.len()
    }

    /// A first pass over all writable memory. Returns `(hits, bytes_scanned, regions)`.
    pub fn first_scan(&self, bounds: &TripleBounds) -> (Vec<u64>, u64, usize) {
        let regions = self.writable_regions();
        let mut hits = Vec::new();
        let mut scanned = 0u64;
        let mut buf = vec![0u8; SCAN_CHUNK_BYTES];
        'outer: for &(base, size) in &regions {
            let mut off = 0u64;
            while off < size {
                if scanned >= SCAN_BUDGET_BYTES || hits.len() >= MAX_HITS {
                    break 'outer;
                }
                let n = (size - off).min(SCAN_CHUNK_BYTES as u64) as usize;
                if self.read_into(base + off, &mut buf[..n]) {
                    match_triples(&buf[..n], base + off, bounds, MAX_HITS, &mut hits);
                }
                scanned += n as u64;
                // Overlap by 8 bytes so a triple straddling two chunks is still seen.
                off += if n > 8 { n as u64 - 8 } else { n as u64 };
            }
        }
        hits.sort_unstable();
        hits.dedup();
        (hits, scanned, regions.len())
    }

    /// Re-reads `candidates`, keeping those inside `bounds`.
    pub fn next_scan(&self, candidates: &[u64], bounds: &TripleBounds) -> Vec<u64> {
        refine(candidates, bounds, |a| {
            let mut b = [0u8; 12];
            self.read_into(a, &mut b).then_some(b)
        })
    }

    /// The current triple at `addr`.
    pub fn read_triple(&self, addr: u64) -> Option<[f32; 3]> {
        let mut b = [0u8; 12];
        self.read_into(addr, &mut b).then(|| {
            let v = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
            [v(0), v(4), v(8)]
        })
    }
}

#[cfg(windows)]
impl Drop for ProcessScanner {
    fn drop(&mut self) {
        // SAFETY: the handle came from `OpenProcess` in `open` and is closed exactly once.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// The process id owning window `hwnd` (0 when the window is gone).
#[cfg(windows)]
pub fn pid_for_hwnd(hwnd: u64) -> u32 {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    // SAFETY: `pid` is a stack out-pointer; a stale window handle only yields 0.
    unsafe {
        let _ =
            GetWindowThreadProcessId(HWND(hwnd as isize as *mut std::ffi::c_void), Some(&mut pid));
    }
    pid
}

/// File and folder names in the install around `exe` (its folder and one level below), the
/// input Stage-0 anti-cheat detection matches signatures against.
pub fn install_entries(exe: &std::path::Path) -> Vec<String> {
    let mut out = vec![exe.display().to_string()];
    let Some(dir) = exe.parent() else {
        return out;
    };
    let mut push_dir =
        |d: &std::path::Path, out: &mut Vec<String>, depth: u8| -> Vec<std::path::PathBuf> {
            let mut subdirs = Vec::new();
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten() {
                    let p = e.path();
                    out.push(p.display().to_string());
                    if depth > 0 && p.is_dir() {
                        subdirs.push(p);
                    }
                }
            }
            subdirs
        };
    for sub in push_dir(dir, &mut out, 1) {
        push_dir(&sub, &mut out, 0);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(buf: &mut [u8], at: usize, v: [f32; 3]) {
        for (i, f) in v.iter().enumerate() {
            buf[at + 4 * i..at + 4 * i + 4].copy_from_slice(&f.to_le_bytes());
        }
    }

    /// The true position is found among decoys; moving keeps only the address that moved with
    /// the screen; NaN and out-of-range triples never match.
    #[test]
    fn a_position_is_found_then_narrowed_by_moving() {
        let mut mem = vec![0u8; 4096];
        put(&mut mem, 100 * 4, [10.5, 65.62, -3.25]); // the player
        put(&mut mem, 300 * 4, [10.9, 64.0, -3.9]); // a decoy that stays put
        put(&mut mem, 500 * 4, [f32::NAN, 65.0, -3.0]);
        put(&mut mem, 700 * 4, [99.0, 65.0, -3.0]);
        let b = TripleBounds::around_block([10, 64, -4]);
        let mut hits = Vec::new();
        match_triples(&mem, 0x1000, &b, 100, &mut hits);
        assert_eq!(hits, vec![0x1000 + 400, 0x1000 + 1200]);
        // The player walks to x = 14; the screen shows 14.
        put(&mut mem, 100 * 4, [14.2, 65.62, -3.25]);
        let b2 = TripleBounds::around_block([14, 64, -4]);
        let kept = refine(&hits, &b2, |a| {
            let at = (a - 0x1000) as usize;
            mem.get(at..at + 12).map(|s| s.try_into().unwrap())
        });
        assert_eq!(kept, vec![0x1000 + 400]);
    }

    /// The hit cap bounds a pass over memory full of matches.
    #[test]
    fn a_pass_stops_at_its_hit_cap() {
        let mut mem = vec![0u8; 1200];
        for i in 0..100 {
            put(&mut mem, i * 12, [1.0, 1.0, 1.0]);
        }
        let mut hits = Vec::new();
        match_triples(
            &mem,
            0,
            &TripleBounds::around_block([1, 1, 1]),
            7,
            &mut hits,
        );
        assert_eq!(hits.len(), 7);
    }
}
