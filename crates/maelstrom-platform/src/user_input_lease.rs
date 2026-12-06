//! `user_input_lease`: the per-user input lease that the C# app and Rust live runs must share.
//!
//! `ProjectMaelstrom.Utilities.GameInputLease` always locks
//! `<LocalAppData>\Maelstrom\session-locks\game-input.lock`, whatever data root it is given. A Rust
//! controller that locks only its own data directory can therefore drive the client at the same
//! time as the C# app. This module takes the per-user lease as well and fails closed if it cannot.
//!
//! The resident deck host (`lease-acquire` in `deck_pipe_server`) acquires this lease whenever
//! configured via [`crate::deck_pipe_server::RustJobDeckHost::with_local_app_data`] (wired by
//! live `--serve-pipe`, `--serve-pipe-once`, and `--run-host` entrypoints).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.input.user-lease",
        inputs: &["local-app-data"],
        outputs: &["user-lease"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use std::path::{Path, PathBuf};

use crate::input_lease::OsGameInputLease;

/// The lease directory under a LocalAppData root. Mirrors `GameInputLease.DirectoryPath`.
pub fn user_lease_dir(local_app_data: &Path) -> PathBuf {
    local_app_data.join("Maelstrom").join("session-locks")
}

/// The current user's LocalAppData, from the same shell API .NET's `GetFolderPath` uses, so an
/// overridden `LOCALAPPDATA` variable cannot move one runtime's lock away from the other's.
#[cfg(windows)]
pub fn known_local_app_data() -> Result<PathBuf, String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    // SAFETY: the folder id is a static GUID and no token is passed, so the call reads the current
    // user's folder. On success it returns a NUL-terminated buffer that is copied once and then
    // freed once with `CoTaskMemFree`, as the API requires.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("cannot locate LocalAppData for the input lease: {e}"))?;
        let text = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        text.map(PathBuf::from)
            .map_err(|e| format!("LocalAppData path is not valid UTF-16: {e}"))
    }
}

/// Both leases a live Rust input owner holds. Fields drop in order, so the shared per-user lease is
/// released first and the data-directory lease after it.
#[derive(Debug)]
pub struct UserInputLease {
    _user: Option<OsGameInputLease>,
    _data: OsGameInputLease,
}

impl UserInputLease {
    /// Takes the data-directory lease that the resident host still uses, then the per-user lease.
    /// That order leaves the real user's lock untouched when the data directory is already owned.
    /// `local_app_data` is injected so tests never touch the real user's lock.
    pub fn acquire(owner: &str, local_app_data: &Path, data_dir: &Path) -> Result<Self, String> {
        if !local_app_data.is_absolute() {
            return Err(format!(
                "the shared input lease needs an absolute LocalAppData path, got '{}'",
                local_app_data.display()
            ));
        }
        let data = OsGameInputLease::acquire(owner, data_dir)?;
        let user_dir = user_lease_dir(local_app_data);
        // Locking the same file twice would refuse ourselves.
        let user = if same_directory(data_dir, &user_dir) {
            None
        } else {
            Some(OsGameInputLease::acquire(owner, &user_dir)?)
        };
        Ok(Self {
            _user: user,
            _data: data,
        })
    }

    /// Returns the owner identifier recorded on this lease.
    pub fn owner(&self) -> &str {
        self._data.owner()
    }

    /// Returns `true` when a separate per-user lease file is held alongside the data-dir lock.
    pub fn shares_user_lease(&self) -> bool {
        self._user.is_some()
    }

    /// Explicitly releases the shared per-user lease first, then the data-directory lease.
    pub fn release(self) -> Result<(), String> {
        let user_res = match self._user {
            Some(user) => user.release(),
            None => Ok(()),
        };
        let data_res = self._data.release();
        user_res?;
        data_res
    }
}

/// False when either path cannot be resolved; the second lock attempt then decides.
fn same_directory(existing: &Path, other: &Path) -> bool {
    matches!(
        (existing.canonicalize(), other.canonicalize()),
        (Ok(a), Ok(b)) if a == b
    )
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_shared_user_lease_refuses_a_second_controller_whatever_its_data_dir() {
        let base = tempfile::tempdir().expect("tempdir");
        let first_data = tempfile::tempdir().expect("tempdir");
        let second_data = tempfile::tempdir().expect("tempdir");
        let shared = user_lease_dir(base.path());

        // Stand-in for the C# app, which locks only the per-user directory.
        let native = OsGameInputLease::acquire("native-app", &shared).expect("native");
        assert!(UserInputLease::acquire("runner", base.path(), first_data.path()).is_err());
        // The refused attempt must not leave the data directory held or dirty.
        drop(
            OsGameInputLease::acquire("after-refusal", first_data.path()).expect("data dir clean"),
        );
        drop(native);

        let held = UserInputLease::acquire("runner", base.path(), first_data.path()).expect("run");
        assert!(OsGameInputLease::acquire("native-app", &shared).is_err());
        assert!(OsGameInputLease::acquire("host", first_data.path()).is_err());
        assert!(UserInputLease::acquire("runner-2", base.path(), second_data.path()).is_err());
        drop(held);
        drop(OsGameInputLease::acquire("native-app", &shared).expect("released clean"));
    }

    #[test]
    fn a_busy_data_dir_never_touches_the_user_lease() {
        let base = tempfile::tempdir().expect("tempdir");
        let data = tempfile::tempdir().expect("tempdir");
        let host = OsGameInputLease::acquire("host", data.path()).expect("host");
        assert!(UserInputLease::acquire("runner", base.path(), data.path()).is_err());
        assert!(!user_lease_dir(base.path()).exists());
        drop(host);
    }

    #[test]
    fn pointing_the_data_dir_at_the_shared_directory_does_not_refuse_itself() {
        let base = tempfile::tempdir().expect("tempdir");
        let shared = user_lease_dir(base.path());
        let held = UserInputLease::acquire("runner", base.path(), &shared).expect("acquire");
        assert!(OsGameInputLease::acquire("native-app", &shared).is_err());
        drop(held);
    }

    #[test]
    fn a_relative_local_app_data_fails_closed() {
        let data = tempfile::tempdir().expect("tempdir");
        assert!(UserInputLease::acquire("runner", Path::new(""), data.path()).is_err());
        assert!(UserInputLease::acquire("runner", Path::new("relative"), data.path()).is_err());
    }
}
