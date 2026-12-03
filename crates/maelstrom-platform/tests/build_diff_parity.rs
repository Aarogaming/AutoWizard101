//! Differential parity test: pure-Rust [`maelstrom_platform::build_diff`] vs the Python
//! reference oracles (`tools/w101_build_diff.py` and `tools/w101_update_hash_pipeline.py`)
//! for `PROP-W101-BUILD-REALIGN-01` Slice S2.

use std::path::Path;
use std::process::Command;

use maelstrom_platform::build_diff::{build_update_hash_report, diff_builds};
use serde_json::Value;

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
}

#[test]
fn rust_build_diff_and_update_hash_report_match_python_oracles_exactly() {
    let cases = [
        (
            "mixed-changed-removed-added-matched",
            "12fe6958newbuild",
            "7c889900reviewed",
            concat!(
                "// --- ns::Duel::GetRound @ 140010a0\n",
                "  call 0x140055660;\n",
                "  return *(int*)(rcx + 0x48);\n",
                "// --- Duel::ReadCombatants @ 14002000\n",
                "  lea rax, [rip + 140099aa0];\n",
                "  return *(void**)(rcx + 0x120);\n",
                "// --- Window::~LegacyWindow @ 14003000\n",
                "  return 0;\n",
            ),
            concat!(
                "// --- ns::Duel::GetRound @ 140088f0\n",
                "  call 0x1400aa770;\n",
                "  return *(int*)(rcx + 0x48);\n",
                "// --- Duel::ReadCombatants @ 14009000\n",
                "  lea rax, [rip + 1400bbcc0];\n",
                "  return *(void**)(rcx + 0x128);\n",
                "// --- CombatHand::ReadPips @ 1400c000\n",
                "  return *(int*)(rcx + 0x20);\n",
            ),
        ),
        (
            "all-matched",
            "aaaa1111bbbb",
            "cccc2222dddd",
            "// --- Player::GetPos @ 14001100\n  return *(float*)(rcx + 0x5c) + 0x14009911;\n",
            "// --- Player::GetPos @ 1400ff00\n  return *(float*)(rcx + 0x5c) + 0x1400aa22;\n",
        ),
        (
            "duplicate-copies-and-non-ascii-word-boundary",
            "dup1111",
            "ref3333",
            concat!(
                "// --- Spell::OnPostLoad @ 14133681\n  return 1;\n",
                "// --- Spell::OnPostLoad @ 141b03ce\n  return 2;\n",
                "// --- Name::Label @ 14004000\n  return L\"\u{e9}14002a3b\";\n",
            ),
            concat!(
                "// --- Spell::OnPostLoad @ 14133681\n  return 1;\n",
                "// --- Spell::OnPostLoad @ 141b03ce\n  return 3;\n",
                "// --- Name::Label @ 14004000\n  return L\"\u{e9}14099aab\";\n",
            ),
        ),
        (
            "msvc-backtick-method-name",
            "tick1111",
            "ref4444",
            concat!(
                "// --- TMPCT::Init @ 14001000\n  return 1;\n",
                "// --- TMPCT::`scalar_deleting_destructor' @ 14002000\n  return 2;\n",
            ),
            concat!(
                "// --- TMPCT::Init @ 14009000\n  return 1;\n",
                "// --- TMPCT::`scalar_deleting_destructor' @ 1400a000\n  return 3;\n",
            ),
        ),
        (
            "empty-unrecognized-fail-closed",
            "empty1111",
            "ref2222",
            "not a decompile export at all",
            "",
        ),
    ];

    let tools_dir = repo_root().join("tools");
    let py_script = r#"
import json, sys
sys.path.insert(0, sys.argv[1])
import w101_build_diff as bd
import w101_update_hash_pipeline as up

new_hash, ref_hash, old_text, new_text = sys.argv[2], sys.argv[3], sys.argv[4], sys.argv[5]
findings = bd.diff_builds(old_text, new_text)
report = up.build_update_hash_report(new_hash, ref_hash, old_text, new_text)

def ser_finding(f):
    return {
        "classification": f.classification,
        "class_name": f.class_name,
        "method_name": f.method_name,
        "old_address": f.old_address,
        "new_address": f.new_address,
        "detail": f.detail,
    }

out = {
    "findings": [ser_finding(f) for f in findings],
    "report": {
        "new_hash": report.new_hash,
        "reviewed_reference_hash": report.reviewed_reference_hash,
        "summary": report.summary,
        "pending": [ser_finding(f) for f in report.pending],
        "carries_over": sorted([list(k) for k in report.carries_over]),
        "recommendation": report.recommendation,
        "safe_to_review": report.safe_to_review,
    },
}
print(json.dumps(out))
"#;

    for (label, new_hash, ref_hash, old_text, new_text) in cases {
        let rust_findings = diff_builds(old_text, new_text);
        let rust_report = build_update_hash_report(new_hash, ref_hash, old_text, new_text);

        let rust_val = serde_json::json!({
            "findings": rust_findings,
            "report": rust_report,
        });

        let output = Command::new("python")
            .arg("-c")
            .arg(py_script)
            .arg(&tools_dir)
            .arg(new_hash)
            .arg(ref_hash)
            .arg(old_text)
            .arg(new_text)
            .output()
            .expect("invoke python oracle");
        assert!(
            output.status.success(),
            "case {label} python failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let py_val: Value = serde_json::from_slice(&output.stdout).expect("parse py output");
        assert_eq!(rust_val, py_val, "parity mismatch on case {label}");
        if label.starts_with("msvc-backtick") {
            assert_eq!(rust_report.pending.len(), 1, "{rust_findings:?}");
            assert_eq!(rust_report.summary.get("matched").copied(), Some(1));
        }
        if label.starts_with("duplicate-copies") {
            assert_eq!(rust_report.pending.len(), 2, "{rust_findings:?}");
        }
    }
}
