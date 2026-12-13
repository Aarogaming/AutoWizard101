# CORE-RUST-FIRST-DOCS-01 — result

Documentation-only claim after three read-only audits. Snapshots: audited HEAD `18a9dd80`, current HEAD `f553fb94`. No builds, code changes, dependency changes, capture, input or live actions.

## Audit summary

- Rust-native runtime is extensive: WGC capture, WASAPI loopback/Goertzel, WinRT OCR, byte-0 OS lease, scan-code and relative-mouse input, LL hooks, durable scheduler, `RustJobDeckHost` named pipe, Studio shell, tray, per-user installer, adapter manifest/sensors/keymap/skill and fact resolvers, knowledge index/db, decision records and mimicry.
- The cutover is **not complete**: the shipped interactive host is still C# WinForms, the C# `JobDeckHost` remains the 50-command pipe owner, `MaelstromSetup.exe` still ships, and C#/Python wrappers and workers remain required. Rust is therefore described as **canonical/target** rather than already exclusively deployed.
- Governance: board, claim evidence, response format and encoding pass; `local_gate.py --audit` still fails on four historical unstamped commits, and CI runs that audit with `continue-on-error: true`.
- Register drift: 28-command host claim is stale (61 at audited HEAD), several entries still say proposed/pending although Section A records them as built, and snapshots are several commits behind.

## Deliverable

- `docs/RUST_FIRST_AUTOFILL_DIRECTION.md` — Rust-canonical architecture statement and Rust-native autofill/knowledge-binding suggestions.
- Updates to `docs/coordination/PROPOSED_CHANGES.md` and `docs/coordination/results/CORE-AUTOFILL-01.md`.

## Evidence limits

Documentation only. No Rust module was added or tested. The proposed `skeleton_autofill` module and platform glue require a separate claim and the coordinator's build slot.
