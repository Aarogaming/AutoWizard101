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

/// One rule a record's bytes must satisfy, at a byte offset from the record start. Packs
/// declare these (`record-signatures.json`) from a sourced layout; the engine knows no game.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FieldRule {
    /// Little-endian `u32` equal to `value`.
    U32Eq { at: u64, value: u32 },
    /// An 8-byte-aligned user-space pointer.
    Pointer { at: u64 },
    /// `count` consecutive `f32`s, each zero or normal (finite, not subnormal) and at most
    /// `max_abs` in magnitude.
    F32Finite { at: u64, count: u32, max_abs: f32 },
    /// One `f32` within `[min, max]`.
    F32Range { at: u64, min: f32, max: f32 },
}

impl FieldRule {
    fn end(&self) -> u64 {
        match self {
            FieldRule::U32Eq { at, .. } | FieldRule::F32Range { at, .. } => at + 4,
            FieldRule::Pointer { at } => at + 8,
            FieldRule::F32Finite { at, count, .. } => at + 4 * u64::from(*count),
        }
    }
}

/// A record kind found by structure: every rule must hold. `value_at` is where the value a
/// binding reads starts (e.g. a pose triple).
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordSignature {
    /// Record start alignment in bytes.
    pub align: u64,
    /// Rules, cheapest and most selective first.
    pub fields: Vec<FieldRule>,
    /// Offset of the bound value inside the record.
    pub value_at: u64,
}

/// Largest record span a signature may cover; bounds the chunk overlap.
pub const MAX_RECORD_SPAN: u64 = 0x2000;

impl RecordSignature {
    /// Bytes from the record start to the end of its last rule.
    pub fn span(&self) -> u64 {
        self.fields.iter().map(FieldRule::end).max().unwrap_or(0)
    }

    /// Checks the signature is usable: aligned, non-empty, within [`MAX_RECORD_SPAN`].
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.align, 1 | 2 | 4 | 8 | 16) || self.fields.is_empty() {
            return Err("record signature needs align 1/2/4/8/16 and at least one rule".into());
        }
        if self.span() > MAX_RECORD_SPAN || self.value_at >= MAX_RECORD_SPAN {
            return Err(format!(
                "record signature spans more than 0x{MAX_RECORD_SPAN:X} bytes"
            ));
        }
        Ok(())
    }

    /// True when `rec` (bytes from the record start, at least [`Self::span`] long) matches.
    /// hot_path
    pub fn matches(&self, rec: &[u8]) -> bool {
        let f32_at = |at: u64| -> Option<f32> {
            let at = at as usize;
            rec.get(at..at + 4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        self.fields.iter().all(|rule| match *rule {
            FieldRule::U32Eq { at, value } => {
                let at = at as usize;
                rec.get(at..at + 4)
                    .is_some_and(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == value)
            }
            FieldRule::Pointer { at } => {
                let at = at as usize;
                rec.get(at..at + 8).is_some_and(|b| {
                    let mut q = [0u8; 8];
                    q.copy_from_slice(b);
                    let v = u64::from_le_bytes(q);
                    // Windows x64 user space; below 64 KiB is never mapped.
                    (0x1_0000..0x8000_0000_0000).contains(&v) && v % 8 == 0
                })
            }
            FieldRule::F32Finite { at, count, max_abs } => (0..u64::from(count)).all(|i| {
                f32_at(at + 4 * i).is_some_and(|v| {
                    // Subnormals are pointer halves and padding, never game coordinates.
                    (v == 0.0 || v.is_normal()) && v.abs() <= max_abs
                })
            }),
            FieldRule::F32Range { at, min, max } => {
                f32_at(at).is_some_and(|v| v >= min && v <= max)
            }
        })
    }
}

/// Appends the address of every aligned record start in `buf[..scan_len]` (mapped at `base`)
/// whose bytes match `sig`; `buf` must hold `span` bytes past `scan_len` where readable.
/// Stops at `cap` entries.
/// hot_path
pub fn match_records(
    buf: &[u8],
    base: u64,
    scan_len: usize,
    sig: &RecordSignature,
    cap: usize,
    out: &mut Vec<u64>,
) {
    let span = sig.span() as usize;
    let align = sig.align as usize;
    let mut at = (align - (base % sig.align) as usize) % align;
    while at < scan_len && at + span <= buf.len() && out.len() < cap {
        if sig.matches(&buf[at..at + span]) {
            out.push(base + at as u64);
        }
        at += align;
    }
}

/// Furthest a field may sit from the start of the object a pointer leads to, when searching
/// pointer paths backwards (game objects are a few KB; 4 KB covers a component's fields).
pub const MAX_FIELD_OFFSET: u64 = 0x1000;
/// Most pointer hits one backward level keeps.
pub const MAX_POINTER_HITS: usize = 200_000;

/// One step of a pointer path: memory at `at` holds a pointer `value`, and `value + offset`
/// is the address one level closer to the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PointerHit {
    pub at: u64,
    pub value: u64,
    pub offset: u64,
}

