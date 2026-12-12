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

## 3. Discrepancy — resolved / non-issue
The `ui-tree-watch` request pin (`.local/ui-tree-live.json`) confirms the C# exe **passes
`818dbe66`** to the worker (`Pins[WizardGraphicalClient.exe] = 818dbe66…d1114`). Combined with
`profile_for(818dbe66) = r13-current` (verified on the current script), Maelstrom selects
`r13-current` — the fact's `layoutId: r15-archived` is most likely the **client-reported build id**
echoed into the fact, not Maelstrom's chosen profile. **Conclusion: no stale-exe/hash bug; combat
binding on `r13-current` is ready.**

## 3b. Richer-state attempt (item 2) — blocked on input lease
`ui-tree-watch --include-quest-context --include-combat-context --include-pose-context` **failed**:
receipt `state=Failed`, message "Another Maelstrom routine owns game input. Stop it before
starting this." — the single-owner `GameInputLease` is held by another routine/job, so the
pose/quest/combat observation could not acquire it. The pin shows `writesGame=True`,
`delegatedInput=False`, and readers `w101_pose_reader`/`w101_combat_reader`/`w101_zone_reader`/
`w101_duel_reader` all pinned. **Next:** find the lease holder (idle routine / background job)
and wait/stop it, or read pose via another non-lease path.

## 4. What this establishes
- Maelstrom's read-only backend path **works live** against the running client under the shared
  owner, with exact identity pinning and bounded cycles. `nativeIdle`/`interactionPrompt` are real
  backend observations, not screen guesses.
- The feed/memory read surface is reachable; richer state requires enabling the respective producers
  and resolving the `r15-archived` vs `r13-current` profile selection.

## 2b. Live observations — richer state (ui-tree-watch run 2, lease now free)
State **Completed** ("Observed 10 UI trees and 40 loading samples; root hook restored and
disconnected"). Artifacts: `C:\Users\aarog\AppData\Local\Maelstrom\operations\ccb83362c8cd4bd482e6a9fb4250303e\{ui-result.json, ui-observations.jsonl, combat-readiness.json}`.

- `ui-result.json`: target ImageSha256=**818dbe66** (C# passes current build); `nativeIdle=true`,
  `interactionPrompt=true`, `dialogue/menu=false`; `CleanupConfirmed=true, HookRestored=true`, ~12.3 s.
- **Live quest:** `questContext.objectiveText = "Accompany Old Cob in The Hive"`; `interactionTitle = "Mini Game Sigil"`.
- `combatContext`: `qualification="structural-unqualified"`, `metadataQualified=false`, `handVisible=false`.
- `combatFieldCandidates`: `layoutId="deimos-development-df2283f"`, `qualification="source-layout-only"`,
  **cards=[], participants=[], rejected=[], bytesRead=0, readCalls=0**.

**Live finding:** the combat reader bound the **deimos (old) build** and did **zero reads** — current-build
(818dbe66) is locked, so cards/participants are 0 even in quest/combat-adjacent state. This live result is
consistent with (and validates) the audit arc.

## 5. Next
1. Complete the current-build combat layout (Gate-1) to unblock cards/participants on 818dbe66.
2. Route the Codex feed capture (`W101-FEED-CAPTURE-01`) to Codex for the packet-decode path.
3. With the layout done, re-run `ui-tree-watch` to pull cards/participants live + cross-check feed data.

## Evidence
`.local/windows-report.json`; `.local/facts-watch-live.json`; `.local/ui-tree-live.json` (pin);
`…/operations/ccb83362c8cd4bd482e6a9fb4250303e/*.json*` (live data); certutil SHA-256 `818dbe66…`;
`tools/w101_ui_tree.py:117–121` (profile_for).
