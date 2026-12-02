# CORE-AUTOFILL-01 — result

> Rust-canonical update (`CORE-RUST-FIRST-DOCS-01`, HEAD `f553fb94`): this Python tool is now a **reference parity oracle**, not the canonical implementation. The canonical path is `PROP-AUTOFILL-RUST-01`, specified in `docs/RUST_FIRST_AUTOFILL_DIRECTION.md`. The recorded test results below remain historical evidence for the Python envelope and discovery behavior.

## Checks observed

- Historical Python oracle: 6/6 offline unittests passed; formatter check and compileall returned exit code 0 before the Python oracle was retired.
- The Python oracle files are no longer present at HEAD. The Rust canonical implementation is `crates/maelstrom-core/src/skeleton_autofill.rs` under `PROP-AUTOFILL-RUST-01`.
- These results are historical evidence for the original envelope and discovery behavior only; they are not evidence of current runtime capability.
- First test run failed on a missing test import and a deck-sequence boundary case; both were corrected before the passing run above. No production file was changed as part of that correction.

## Known limits

The trace schema is an offline convention (`schemaVersion: 1`), not yet proven identical to a saved `MaelstromSessionRecorder` JSONL file or a Rust `GenericDemonstrationTrace`. A converter/parity fixture is needed before this tool can consume real recorded sessions unchanged. Knowledge binding reads a compiled snapshot object; it does not open SQLite or write indexes.

## Deliverable

- Historical deliverable: a stdlib CLI/library for offline Candidate patch generation with offline tests covering discovery, validation, knowledge binding and determinism.
- Current deliverable: the Rust autofill module and `CandidatePatchSet` pipeline under `PROP-AUTOFILL-RUST-01`.

## Evidence limits

No manifest or calibration file was modified. No C#/Rust build, full test suite, dependency installation, capture, audio, input dispatch, model inference or live qualification was performed. The generated patch is advisory: it does not promote bindings to `Verified` and does not prove gameplay. Runtime consumption and replay-based verification remain separate integration work under `PROP-KNOWLEDGE-BIND-01` and `PROP-AUTOFILL-01`.