/// Appends a [`PointerHit`] for every 8-byte-aligned `u64` in `buf` (mapped at `base`) whose
/// value lies at most `max_off` below some address in `targets` (sorted ascending); the
/// offset is to the nearest target at or above it. Stops at `cap` entries.
/// hot_path
pub fn match_pointers(
    buf: &[u8],
    base: u64,
    targets: &[u64],
    max_off: u64,
    cap: usize,
    out: &mut Vec<PointerHit>,
) {
    let (Some(&lo), Some(&hi)) = (targets.first(), targets.last()) else {
        return;
    };
    let lo = lo.saturating_sub(max_off);
    let mut at = (8 - (base % 8) as usize) % 8;
    while at + 8 <= buf.len() && out.len() < cap {
        let mut b = [0u8; 8];
        b.copy_from_slice(&buf[at..at + 8]);
        let v = u64::from_le_bytes(b);
        if v >= lo && v <= hi {
            let i = targets.partition_point(|&t| t < v);
            if let Some(&t) = targets.get(i) {
                if t - v <= max_off {
                    out.push(PointerHit {
                        at: base + at as u64,
                        value: v,
                        offset: t - v,
                    });
                }
            }
        }
        at += 8;
    }
}

/// A static pointer path: read the pointer at `module_base + rva`, add `offsets[0]`, read the
/// pointer there, add the next offset, and so on; after the last offset the address is the
/// target. Valid across restarts as long as the executable is the same build.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PointerPath {
    pub rva: u64,
    pub offsets: Vec<u64>,
    pub target: u64,
}

/// Paths from the module to a target, from backward levels: `levels[0]` holds pointers to the
/// targets, `levels[1]` pointers to `levels[0]` hits, and so on. A hit stored inside
/// `module` (`(base, size)`) starts a path; it is followed forward level by level down to a
/// target. At most `cap` paths, shortest first.
pub fn assemble_paths(
    levels: &[Vec<PointerHit>],
    module: (u64, u64),
    cap: usize,
) -> Vec<PointerPath> {
    let in_module = |a: u64| a >= module.0 && a < module.0 + module.1;
    let mut out = Vec::new();
    for (depth, level) in levels.iter().enumerate() {
        for start in level.iter().filter(|h| in_module(h.at)) {
            let mut offsets = vec![start.offset];
            let mut addr = start.value + start.offset;
            let mut ok = true;
            for below in levels[..depth].iter().rev() {
                match below.iter().find(|h| h.at == addr) {
                    Some(h) => {
                        offsets.push(h.offset);
                        addr = h.value + h.offset;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                out.push(PointerPath {
                    rva: start.at - module.0,
                    offsets,
                    target: addr,
                });
                if out.len() >= cap {
                    return out;
                }
            }
        }
    }
    out
}

/// A run of nearby hits: addresses within `max_gap` of the previous one. Many entities'
/// positions stored at a fixed stride in one array (an ECS component pool) show up as one
/// cluster with a dominant `stride`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HitCluster {
    pub start: u64,
    pub end: u64,
    pub count: usize,
    /// The most common gap between consecutive hits (0 for a single hit).
    pub stride: u64,
}

/// Groups sorted `addrs` into clusters whose consecutive gaps are at most `max_gap`.
pub fn cluster_hits(addrs: &[u64], max_gap: u64) -> Vec<HitCluster> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < addrs.len() {
        let mut j = i + 1;
        while j < addrs.len() && addrs[j] - addrs[j - 1] <= max_gap {
            j += 1;
        }
        let mut gaps: Vec<u64> = addrs[i..j].windows(2).map(|w| w[1] - w[0]).collect();
        gaps.sort_unstable();
        let mut stride = 0;
        let mut best = 0;
        let mut k = 0;
        while k < gaps.len() {
            let mut m = k;
            while m < gaps.len() && gaps[m] == gaps[k] {
                m += 1;
            }
            if m - k > best {
                best = m - k;
                stride = gaps[k];
            }
            k = m;
        }
        out.push(HitCluster {
            start: addrs[i],
            end: addrs[j - 1],
            count: j - i,
            stride,
        });
        i = j;
    }
    out
}

