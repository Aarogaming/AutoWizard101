//! Files deliberately removed once a replacement took over.
//!
//! Closed claims and old result reports keep naming such files, and rewriting those records would
//! falsify them. `crates/xtask/retired_paths.txt` tells the board and claim gates that a listed
//! absence is intended. It cannot be used to excuse any other loss: a line without a replacement
//! that exists, or whose retired path is back in the checkout, fails the gate.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// One `retired/path => replacement/path` per line; blank lines and `#` comments are skipped.
pub const RECORD: &str = "crates/xtask/retired_paths.txt";

/// The retired paths of the repository at `root`. A repository without a record has none.
pub fn retired_paths(root: &Path) -> Result<BTreeSet<String>, String> {
    let raw = match fs::read_to_string(root.join(RECORD)) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(format!("read {RECORD}: {e}")),
    };
    let mut retired = BTreeSet::new();
    for line in raw.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (gone, replacement) = line
            .split_once("=>")
            .map(|(gone, replacement)| (gone.trim(), replacement.trim()))
            .filter(|(gone, replacement)| !gone.is_empty() && !replacement.is_empty())
            .ok_or_else(|| format!("{RECORD}: expected `retired => replacement`: {line}"))?;
        if root.join(gone).exists() {
            return Err(format!("{RECORD}: retired path is back: {gone}"));
        }
        if !root.join(replacement).is_file() {
            return Err(format!(
                "{RECORD}: replacement for {gone} is not a file: {replacement}"
            ));
        }
        retired.insert(gone.to_string());
    }
    Ok(retired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!("retired-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("crates/xtask")).expect("mkdir fixture");
            fs::write(root.join("new.rs"), "").expect("write replacement");
            Self(root)
        }

        fn read(&self, record: &str) -> Result<BTreeSet<String>, String> {
            fs::write(self.0.join(RECORD), record).expect("write record");
            retired_paths(&self.0)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_listed_absence_with_an_existing_replacement_is_retired() {
        let fixture = Fixture::new("listed");
        assert_eq!(retired_paths(&fixture.0), Ok(BTreeSet::new()));
        assert_eq!(
            fixture.read("# why\n\ntools/old.py => new.rs\n"),
            Ok(BTreeSet::from([String::from("tools/old.py")]))
        );
    }

    #[test]
    fn a_record_that_could_hide_a_loss_fails() {
        let fixture = Fixture::new("hides");
        for (record, why) in [
            ("tools/old.py\n", "expected"),
            ("tools/old.py =>\n", "expected"),
            ("=> new.rs\n", "expected"),
            ("tools/old.py => gone.rs\n", "is not a file"),
            ("tools/old.py => crates\n", "is not a file"),
            ("new.rs => new.rs\n", "retired path is back"),
        ] {
            let error = fixture.read(record).expect_err(record);
            assert!(error.contains(why), "{record:?}: {error}");
        }
    }
}
