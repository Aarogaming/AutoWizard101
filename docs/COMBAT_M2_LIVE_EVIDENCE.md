# M2 evidence — bounded read-only live rung (2026-11-25)

Owner authorized M2 ("proceed through M2, M3, M4"). This is the first rung of the bounded
C# path: attach → identity → capture → recognition → receipt. **Read-only: no input owner,
no dispatch.**

## Command (live, W101 client running)

```
ProjectMaelstrom.exe --test-w101-live-shimmer 2083523356 65248 639312185970514328 15 <new-dir>
```

- handle `2083523356`, PID `65248`, StartedUtcTicks `639312185970514328`
  (identity recomputed from `process.StartTime.ToUniversalTime().Ticks`, matches `GameWindows.Read`)
- exit code `0`; artifact `.local/live/m2-shimmer-20261125-142716/alignment.json`
  sha256 `fb68c7962cdb3be4a9af813bca764b04ee3a7d3728e6fff34f94880ef42d34bf`

## Result

```json
{ "mode": "visual-alignment", "inputSent": false, "requestedFocus": false,
  "ProcessId": 65248, "StartedUtcTicks": 639312185970514328,
  "observations": 30, "states": { "planning-cues-missing": 30 },
  "placements": 0, "shown": 0, "focusChanged": 0, "error": null }
```

- **Identity gate passed**: the trial bound to the live window and recorded its PID/ticks.
- **Read-only confirmed**: `inputSent=false`, `requestedFocus=false` (matches
  `W101CombatShimmerLive` doc: "never creates an input owner").
- **Capture+recognition ran**: 30 observations in 15 s (~2 fps), zero errors, zero focus changes.
- **Not in combat**: every observation returned `planning-cues-missing`, so no hand placement
  was found — the client is not in a duel's planning phase.

## What this proves / does not prove

Proves the bounded C# observe half works end-to-end against the live client under the
existing identity gate. Does **not** prove dispatch or outcome (the plan→dispatch→outcome
half) — that needs an actual duel.

## Next rung (owner decision required)

`--w101-twofaces-battle <workspace> <handle> <pid> <started> <wizardOwnerID> <new-out>`
is a supervised visit with a 1800 s budget that walks the character to Twoface's Lair, fights
and walks back. It needs (a) a reviewed wizard owner ID, (b) the character positioned to enter,
(c) an explicit go for a ~30 min autonomous input session. Not launched unilaterally.

Claim: `COMBAT-M2-OBSERVE-01`.