/// Bytes between consecutive records in Bedrock's per-entity hitbox array (live, 2026-12-09,
/// Minecraft for Windows: records at +0x20, +0xB8, +0x150, ... of the array block).
pub const BEDROCK_HITBOX_STRIDE: usize = 0x98;

/// One entity's hitbox record: the axis-aligned box (feet at `min.y`) and its velocity.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct HitboxRecord {
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Words 12..15 of the record: per-tick motion (y is gravity, -0.08, on the ground).
    pub velocity: [f32; 3],
}

impl HitboxRecord {
    /// Feet centre: the middle of the box's base.
    pub fn feet(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) / 2.0,
            self.min[1],
            (self.min[2] + self.max[2]) / 2.0,
        ]
    }
    /// `[width, height]`, comparable with the codex `collision_box`.
    pub fn size(&self) -> [f32; 2] {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }
}

/// Parses consecutive records from `buf` (the array's first record at offset 0), stopping
/// at the first that is not a plausible entity box (non-finite, inverted, or wider than 8
/// blocks): the end of the live entries.
pub fn parse_hitbox_records(buf: &[u8], stride: usize) -> Vec<HitboxRecord> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 60 <= buf.len() {
        let v = |i: usize| f32_at(buf, at + 4 * i).unwrap_or(f32::NAN);
        let rec = HitboxRecord {
            min: [v(0), v(1), v(2)],
            max: [v(3), v(4), v(5)],
            velocity: [v(12), v(13), v(14)],
        };
        let [w, h] = rec.size();
        let ok = rec.min.iter().chain(rec.max.iter()).all(|f| f.is_finite())
            && w > 0.0
            && w <= 8.0
            && h > 0.0
            && h <= 8.0
            && (rec.max[2] - rec.min[2]) > 0.0;
        if !ok {
            break;
        }
        out.push(rec);
        at += stride;
    }
    out
}

/// Finds the longest run of hitbox records at `stride` among `hits` (addresses of position
/// triples near the player, from an area scan), by content: each hit is tried as a record's
/// `min` corner, the run is extended backwards while the previous slot is also a valid
/// record, then parsed forwards. Returns `(first_record, count)` of the longest run (at
/// least `min_count`). `read(addr, len)` reads target memory. Works after a restart, where
/// heap addresses change, because nothing here depends on a remembered address.
pub fn locate_hitbox_array(
    hits: &[u64],
    stride: usize,
    min_count: usize,
    mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>,
) -> Option<(u64, usize)> {
    let mut best: Option<(u64, usize)> = None;
    let mut seen = std::collections::BTreeSet::new();
    for &h in hits {
        // Cheap screen: this slot and the next must both parse.
        let Some(two) = read(h, stride * 2) else {
            continue;
        };
        if parse_hitbox_records(&two, stride).len() < 2 {
            continue;
        }
        let mut start = h;
        while start >= stride as u64 {
            let prev = start - stride as u64;
            match read(prev, stride) {
                Some(b) if parse_hitbox_records(&b, stride).len() == 1 => start = prev,
                _ => break,
            }
        }
        if !seen.insert(start) {
            continue;
        }
        let mut count = 0;
        let mut at = start;
        loop {
            let Some(buf) = read(at, stride * 32) else {
                break;
            };
            let n = parse_hitbox_records(&buf, stride).len();
            count += n;
            if n < 32 {
                break;
            }
            at += (stride * 32) as u64;
        }
        if count >= min_count && best.is_none_or(|(_, c)| count > c) {
            best = Some((start, count));
        }
    }
    best
}

