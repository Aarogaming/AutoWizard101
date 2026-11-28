# Replaying the planning panel and hand through teaching import

The teaching importer now carries two recorded UI facts into the shared timeline, `combat.planning_visible` and `combat.hand_visible`. Both use the original tree acquisition time. The W101 adapter validates container counts, flags, structure and the age at emission with the same rules used by the live observation reader. Raw samples require a complete tree with combat observation enabled. Saved module results require a successful, non-loading observation with confirmed cleanup. Unavailable or contradictory panels yield no panel facts. Candidate spell and duel data remain separate.

For a continuous W101 target, visible panels establish combat in the data hub. Hidden panels leave the last combat state in place across animations. Independent combat-state or grounding observations can clear it. Switching to a different target or a newly identified wizard discards the previous target's combat state. Other game packs retain their existing panel behavior.

## Twoface rehearsal

The comparison imported all eleven archived observation files from the Twoface mentor run through `W101TeachingStateImport.Import`, before and after the repair. The replay used the original encounter start and target binding. It compared each new teaching sample to its predecessor and each panel pair against its source line at the original acquisition time. All 623 pairs matched. All other fields and timestamps were identical.

| Observed panel state | Samples | Quest evaluation |
| --- | ---: | --- |
| Neither visible before the first planning panel | 39 | The panels supplied no evidence of an active duel. |
| Planning panel and hand visible | 177 | The current planning evidence admitted Battle for observation. |
| Planning panel visible, hand hidden | 2 | Battle could observe the opening. The panel by itself supplied no card identity. |
| Neither visible after planning was observed | 405 | The Rust progression evaluator retained combat. The quest conductor waited for fresh planning or journal evidence. |

The progression rehearsal used the imported facts and the existing data hub and Rust evaluator. It exercised the conductor's subsequent-encounter gate by supplying a preceding completion timestamp. The source yielded no independent duel exit. The native tests supplied a separate exit to check that combat cleared, alongside cases for loading, malformed panels, character and window changes. The video recorder reported a frame-count mismatch. This check establishes observer-track timing only.

## Party holdouts and reproduction

The Combat Review card replayed Night Orb and the raid through its ordinary offline scheduler and Rust coach. Both reports matched the previous versions byte for byte. Night Orb kept Wild Blade on Luke. The raid kept Satyr on the same teammate. No game client, desktop capture or live cast was involved.

- Portable regression cases run with `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101RecordedCombatPanelTests`.
- The original observation logs are in `F:/Modlists/AutoWizard101/.local/twoface-mentor-20261126-210633/session/backend/operations`. Local comparison scripts, content-addressed tracks, timestamped decisions and scheduled reviews are under `.local/recorded-panels-20261128/`.
- To reproduce the current side of the comparison after building Release, run `pwsh -NoProfile -File .local/recorded-panels-20261128/import.ps1 -Stage after`, `python .local/recorded-panels-20261128/verify.py`, then `pwsh -NoProfile -File .local/recorded-panels-20261128/progression.ps1`. The archived baseline came from commit `436026aa`.
