# Maelstrom live qualification record

Updated 2026-12-02. Read each verdict against its stated success condition. PASS includes expected rejections. FAIL means the observed result missed the condition. BLOCKED means the environment prevented measurement. UNTESTED means no qualifying receipt is indexed here. Keep previous attempts when a retry succeeds.

## December 2 qualification

The Rust host ran on Windows against a disposable window. Godot 4.7.2 ran Dodge headlessly from a private project copy. Repository HEAD was f90aa7a3 during execution and 73ca8e07 after a documentation update. The existing binaries have recorded SHA-256 hashes; their build commits were not independently verified. The evidence directory is the quest-potion-integration worktree's `.local/qualify-f90aa7a3/`. Receipt names below are relative to it.

| ID | Target and test performed | Verdict | Expected and observed | Receipt |
|---|---|---|---|---|
| WIN-01 | One live Rust pipe host selected Dodge, Minecraft, then W101 against the same fixture | PASS | Each selection succeeded. Each matching process hash passed with one child control. | window-receipts.json, match rows by slug |
| WIN-02 | Supplied an incorrect executable hash for each adapter | PASS | All three preflights rejected the fixture. | window-receipts.json, mismatch rows |
| WIN-03 | Destroyed fixture window, then requested strict identity preflight | PASS | Host rejected the dead handle and found zero controls. | window-receipts.json, destroyed |
| WIN-04 | Repeated WIN-03 with a pinned manifest and omitted expected fingerprint | **FAIL** | Expected rejection. The host returned ok=true for the dead handle. No input was dispatched. Retest both paths after repair, including handle reuse. | window-receipts.json, destroyed-no-expected-hash |
| CAP-01 | Opened WGC on the isolated desktop | BLOCKED | Capture support was unavailable there. | QUALIFICATION.md, display capture |
| CAP-02 | Repeated capture on the interactive desktop against the disposable 320 × 180 window | PASS | Opened, obtained one 400 × 225 BGRA frame of 360,000 bytes, then closed. Pixel-level button identity was outside the assertion. | window-receipts.json, fixture-capture-open/frame/close |
| AUD-01 | Ran two tone generators and selected only the 697 Hz process with the C# diagnostic | PASS | 1,820 ms measured. Target amplitude 0.03048; unrelated 1,209 Hz amplitude 0.000000109, below the 0.001 threshold. | audio-receipt.json |
| DOD-01 | Asked the stock Dodge pack to simulate MoveLeft before pinning | PASS | The unpinned target was rejected. A private copy pinned to the Godot executable subsequently admitted MoveLeft. | leaf.txt, pinned-leaf.json |
| DOD-02 | Used four admitted bindings inside actual headless Godot gameplay | PASS | Right +60.0 px, left −66.7 px, down +66.7 px, up −66.7 px. All four releases measured zero drift. The harness supplied the actions. | project/audit-plan.json, project/audit.gd, game.log |
| DOD-03 | Continued the same round to natural collision | PASS | Score 1; collision hid the player and stopped the score timer. Engine emitted resource warnings at shutdown. | game.log, QUALIFICATION.md |

## WIN-04 repair and retest, December 2

The debug Rust host (SHA-256 `1f8a6d903a7a85fd1487c7b557621eba92a3d004e77142bfe60c20c678f17415`) served the normal named pipe. Two fixture processes created disposable windows. No game or input dispatch was involved. The original WIN-04 failure above is retained.

| ID | Check | Verdict | Observed result |
|---|---|---|---|
| WIN-04-R1 | Destroy the first fixture and repeat both preflight forms | PASS | Original window qualified. Both explicit-fingerprint and manifest-default requests then rejected the destroyed handle. |
| WIN-05 | Qualify the second process using the original PID, then explicitly disconnect and bind the replacement PID | PASS | Stale owner rejected, replacement accepted after rebinding. |
| WIN-06 | Present the same numeric HWND with a different sampled PID to the production owner check | PASS (deterministic Rust regression) | Rejected with and without the replacement PID supplied. Accepted after binding reset. Same-executable processes do not share a PID binding. |
| WIN-07 | Observe Windows reissue the exact original numeric HWND to the second disposable process | UNOBSERVED | The bounded allocation trial made 116,231 attempts. Windows supplied a different final handle. WIN-06 covers the forced identity transition. |

