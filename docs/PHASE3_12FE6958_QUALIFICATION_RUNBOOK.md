# Phase 3 — offline qualification prep for build 12fe6958 (2026-11-25)

Owner/scope: **deliverable only**. Root does not run live, use the build slot, or touch installed
game files. Coordinator owns the build slot; Claude owns the live session. Backend reference:
`tools/backend_brief.py` on `.local/live/backend-registry-from-claude.json` → build
`12fe6958…`, `inputCount=0`, `liveQualified=false`, `cleanupConfirmed=true`.

## Verified offline state (commands + results, root)

| Check | Command | Result |
| --- | --- | --- |
| Draft layout tests | `python docs/coordination/drafts/combat-layout-12fe6958/test_combat_layout_draft.py` | **30/30 OK** |
| Hook pre-screen (file) | `python tools/w101_hook_signature_scan.py <installed exe>` | `ok=true`, `signatures-match`, root=1, scratch=1 |
| Rust preflight parity | `maelstrom-runner --preflight <exe> --expect-hash 12fe6958…` | exit 0, `hash_ok=true` |
| Hypothesis ledger | `.local/hypothesis-ledger-12fe6958.json` | 472 total: 458 `holds`, 10 `broken`, 4 `investigating` |
| Current pin | `W101CombatRuntime.FieldReaderSha256` = `2c4047bc…` | matches on-disk `tools/w101_combat_reader.py` |

## Draft facts (do not treat as applied)

- Draft: `docs/coordination/drafts/combat-layout-12fe6958/` — `w101_combat_reader.py` +
  `w101_combat_reader.patch` (50 lines) + tests. Participant pointer `0x760 → 0x768`; spell
  pointer `0x458`, grayed `0x4C0`; `checked` not read; build gate added; 818dbe66 variants
  deliberately not carried over.
- `tools/w101_combat_reader.py` is **unchanged** and still matches its native pin.
- `tools/w101_ui_tree.py` still hard-codes `layout_id="deimos-development-df2283f"` at lines
  617 and 1584; the gate alone makes combat context on 12fe6958 fail closed (intended).

## Coordinator build-slot steps (owner approval required at each step)

1. **Apply the draft** — `git apply docs/coordination/drafts/combat-layout-12fe6958/w101_combat_reader.patch`
   to `tools/w101_combat_reader.py`. Review the 50-line diff; do not hand-edit the file.
2. **Update the native pin** — recompute SHA-256 of the patched reader and replace
   `W101CombatRuntime.FieldReaderSha256` in `ProjectMaelstrom/Utilities/W101CombatRuntime.cs:34`
   (current `2c4047bc…`). The same constant is checked in `W101UiTreeOperation.cs` (lines ~123 and
   ~136: every `ui-tree-watch` with pose or combat context), `W101CombatEntry.cs`, `W101LiveBattleVisit.cs`
   and `W101NavigationVisit.cs` — a partial update breaks those. (Pass 174: `W101UiTreeOperation.cs` was
   missing from this list.)
3. **Reviewed UI-tree layout selection** — change `tools/w101_ui_tree.py:617,1584` so the
   `deimos-12fe6958-draft` layout is selected only on build `12fe6958…`, with the other builds
   unchanged. This is a separate reviewed change, not part of the reader patch.
4. **Rebuild in the coordinator slot** — `DOTNET_PROCESSOR_COUNT=2 dotnet build
   ProjectMaelstrom/ProjectMaelstrom/ProjectMaelstrom.csproj -c Release --no-restore -m:1
   -p:UseSharedCompilation=false -warnaserror`. Then rerun: draft tests 30/30, reader suite,
   black check, `w101_hook_signature_scan.py`, and `maelstrom-runner --preflight`.
5. **Paired live observation (Claude, owner go, no input)** — one bounded session on
   `12fe6958…`: UI tree + frame capture + **visible HUD health** from the same duel, under one
   input owner. Pre-flight per handling guide §4.3; verify PID/start ticks/hash/pins, guard `0`,
   no second controller, cleanup with `HookRestored: true`.
6. **Resolve then decide** — record disagreements as hypotheses in
   `tools/w101_hypothesis_ledger.py`; only after the paired observation and the remaining
   `investigating`/`broken` entries are resolved can the owner/coordinator decide promotion.
   Qualification is a decision, not a side effect of these steps.

## Stop conditions (unchanged, handling guide §6)
More than one candidate window, PID/start-tick change, pin/hash mismatch, recovery warning or
non-zero input guard, loading/disconnect, unexpected foreground change, refused frame, unverified
cleanup, any coordinate/speed/movement-state mutation, any server-bound data. No snacks, restart,
volume, Crown Shop or unattended jobs.

## Evidence template (one JSON per paired run)
```
{ buildSha256, pid, startedUtcTicks, handle, pinDigests, inputCount: 0,
  treeObservation, frameCapture, hudHealthVisible, pairedAtUtc,
  liveQualified: false, cleanupConfirmed, hookRestored, hypothesesOpen }
```

## Explicitly not done by root
No live run, no build-slot invocation, no patch applied, no installed-file write, no pin change,
no allowlist/promotion decision. All five offline checks above are the prepared evidence.

Claims: `RUST-INTEGRATION-PLAN-01` (plan) / `RUST-PHASE3-PREP-01` (this runbook).

## One-command evidence gate (2026-11-25)

`python tools/post_patch_gate.py --exe <client.exe> --build <sha256> --ledger
.local/hypothesis-ledger-12fe6958.json --environment-snapshot
.local/artifacts/environment-snapshot.json --registry <registry> --output <report>`
composes: image hash, `w101_hook_signature_scan.py`, the prebuilt Rust `--preflight`,
hypothesis-ledger blockers, optional `wizdiff` patch-XML diff, optional update-hash report,
and backend-registry ingest. Never runs live, installs a hook, triggers a build or changes a
pin/allowlist; absent inputs are `skip`, not `fail`.

Verified on the installed client: image/pre-screen/Rust preflight `ok`, ledger `fail`
(458 holds, 10 broken, 4 investigating), overall `ok: false` — correctly not promotable.
`tools/tests/test_post_patch_gate.py`: 6/6. An isolated-env pass with
`--smoke-tools deimos legacy dance moonlight` returned all `ok` (legacy honestly reports its
`move_lock`/`set_yaw` API gaps; no client attached, no input sent).

Read-only ledger queries: `python tools/hypothesis_ledger_cli.py status <ledger> --build <sha>`
(total/status counts/promotion blockers) and `... investigations <ledger> --build <sha>
[--permitted]` (open candidates only when the caller explicitly asserts permission; the
ledger never promotes or authorises anything). 3/3 CLI tests.
