//! `input_lease`: Cross-process OS byte-0 file lock (`game-input.lock`) matching
//! `ProjectMaelstrom.Utilities.GameInputLease` byte-for-byte.
//!
//! Protocol:
//! - Exclusive byte-0 lock on `<dir>/game-input.lock` (`LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY`).
//! - Fails closed if `<dir>/input-recovery-required.txt` exists.
//! - Byte 0 == empty or `b'0'` is clean; `b'1'` indicates unconfirmed prior ownership.
//! - Arms `b'1'` + `sync_all()` before granting input; disarms `b'0'` + `sync_all()` on `Drop`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.input.os-lease",
        inputs: &["lease-directory"],
        outputs: &["lease-state"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct OsGameInputLease {
    file: File,
    owner: String,
    directory: PathBuf,
    disarmed: bool,
}

impl OsGameInputLease {
    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn acquire(owner: impl Into<String>, directory: &Path) -> Result<Self, String> {
        let owner = owner.into();
        if owner.trim().is_empty() || owner.len() > 256 {
            return Err("owner must be 1..=256 non-whitespace characters".into());
        }
        fs::create_dir_all(directory)
            .map_err(|e| format!("failed to create lock dir {}: {e}", directory.display()))?;

        let recovery_notice = directory.join("input-recovery-required.txt");
        if recovery_notice.exists() {
            return Err(format!(
                "input recovery required ({} exists)",
                recovery_notice.display()
            ));
        }

        let lock_path = directory.join("game-input.lock");
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| format!("failed to open {}: {e}", lock_path.display()))?;

        lock_byte_zero(&file)?;

        let mut buf = [0u8; 1];
        file.seek(SeekFrom::Start(0))
            .map_err(|e| format!("seek lock: {e}"))?;
        let n = file.read(&mut buf).map_err(|e| format!("read lock: {e}"))?;
        if n == 1 && buf[0] != b'0' {
            let _ = unlock_byte_zero(&file);
            return Err(format!(
                "unconfirmed prior input ownership (byte0=0x{:02X})",
                buf[0]
            ));
        }

        persist_byte_zero(&mut file, b'1')?;

        Ok(Self {
            file,
            owner,
            directory: directory.to_path_buf(),
            disarmed: false,
        })
    }

    /// Explicitly disarms the lease (`b'0'`) and flushes to disk.
    pub fn release(mut self) -> Result<(), String> {
        self.disarm_inner()
    }

    pub fn read_byte_zero(&mut self) -> Result<Option<u8>, String> {
        let mut buf = [0u8; 1];
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|e| format!("seek lock: {e}"))?;
        let n = self
            .file
            .read(&mut buf)
            .map_err(|e| format!("read lock: {e}"))?;
        Ok(if n == 1 { Some(buf[0]) } else { None })
    }

    fn disarm_inner(&mut self) -> Result<(), String> {
        if self.disarmed {
            return Ok(());
        }
        let res = persist_byte_zero(&mut self.file, b'0');
        let _ = unlock_byte_zero(&self.file);
        if let Err(ref err) = res {
            let notice = self.directory.join("input-recovery-required.txt");
            let _ = fs::write(
                &notice,
                format!("Failed to disarm lease '{}': {err}", self.owner),
            );
        } else {
            self.disarmed = true;
        }
        res
    }
}

impl Drop for OsGameInputLease {
    fn drop(&mut self) {
        let _ = self.disarm_inner();
    }
}

fn persist_byte_zero(file: &mut File, state: u8) -> Result<(), String> {
    file.seek(SeekFrom::Start(0))
        .map_err(|e| format!("seek lock: {e}"))?;
    file.write_all(&[state])
        .map_err(|e| format!("write lock: {e}"))?;
    file.sync_all().map_err(|e| format!("flush lock: {e}"))
}

#[cfg(windows)]
fn lock_byte_zero(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows::Win32::System::IO::OVERLAPPED;

    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    // SAFETY: `handle` is borrowed from open `file`, `overlapped` is zeroed for byte offset 0,
    // and we lock exactly 1 byte (`nNumberOfBytesToLockLow = 1`) exclusively without blocking.
    unsafe {
        LockFileEx(
            handle,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            Some(0),
            1,
            0,
            &mut overlapped,
        )
        .map_err(|e| format!("another Maelstrom routine owns game input: {e}"))
    }
}

#[cfg(windows)]
fn unlock_byte_zero(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::UnlockFileEx;
    use windows::Win32::System::IO::OVERLAPPED;

    let handle = HANDLE(file.as_raw_handle());
    let mut overlapped = OVERLAPPED::default();
    // SAFETY: Matches the exact 1-byte range at offset 0 locked by `lock_byte_zero`.
    unsafe { UnlockFileEx(handle, Some(0), 1, 0, &mut overlapped).map_err(|e| format!("{e}")) }
}

#[cfg(not(windows))]
fn lock_byte_zero(_file: &File) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
fn unlock_byte_zero(_file: &File) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_lease_enforces_exclusivity_arms_one_and_disarms_zero() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut lease = OsGameInputLease::acquire("rust-owner", tmp.path()).expect("acquire");
        assert_eq!(lease.read_byte_zero().unwrap(), Some(b'1'));

        // Second concurrent acquire must fail closed.
        let err = OsGameInputLease::acquire("second-owner", tmp.path()).unwrap_err();
        assert!(
            err.contains("owns game input") || err.contains("process cannot access"),
            "unexpected lock error: {err}"
        );

        lease.release().expect("release");
        assert_eq!(fs::read(tmp.path().join("game-input.lock")).unwrap(), b"0");

        // Dirty byte '1' or recovery notice blocks acquisition.
        fs::write(tmp.path().join("game-input.lock"), b"1").unwrap();
        assert!(OsGameInputLease::acquire("after-crash", tmp.path()).is_err());

        fs::write(tmp.path().join("game-input.lock"), b"0").unwrap();
        fs::write(tmp.path().join("input-recovery-required.txt"), b"held").unwrap();
        assert!(OsGameInputLease::acquire("after-notice", tmp.path()).is_err());
    }
}