Fixture receipt: `preflight-retest.json` adjacent to the original local evidence. Regression names: `preflight_rejects_invalid_window_with_or_without_explicit_fingerprint` and `recycled_hwnd_requires_rebinding_even_for_identical_executables`. Readiness is a point-in-time observation. PID continuity alone does not distinguish successive windows within the same process.

## Supporting regression runs

These 89 passing cases used existing binaries. They count separately from Windows and game observations.

| Suite | Passed | Receipt |
|---|---:|---|
| Rust host, installer staging, portfolio and goal handling | 3 | pure_rust_host_e2e.txt |
| Rust cross-game mimicry and pixel matching | 1 | cross_game_emulator.txt |
| Rust negative contracts | 5 | negative_contract_invariants.txt |
| Rust Studio | 3 | phase4_ide.txt |
| Rust categorized data service | 3 | categorized_data_service_tests.txt |
| C# replay and OCR-related suites | 47 | native-replay.txt |
| C# process-audio suites | 27 | audio-tests.txt |

## Earlier live game evidence

| Date | Test and verdict | Observed result | Evidence |
|---|---|---|---|
| Nov 20 | Conjuration potion gain and return to sigil — PASS | Separate visits raised usable bottles 2→3 and 3→4 with Idle verified. Both predate Quick Refill. | [Conjuration receipts](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 20 | Conjuration long run — PASS for assisted play | 17 rounds, 660 action receipts; player assistance was reported. | [21:39 run](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 20 | Quick Refill with full belt — PASS | Four-full skip and native Idle verified. No empty-slot refill tested in that visit. | [22:17 run](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 22 | Potion Motion → Conjuration — PASS for handoff | Potion Motion reached natural Rewards and Idle. Conjuration admitted 4.08 s after completion. | [Gameplay chain](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 22 | Same Conjuration visit, natural completion and cleanup — FAIL | Nine boards cleared, 210 accepted and released flips. Natural result unverified; worker hash changed and cleanup failed. | [Gameplay chain](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 22 | Scheduled level-five visit — PASS for milestone; FAIL for verified Rewards | Four boards cleared. Visit exited 2 with rewards-unverified. Separate check confirmed Idle. | [Level-five holdout](results/W101-CONJURATION-LIVE-EVIDENCE-01.md) |
| Nov 25 | W101 identity and 15 s read-only observation — PASS; hand placement — BLOCKED | Thirty observations, zero errors, focus changes or inputs. No planning hand appeared, so no arrow placement was measured. | [M2 receipt and hash](../COMBAT_M2_LIVE_EVIDENCE.md) |

## Open qualification

| Target | UNTESTED acceptance condition in this record |
|---|---|
| Shared host | Switch between distinct processes, invalidate old facts and held controls, recover after replacement, and verify target identity throughout. |
| Vision | Locate the same named control after DPI or layout changes, verify pixel content, and track capture age under backpressure. |
| Audio | Rust-side process isolation, audiovisual synchronization, and game-specific cue latency. |
| Dodge | Observe threats from pixels, choose evasive actions, and verify repeated outcomes without fixture-supplied decisions. |
| Minecraft | Verify landmark arrival and sprint/sneak release in a world. |
| W101 | Qualify a current-build hand through terminal battle and journal advance; verify the outstanding pet, fishing, chest and multi-wizard gardening gates. |
| Desktop lifecycle | Installed tray startup, long-duration observation, disconnect and reattachment. |

## Adding a result

Append a dated row with a stable test ID, adapter and environment, build or binary hash, success condition, action performed, observed outcome, input ownership or assistance, verdict, and receipt. Link a retest to the earlier attempt. Split gameplay, cleanup and reward outcomes whenever they have different evidence. Preserve blocked attempts and identify the environment where a retry succeeded.

The [live playbook](LIVE_QUALIFICATION_PLAYBOOK.md) describes procedures. This record indexes the December 2 qualification batch and selected earlier receipts. Additional historical runs can be appended as their receipts are reconciled.

## WIN-SWITCH-01 - 2026-12-02 - Rust desktop target switching - PASS

Two simultaneous disposable Win32 windows each exposed a native Continue button. The fixture changed its logical width from 90 to 135 units (150%), height from 30 to 45 and location. On A -> B -> A, the normal Rust host connect and label inspection commands returned exactly the current child handle and its independently queried screen bounds. Switching cleared differential facts and flip attribution. Reconnecting to the same target preserved attribution. No clicks or game attachment. This covers native control discovery and application UI scaling. Pixel-only recognition and per-monitor DPI transitions remain open.

Reproduce with `cargo test -p maelstrom-platform --lib switch_disposable_windows`. One Windows test passed in 0.05 s against the working tree based on `0408bdf3`.

Suite receipt: 220 core, 95 platform and 59 reflex library tests passed with the offline locked build. The first broad run exposed lease loss on initial connect; the retest preserves lease acquisition before first attachment and clears the lease on replacement.

## WIN-PIXELS-01 - 2026-12-02 - Painted Continue across two windows - PASS

Two simultaneous borderless windows painted Continue and Back directly. One MaelstromVisionEngine received fresh PrintWindow client pixels in A / B / A order, with HWND zero at recognition time. Windows OCR found the label and the existing connected-region button-row finder recovered its enclosing rectangle using the fixture's white-interior appearance. Both label order and size changed. No native buttons, template, click or game input.

| Visit | OCR bounds (x, y, width, height) | Recovered button bounds | Exact match to painted rectangle |
|---|---|---|---|
| A | 44, 45, 79, 16 | 24, 32, 120, 40 | Yes |
| B | 316, 148, 119, 23 | 286, 128, 180, 60 | Yes |
| A again | 44, 45, 79, 16 | 24, 32, 120, 40 | Yes |

The per-monitor-aware fixture used two displays, both reporting 120 DPI. Unequal display DPI remains untested. This exercises the native C# vision path on fixture-selected HWND captures. The Rust host connection lifecycle has its own WIN-SWITCH-01 receipt.

Reproduce on Windows with `$env:MAELSTROM_PIXEL_WINDOW_TEST='1'` and `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests -c Release --filter FullyQualifiedName~PixelWindowSwitchTests --logger "console;verbosity=detailed"`. Working tree based on 60afc80d. Release warnings-as-errors run passed all three selected tests including two existing row-recognition cases. The opt-in window test took 638 ms.

### RUST-PENDING-CRASH-02 — PASS, repaired ordering after restart

Rust host SHA-256 DB8CCFDEFCB67AB87DBD2258C895E124CB80DDB3542E9B069C3B572112ED990A. Original reproducer receipt F:\Modlists\AutoWizard101\.local\rust-flow-20261202/repaired-crash-639318669850454306/run.json. Permanent all-Rust regressions: resident_watermark_restart, 2/2 passed, output .local/rust-flow-20261202/watermark-repair-test.txt. Order metadata committed atomically with recorder and observe-only completion. After 100 + restart, other HWND 110 left wait pending. Same-target 99 rejected with identical data-service readback, latest, history and card. Only 120 completed at sequence 3. Duplicate 120 before and after another restart left the recorder at three rows. Legacy recorder upgrade passed the same checks. No game attached.

### RUST-INSTALLED-WATERMARK-01 — PASS on the installed Release host

Integration 9390853b197f6ef4c8797c8857ce4a0d2cf00abb on maelstrom/rust-architecture-v1 contains bc2fc5ab. Built offline with cargo build --release --locked -p maelstrom-platform --bin maelstrom-runner. Installed via --install-user under %LOCALAPPDATA%/Programs/Maelstrom/Rust. The installed bin/maelstrom-runner.exe verified all four manifest entries; its SHA-256 matched the built executable (BDFA9EDA9AA29998D3F753C3930A3152C7B58467F833E6B8767F230D2DA24EC1).
Fresh fixture root, installed executable only: arm, accept 100, kill, restart. Other-window 110 left the wait pending; same-target 99 was rejected against the restored watermark 100. Only 120 completed at sequence 3. Recorder timestamps were exactly 100,110,120. After another hard restart, resubmitting the card returned sequence 3, duplicate 120 was rejected, and reading after sequence 3 returned no records. All fixture hosts exited; no game attached. Evidence under .local/rust-flow-20261202/installed-crash-639318682905135740/ is run.json, verified.json and second-restart.jsonl.
