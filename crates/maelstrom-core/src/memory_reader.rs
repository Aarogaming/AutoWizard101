#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `memory_reader`: Game-neutral, strictly read-only byte-slice memory transport contract.
//!
//! Hoisted from `maelstrom-w101::memory_decoders` (Stage 3c of `maelstrom-w101` extraction)
//! so platform transports (such as `Win32ReadOnlyMemoryReader`) depend only on `maelstrom-core`
//! while game-specific struct decoders live cleanly in game adapters or opt-in diagnostics.
//!
//! # Safety Invariants
//! - Read-only trait surface (`read_bytes(&mut self, addr, len)` only; zero write methods).
//! - Deterministic `SparseMockMemory` test harness rejects any unmapped byte read fail-closed.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.memory.read-contract",
        inputs: &["address-range"],
        outputs: &["bytes"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Abstract read-only byte-slice transport (Win32 `ReadProcessMemory` or offline mock).
pub trait MemoryReader {
    /// Reads `len` bytes starting at virtual address `addr`, failing closed on unmapped or invalid ranges.
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String>;
}

/// Deterministic offline byte-map mock implementing [`MemoryReader`] for read-only decoder tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SparseMockMemory {
    pages: BTreeMap<u64, u8>,
}

impl SparseMockMemory {
    /// Writes `data` sequentially starting at `addr` in the offline mock address space.
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.pages.insert(addr + i as u64, b);
        }
    }

    /// Writes a little-endian `u32` at `addr`.
    pub fn write_u32_le(&mut self, addr: u64, val: u32) {
        self.write_bytes(addr, &val.to_le_bytes());
    }

    /// Writes a little-endian `u64` at `addr`.
    pub fn write_u64_le(&mut self, addr: u64, val: u64) {
        self.write_bytes(addr, &val.to_le_bytes());
    }

    /// Writes a little-endian `f32` at `addr`.
    pub fn write_f32_le(&mut self, addr: u64, val: f32) {
        self.write_bytes(addr, &val.to_le_bytes());
    }
}

impl MemoryReader for SparseMockMemory {
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let b = self
                .pages
                .get(&(addr + i as u64))
                .copied()
                .ok_or_else(|| format!("unmapped-read:0x{:X}", addr + i as u64))?;
            out.push(b);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_mock_memory_reads_written_bytes_and_fails_on_unmapped() {
        let mut mem = SparseMockMemory::default();
        mem.write_u32_le(0x1000, 0xCAFE_BABE);
        assert_eq!(
            mem.read_bytes(0x1000, 4).unwrap(),
            0xCAFE_BABEu32.to_le_bytes()
        );
        assert!(mem
            .read_bytes(0x1004, 1)
            .unwrap_err()
            .contains("unmapped-read"));
    }
}
