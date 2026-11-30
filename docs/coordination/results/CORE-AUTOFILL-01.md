# CORE-AUTOFILL-01 — result

> Rust-canonical update (`CORE-RUST-FIRST-DOCS-01`, HEAD `f553fb94`): this Python tool is now a **reference parity oracle**, not the canonical implementation. The canonical path is `PROP-AUTOFILL-RUST-01`, specified in `docs/RUST_FIRST_AUTOFILL_DIRECTION.md`. The recorded test results below remain historical evidence for the Python envelope and discovery behavior.

## Checks observed

- `python -m unittest discover -s tools/tests -p test_skeleton_autofill.py -v`: `Ran 6 tests`, `OK`.
- `python -m black tools/skeleton_autofill.py tools/tests/test_skeleton_autofill.py`: both files reformatted; follow-up `python -m black --check` reported `2 files would be left unchanged`.
- `python -m compileall -q tools/skeleton_autofill.py tools/tests/test_skeleton_autofill.py`: exit code 0.
- First test run failed on a missing test import and a deck-sequence boundary case; both were corrected before the passing run above. No production file was changed as part of that correction.

## Known limits

The trace schema is an offline convention (`schemaVersion: 1`), not yet proven identical to a saved `MaelstromSessionRecorder` JSONL file or a Rust `GenericDemonstrationTrace`. A converter/parity fixture is needed before this tool can consume real recorded sessions unchanged. Knowledge binding reads a compiled snapshot object; it does not open SQLite or write indexes.

## Deliverable

- `tools/skeleton_autofill.py` — stdlib CLI and library for offline Candidate patch generation.
- `tools/tests/test_skeleton_autofill.py` — offline tests covering discovery, validation, knowledge binding, determinism and CLI failure modes.

## Evidence limits

No manifest or calibration file was modified. No C#/Rust build, full test suite, dependency installation, capture, audio, input dispatch, model inference or live qualification was performed. The generated patch is advisory: it does not promote bindings to `Verified` and does not prove gameplay. Runtime consumption and replay-based verification remain separate integration work under `PROP-KNOWLEDGE-BIND-01` and `PROP-AUTOFILL-01`.