/// Appends `(address, value)` for every 4-byte-aligned `f32` in `buf` (mapped at `base`)
/// within `[lo, hi]`. Stops at `cap` entries. The single-value search behind health and
/// other scalar stats: a first pass by value, then differential passes ([`refine_values`]).
/// hot_path
pub fn match_f32(buf: &[u8], base: u64, lo: f32, hi: f32, cap: usize, out: &mut Vec<(u64, f32)>) {
    let mut at = (4 - (base % 4) as usize) % 4;
    while at + 4 <= buf.len() && out.len() < cap {
        if let Some(v) = f32_at(buf, at) {
            if v >= lo && v <= hi {
                out.push((base + at as u64, v));
            }
        }
        at += 4;
    }
}

/// How a differential pass compares each candidate's value now with its previous value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueChange {
    Decreased,
    Increased,
    Changed,
    Unchanged,
    /// Now within `[lo, hi]`, whatever it was before.
    Within(f32, f32),
}

/// Keeps candidates whose current value (from `read`) satisfies `change` against the stored
/// one, storing the current value for the next pass. Unreadable addresses are dropped.
pub fn refine_values(
    candidates: &[(u64, f32)],
    change: ValueChange,
    mut read: impl FnMut(u64) -> Option<f32>,
) -> Vec<(u64, f32)> {
    candidates
        .iter()
        .filter_map(|&(a, before)| {
            let now = read(a)?;
            let keep = now.is_finite()
                && match change {
                    ValueChange::Decreased => now < before,
                    ValueChange::Increased => now > before,
                    ValueChange::Changed => now != before,
                    ValueChange::Unchanged => now == before,
                    ValueChange::Within(lo, hi) => now >= lo && now <= hi,
                };
            keep.then_some((a, now))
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
        self.regions(false)
    }

    /// As [`Self::writable_regions`], minus thread stacks: every region of an allocation
    /// that holds a `PAGE_GUARD` page (how Windows grows a stack). A pointer path through a
    /// stack frame holds only while that frame lives, so static-path searches skip them.
    pub fn heap_regions(&self) -> Vec<(u64, u64)> {
        self.regions(true)
    }

    fn regions(&self, skip_stacks: bool) -> Vec<(u64, u64)> {
        use windows::Win32::System::Memory::{
            VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, PAGE_GUARD, PAGE_READWRITE,
            PAGE_WRITECOPY,
        };
        let mut out = Vec::new();
        let mut stacks = std::collections::BTreeSet::new();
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
            if mbi.State == MEM_COMMIT && prot & PAGE_GUARD.0 != 0 {
                stacks.insert(mbi.AllocationBase as usize as u64);
            }
            if mbi.State == MEM_COMMIT
                && prot & PAGE_GUARD.0 == 0
                && (prot & (PAGE_READWRITE.0 | PAGE_WRITECOPY.0)) != 0
            {
                out.push((base as u64, size as u64, mbi.AllocationBase as usize as u64));
            }
            match base.checked_add(size) {
                Some(next) if next > addr => addr = next,
                _ => break,
            }
        }
        out.into_iter()
            .filter(|(_, _, alloc)| !skip_stacks || !stacks.contains(alloc))
            .map(|(b, s, _)| (b, s))
            .collect()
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

    /// The main executable's image range `(base, size)`: a pointer stored in here is static,
    /// the start of a path that survives a restart (module base plus a fixed offset).
    pub fn main_module(&self) -> Option<(u64, u64)> {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::System::ProcessStatus::{
            EnumProcessModulesEx, GetModuleInformation, LIST_MODULES_DEFAULT, MODULEINFO,
        };
        let mut hmod = HMODULE::default();
        let mut needed = 0u32;
        let mut info = MODULEINFO::default();
        // SAFETY: one-element module array and a correctly sized MODULEINFO; the handle has
        // query and read rights; the first module listed is the main executable.
        unsafe {
            EnumProcessModulesEx(
                self.handle,
                &mut hmod,
                std::mem::size_of::<HMODULE>() as u32,
                &mut needed,
                LIST_MODULES_DEFAULT,
            )
            .ok()?;
            GetModuleInformation(
                self.handle,
                hmod,
                &mut info,
                std::mem::size_of::<MODULEINFO>() as u32,
            )
            .ok()?;
        }
        Some((
            info.lpBaseOfDll as usize as u64,
            u64::from(info.SizeOfImage),
        ))
    }

    /// Every record in heap memory matching `sig`, at most `cap`. Chunks overlap by the
    /// signature span so a record straddling a chunk edge is still seen whole; a chunk whose
    /// overlap is unreadable falls back to the chunk alone. Same byte budget as the other scans.
    pub fn find_records(&self, sig: &RecordSignature, cap: usize) -> Vec<u64> {
        let span = sig.span() as usize;
        let mut out = Vec::new();
        let mut scanned = 0u64;
        let mut buf = vec![0u8; SCAN_CHUNK_BYTES + span];
        'outer: for (base, size) in self.heap_regions() {
            let mut off = 0u64;
            while off < size {
                if scanned >= SCAN_BUDGET_BYTES || out.len() >= cap {
                    break 'outer;
                }
                let n = (size - off).min(SCAN_CHUNK_BYTES as u64) as usize;
                let with_tail = (size - off).min((SCAN_CHUNK_BYTES + span) as u64) as usize;
                let addr = base + off;
                if self.read_into(addr, &mut buf[..with_tail]) {
                    match_records(&buf[..with_tail], addr, n, sig, cap, &mut out);
                } else if self.read_into(addr, &mut buf[..n]) {
                    match_records(&buf[..n], addr, n, sig, cap, &mut out);
                }
                scanned += n as u64;
                off += n as u64;
            }
        }
        out
    }

    /// One backward level: every pointer in writable memory to at most `max_off` below an
    /// address in `targets`. Same bounds as [`Self::first_scan`].
    pub fn pointers_to(&self, targets: &[u64], max_off: u64) -> Vec<PointerHit> {
        let mut sorted = targets.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut hits = Vec::new();
        let mut scanned = 0u64;
        let mut buf = vec![0u8; SCAN_CHUNK_BYTES];
        'outer: for (base, size) in self.heap_regions() {
            let mut off = 0u64;
            while off < size {
                if scanned >= SCAN_BUDGET_BYTES || hits.len() >= MAX_POINTER_HITS {
                    break 'outer;
                }
                let n = (size - off).min(SCAN_CHUNK_BYTES as u64) as usize;
                if self.read_into(base + off, &mut buf[..n]) {
                    match_pointers(
                        &buf[..n],
                        base + off,
                        &sorted,
                        max_off,
                        MAX_POINTER_HITS,
                        &mut hits,
                    );
                }
                scanned += n as u64;
                off += n as u64;
            }
        }
        hits
    }

    /// Follows `path` from the module base now: the address it leads to, if every pointer
    /// on the way is readable.
    pub fn follow(&self, module_base: u64, path: &PointerPath) -> Option<u64> {
        let mut addr = module_base + path.rva;
        for off in &path.offsets {
            let mut b = [0u8; 8];
            if !self.read_into(addr, &mut b) {
                return None;
            }
            addr = u64::from_le_bytes(b).checked_add(*off)?;
        }
        Some(addr)
    }

    /// A first single-value pass over all writable memory: every `f32` within `[lo, hi]`.
    pub fn first_value_scan(&self, lo: f32, hi: f32) -> Vec<(u64, f32)> {
        let mut hits = Vec::new();
        let mut scanned = 0u64;
        let mut buf = vec![0u8; SCAN_CHUNK_BYTES];
        'outer: for (base, size) in self.writable_regions() {
            let mut off = 0u64;
            while off < size {
                if scanned >= SCAN_BUDGET_BYTES || hits.len() >= MAX_HITS {
                    break 'outer;
                }
                let n = (size - off).min(SCAN_CHUNK_BYTES as u64) as usize;
                if self.read_into(base + off, &mut buf[..n]) {
                    match_f32(&buf[..n], base + off, lo, hi, MAX_HITS, &mut hits);
                }
                scanned += n as u64;
                off += n as u64;
            }
        }
        hits
    }

    /// The current `f32` at `addr`.
    pub fn read_f32(&self, addr: u64) -> Option<f32> {
        let mut b = [0u8; 4];
        self.read_into(addr, &mut b).then(|| f32::from_le_bytes(b))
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
    let push_dir =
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

    #[test]
    fn records_are_found_by_every_rule_and_across_a_chunk_edge() {
        let sig: RecordSignature = serde_json::from_str(
            r#"{"align":8,"value_at":8,"fields":[
                {"kind":"u32_eq","at":28,"value":8},
                {"kind":"pointer","at":0},
                {"kind":"f32_finite","at":8,"count":3,"max_abs":1000.0},
                {"kind":"f32_range","at":20,"min":0.01,"max":100.0}]}"#,
        )
        .unwrap();
        sig.validate().unwrap();
        assert_eq!(sig.span(), 32);
        let record = |buf: &mut [u8], at: usize, marker: u32| {
            buf[at..at + 8].copy_from_slice(&0x7FF6_1234_5678u64.to_le_bytes());
            put(buf, at + 8, [1.0, 2.0, 3.0]);
            buf[at + 20..at + 24].copy_from_slice(&1.0f32.to_le_bytes());
            buf[at + 28..at + 32].copy_from_slice(&marker.to_le_bytes());
        };
        let mut buf = vec![0u8; 256];
        record(&mut buf, 16, 8); // match
        record(&mut buf, 64, 7); // wrong marker
        record(&mut buf, 112, 8);
        buf[112..120].copy_from_slice(&3u64.to_le_bytes()); // not a pointer
        record(&mut buf, 160, 8);
        buf[172..176].copy_from_slice(&1.0e-40f32.to_le_bytes()); // subnormal: rejected
        record(&mut buf, 200, 8); // starts before scan_len, ends in the overlap
        let mut out = Vec::new();
        match_records(&buf, 0x1000, 208, &sig, 10, &mut out);
        assert_eq!(out, vec![0x1010, 0x10C8]);
        out.clear();
        match_records(&buf, 0x1000, 200, &sig, 10, &mut out);
        assert_eq!(
            out,
            vec![0x1010],
            "a record starting at scan_len belongs to the next chunk"
        );
    }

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

    /// Two levels back from a target, a pointer stored in the module yields the path
    /// module+rva -> +0x10 -> +0x48 -> target; a heap-only chain yields none.
    #[test]
    fn a_static_pointer_path_is_assembled_back_to_the_module() {
        let target = 0x5000_0048u64;
        let mut mem = vec![0u8; 64];
        // object at 0x5000_0000 (heap); its holder at 0x6000_0010 points to it.
        mem[0..8].copy_from_slice(&0x5000_0000u64.to_le_bytes());
        let mut l0 = Vec::new();
        match_pointers(&mem, 0x6000_0010, &[target], MAX_FIELD_OFFSET, 10, &mut l0);
        assert_eq!(
            l0,
            vec![PointerHit {
                at: 0x6000_0010,
                value: 0x5000_0000,
                offset: 0x48
            }]
        );
        // the module (0x1000_0000, 0x10000) holds at +0x2000 a pointer to the holder's base.
        let l1 = vec![PointerHit {
            at: 0x1000_2000,
            value: 0x6000_0000,
            offset: 0x10,
        }];
        let paths = assemble_paths(&[l0.clone(), l1], (0x1000_0000, 0x10000), 10);
        assert_eq!(
            paths,
            vec![PointerPath {
                rva: 0x2000,
                offsets: vec![0x10, 0x48],
                target
            }]
        );
        assert!(assemble_paths(&[l0], (0x1000_0000, 0x10000), 10).is_empty());
    }

    /// Five positions at a 0x90 stride form one cluster with that stride; a lone far hit is
    /// its own cluster.
    #[test]
    fn entity_positions_at_a_fixed_stride_cluster_together() {
        let mut a: Vec<u64> = (0..5).map(|i| 0x1000 + i * 0x90).collect();
        a.push(0x9_0000);
        let c = cluster_hits(&a, 0x400);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].count, c[0].stride, c[0].start), (5, 0x90, 0x1000));
        assert_eq!((c[1].count, c[1].stride), (1, 0));
    }

    /// Two live records are parsed (feet centre, size, velocity); the zeroed slot after them
    /// ends the walk.
    #[test]
    fn hitbox_records_parse_until_the_first_empty_slot() {
        let s = BEDROCK_HITBOX_STRIDE;
        let mut mem = vec![0u8; 3 * s];
        put(&mut mem, 0, [145.05, -60.0, 73.51]);
        put(&mut mem, 12, [145.95, -59.1, 74.41]);
        put(&mut mem, 48, [0.0, -0.08, 0.0]);
        put(&mut mem, s, [93.4, -60.0, 101.18]);
        put(&mut mem, s + 12, [94.3, -58.13, 102.08]);
        let r = parse_hitbox_records(&mem, s);
        assert_eq!(r.len(), 2);
        let [w, h] = r[0].size();
        assert!((w - 0.9).abs() < 1e-3 && (h - 0.9).abs() < 1e-3);
        assert!((r[1].feet()[0] - 93.85).abs() < 1e-3 && r[1].feet()[1] == -60.0);
        assert_eq!(r[0].velocity[1], -0.08);
    }

    /// A hit in the middle of a five-record array finds the array's first record and its
    /// full length; a lone valid box elsewhere loses to it.
    #[test]
    fn the_hitbox_array_is_located_from_any_hit_inside_it() {
        let s = BEDROCK_HITBOX_STRIDE;
        let base = 0x10_0000u64;
        let mut mem = vec![0u8; 16 * s];
        let rec = |mem: &mut Vec<u8>, i: usize, x: f32| {
            put(mem, i * s, [x, -60.0, 5.0]);
            put(mem, i * s + 12, [x + 0.9, -59.1, 5.9]);
        };
        for i in 2..7 {
            rec(&mut mem, i, 10.0 + i as f32);
        }
        rec(&mut mem, 12, 40.0);
        let read = |a: u64, len: usize| {
            let at = a.checked_sub(base)? as usize;
            Some(mem.get(at..(at + len).min(mem.len()))?.to_vec())
        };
        let hits = [base + 4 * s as u64, base + 12 * s as u64];
        assert_eq!(
            locate_hitbox_array(&hits, s, 2, read),
            Some((base + 2 * s as u64, 5))
        );
    }

    /// A pig's health (10.0) is found among other values; after a hit only the slot that went
    /// down survives, and a second pass on an unchanged value keeps it.
    #[test]
    fn a_hit_narrows_full_health_to_the_hit_mob() {
        let mut mem = vec![0u8; 64];
        for at in [0usize, 8, 20, 40] {
            mem[at..at + 4].copy_from_slice(&10.0f32.to_le_bytes());
        }
        mem[48..52].copy_from_slice(&4.0f32.to_le_bytes());
        let mut c = Vec::new();
        match_f32(&mem, 0x100, 10.0, 10.0, 100, &mut c);
        assert_eq!(
            c.iter().map(|x| x.0).collect::<Vec<_>>(),
            vec![0x100, 0x108, 0x114, 0x128]
        );
        mem[20..24].copy_from_slice(&9.0f32.to_le_bytes());
        let read = |m: &Vec<u8>, a: u64| {
            let i = (a - 0x100) as usize;
            Some(f32::from_le_bytes(m[i..i + 4].try_into().ok()?))
        };
        let hit = refine_values(&c, ValueChange::Decreased, |a| read(&mem, a));
        assert_eq!(hit, vec![(0x114, 9.0)]);
        assert_eq!(
            refine_values(&hit, ValueChange::Unchanged, |a| read(&mem, a)),
            hit
        );
    }
}
