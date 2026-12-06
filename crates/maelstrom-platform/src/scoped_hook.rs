//! `scoped_hook`: Verified, fail-closed RAII detour hook transaction matching
//! `tools/w101_ui_tree.py`'s `_ScopedHook` (signature verification before install,
//! exact displaced-byte backup, and verified read-back restoration on teardown).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.hook.scoped-transaction",
        inputs: &["hook-spec"],
        outputs: &["install-restore-receipt"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

/// Abstract read/write memory transport (unit-tested offline; live Win32 use requires
/// explicit owner authorization under `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`).
pub trait HookMemoryTransport {
    fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String>;
    fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedHookSpec {
    pub name: String,
    pub entry_addr: u64,
    pub expected_original_bytes: Vec<u8>,
    pub detour_bytes: Vec<u8>,
}

/// Active verified hook transaction that restores and re-verifies displaced bytes.
#[derive(Debug)]
pub struct ScopedHookTransaction {
    spec: ScopedHookSpec,
    installed: bool,
}

impl ScopedHookTransaction {
    /// Verifies `entry_addr` matches `expected_original_bytes`, installs `detour_bytes`,
    /// and verifies read-back before returning the active transaction.
    pub fn install(
        transport: &mut impl HookMemoryTransport,
        spec: ScopedHookSpec,
    ) -> Result<Self, String> {
        if spec.expected_original_bytes.is_empty()
            || spec.expected_original_bytes.len() != spec.detour_bytes.len()
        {
            return Err("hook-length-mismatch".into());
        }
        let observed = transport.read_bytes(spec.entry_addr, spec.expected_original_bytes.len())?;
        if observed != spec.expected_original_bytes {
            return Err(format!("hook-signature-mismatch:{}", spec.name));
        }
        transport.write_bytes(spec.entry_addr, &spec.detour_bytes)?;
        let verify = transport.read_bytes(spec.entry_addr, spec.detour_bytes.len())?;
        if verify != spec.detour_bytes {
            let _ = transport.write_bytes(spec.entry_addr, &spec.expected_original_bytes);
            return Err(format!("hook-install-verify-failed:{}", spec.name));
        }
        Ok(Self {
            spec,
            installed: true,
        })
    }

    pub fn is_installed(&self) -> bool {
        self.installed
    }

    /// Restores the exact original displaced bytes and verifies read-back.
    pub fn restore_and_verify(
        &mut self,
        transport: &mut impl HookMemoryTransport,
    ) -> Result<(), String> {
        if !self.installed {
            return Ok(());
        }
        transport.write_bytes(self.spec.entry_addr, &self.spec.expected_original_bytes)?;
        let observed = transport.read_bytes(
            self.spec.entry_addr,
            self.spec.expected_original_bytes.len(),
        )?;
        if observed != self.spec.expected_original_bytes {
            return Err(format!("hook-restore-verify-failed:{}", self.spec.name));
        }
        self.installed = false;
        Ok(())
    }
}

/// Executes an offline, in-memory `ScopedHookTransaction` install + `restore_and_verify`
/// round-trip against `initial_memory` (zero live process contact).
pub fn dry_run_hook_roundtrip(spec: ScopedHookSpec, initial_memory: &[u8]) -> Result<(), String> {
    struct SliceTransport {
        base: u64,
        buf: Vec<u8>,
    }
    impl HookMemoryTransport for SliceTransport {
        fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
            let off = addr
                .checked_sub(self.base)
                .ok_or_else(|| "addr-below-base".to_string())? as usize;
            self.buf
                .get(off..off + len)
                .map(|s| s.to_vec())
                .ok_or_else(|| "slice-out-of-bounds".to_string())
        }
        fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
            let off = addr
                .checked_sub(self.base)
                .ok_or_else(|| "addr-below-base".to_string())? as usize;
            let dst = self
                .buf
                .get_mut(off..off + data.len())
                .ok_or_else(|| "slice-out-of-bounds".to_string())?;
            dst.copy_from_slice(data);
            Ok(())
        }
    }
    let mut transport = SliceTransport {
        base: spec.entry_addr,
        buf: initial_memory.to_vec(),
    };
    let mut tx = ScopedHookTransaction::install(&mut transport, spec)?;
    tx.restore_and_verify(&mut transport)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MockHookMem {
        bytes: BTreeMap<u64, u8>,
    }

    impl HookMemoryTransport for MockHookMem {
        fn read_bytes(&mut self, addr: u64, len: usize) -> Result<Vec<u8>, String> {
            (0..len)
                .map(|i| {
                    self.bytes
                        .get(&(addr + i as u64))
                        .copied()
                        .ok_or_else(|| format!("unmapped:0x{:X}", addr + i as u64))
                })
                .collect()
        }

        fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
            for (i, &b) in data.iter().enumerate() {
                self.bytes.insert(addr + i as u64, b);
            }
            Ok(())
        }
    }

    #[test]
    fn scoped_hook_verifies_signature_installs_and_restores_cleanly() {
        let mut mem = MockHookMem::default();
        let entry = 0x1400_1000u64;
        let orig = vec![0xF2, 0x0F, 0x10, 0x40, 0x58];
        let detour = vec![0xE9, 0x11, 0x22, 0x33, 0x00];
        mem.write_bytes(entry, &orig).unwrap();

        let bad_spec = ScopedHookSpec {
            name: "ReviewedPlayerHook".into(),
            entry_addr: entry,
            expected_original_bytes: vec![0x90; 5],
            detour_bytes: detour.clone(),
        };
        assert!(ScopedHookTransaction::install(&mut mem, bad_spec).is_err());

        let spec = ScopedHookSpec {
            name: "ReviewedPlayerHook".into(),
            entry_addr: entry,
            expected_original_bytes: orig.clone(),
            detour_bytes: detour.clone(),
        };
        let mut tx = ScopedHookTransaction::install(&mut mem, spec).expect("install");
        assert!(tx.is_installed());
        assert_eq!(mem.read_bytes(entry, 5).unwrap(), detour);

        tx.restore_and_verify(&mut mem).expect("restore");
        assert!(!tx.is_installed());
        assert_eq!(mem.read_bytes(entry, 5).unwrap(), orig);
    }
}
