# W101-LIVE-BACKEND-READ-01 — live backend read from the running W101 client (R0)

2026-11-23. Owner-authorized: "use maelstrom to get back end data from the running w101 client,
pull focus if you have to." **Read-only, passive, bounded.** No input dispatched, no focus pull
needed (client already foreground), no traffic touched.

**What this does not prove:** one bounded 2-cycle observation; candidate facts only, not action
authority; richer state (health/mana/energy/quest/inventory/zone) was unavailable because those
producers were not enabled in this invocation. Not a qualification of any decoder.

## 1. Target identity (verified)
- `WizardGraphicalClient.exe` PID **15752**, window handle **1911949122**,
  startedUtcTicks **639310499980145056**, title "Wizard101", foreground=true.
- Installed image SHA-256 = **`818dbe66…d1114`** (recomputed via certutil; matches registered build).

## 2. Command + result (evidence)
```
ProjectMaelstrom.exe --cli facts-watch --workspace F:/Modlists/AutoWizard101 \
  --window 1911949122 --process-id 15752 --started-utc-ticks 639310499980145056 \
  --enable-client-observation --enable-ui-tree --duration-seconds 10 \
  --output .local/facts-watch-live.json
```
Exit **0**. Output `.local/facts-watch-live.json`: `cycles=2`, `reason=cycle-budget:8`,
note "Read-only facts from the pinned observer under the shared owner. Candidate values are not
action authority."

**Facts read (producer `w101.ui-tree`, qualification 0 = candidate):**
| id | value |
| --- | --- |
| `nativeIdle` | **true** (wizard is idle) |
| `interactionPrompt` | true |
| `dialogue` | false |
| `menu` | false |

**Unavailable (producer `unavailable`, reason `no-current-observation`):** quest.objective/action/
area/target/type/id, health/mana/energy/potions (+ .max/.percent), gold.current, wizard.level,
inventory (+capacity/full), area, navigation.arrived, zone.candidate. These need their own producers
(combat/pose/quest/inventory readers) enabled — not part of this ui-tree-only invocation.

## 3. Discrepancy found (blocks current-build combat binding)
The read returned **`layoutId: r15-archived`**, but `tools/w101_ui_tree.py:117–121` maps
`818dbe66` (`REVIEWED_BUILD_20261118_SHA256`) → **`r13-current`**. Verified: the **running**
process image (PID 15752, `MainModule.FileName`) hashes to **`818dbe66`** (PowerShell Get-FileHash),
and `WizwalkerTarget.FromWindow` computes `GameExperiments.Digest(process.MainModule.FileName)` —
so the C# *should* pass `818dbe66`. The Release exe was built **2026-11-23 12:29** (fresh, not stale).
**Root cause unresolved:** despite a fresh exe and a confirmed `818dbe66` running image, the worker
selected `r15-archived` (which `profile_for` only returns for `d410a246`). So either the hash passed
to the worker differs from the computed digest, or a pinned-module/path mismatch. Needs a deeper
trace of the C#→worker `imageSha256` hand-off. **Consequence:** the combat reader binds only for
`r13-current`, so this is consistent with current-build combat field reading being locked — a concrete
lead for `W101-COMBAT-LAYOUT-GATE1-818DBE66-01`.

## 4. What this establishes
- Maelstrom's read-only backend path **works live** against the running client under the shared
  owner, with exact identity pinning and bounded cycles. `nativeIdle`/`interactionPrompt` are real
  backend observations, not screen guesses.
- The feed/memory read surface is reachable; richer state requires enabling the respective producers
  and resolving the `r15-archived` vs `r13-current` profile selection.

## 5. Next
1. Investigate the profile-selection discrepancy (why `r15-archived` for an `818dbe66` image).
2. Enable combat/pose/quest producers (bounded, read-only) to pull health/mana/zone/quest state.
3. Feed decoded values into the feed-decode path (`W101-FEED-CAPTURE-01`, Codex) for cross-check.

## Evidence
`.local/windows-report.json` (identity), `.local/facts-watch-live.json` (2-cycle read),
certutil SHA-256 `818dbe66…`, `tools/w101_ui_tree.py:108–121` (profile_for).
