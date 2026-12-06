# Live Arachna Gladiator approach

The historical approach trial bound one Wizard101 process and one active
objective. It shows the normal countdown and uses the shared input
owner. It reads combat and UI state through one scoped observer and
allows up to twelve 300 ms forward pulses. Each pulse requires a newer
overworld reading. A combat cue, loading, stale evidence, or loss of
ownership releases movement. A matching planning round is reported
only after the movement receipt confirms release.

The `--w101-combat-entry` command now exits before opening the game.
The approach remains available as an owned stage for an integrated
Battle runner that can manage turns, verify the terminal outcome, and
carry out the appropriate recovery.

The first attempt used the separate Idle wake action. The backend
reported a menu, while the captured pixels continued to show Idle.
There was no forward input. A direct addressed W then released cleanly
without a verified encounter. The guarded foreground W did move the
wizard. The visible quest distance changed from 30 to 20, and the
Graphics menu became visible. The trace still had no planning hand.

Recovery from that state checks the backend menu flag and independently
recognizes the Graphics panel. The optional same-size reference uses
three reviewed label patches. The samples are confined to the panel and
permit a small difference along the edge of the heading where effects
overlap. No positions are used to click the panel. An Escape is followed
by a new read before movement can resume.

The reviewed Options reference matched a second saved Graphics frame
and withheld the reaction for the saved Idle frame. The subsequent live
run closed the menu and released all twelve forward pulses. Its watcher
ended without a planning sample. The immediate post-run frame showed
Luke in a duel with both Gladiators. The separate 70-second paired
recording confirmed 49 planning samples in rounds 2 and 3, three unique
owners, 3,879 verified video frames, and clean observer restoration.

The first single-cast pilot sent no clicks. Arachna replay showed seven
visible slots, including two that the backend recognized structurally
but rejected while reading spell details. The revised join preserves
their slots without generating spell identities. It bound both verified
Fire Dragon copies in slots two and five in five of eight reviewed
frames. The remaining frames lacked full visual geometry.

```text
Maelstrom.exe --w101-solo-cast-pilot <workspace> <hwnd> <pid> <startTicks> <wizard owner> <live duel ID> <new evidence folder>
```

This pilot admits one known area card in the exact solo duel. It waits
for current center-of-card geometry, sends a single addressed click,
verifies release, and records the next round when available. The click
receipt and a later round alone do not qualify a successful cast.

The window capture delivered eight late or stale frames without
planning cues in one pilot. A foreground-only check removed that clock
skew, but all 30 sampled planning observations still lacked a visible
hand in the matching images. The immediately subsequent foreground
frame showed the duel arena with no actionable hand. The pilot withheld
the click in every attempt, and each reader restored its hook. The
active duel remained under the player's control. The outcome still
needs a live card-position match and an attributable cast.

All 115 focused entry, UI observer, hand binding, and combat input tests
passed on the final build. Whitespace and analyzer checks passed. Local
receipts are under `.local/w101-live-combat-entry-01`, notably
`close-retry/entry-receipt.json`, `entered-battle/encounter.json`,
`solo-cast-foreground/entry-receipt.json`, and
`solo-cast-foreground.trx`.

## Incomplete handoff

The approach and short observation windows did not retain responsibility
for the encounter through its end. All cast attempts withheld input.
The later outcome check found Luke in the Bastion at full health with
the objective advanced to “Accompany Old Cob in The Hive.” The recorded
intervals do not establish a final blow, a defeat, another player's
participation, or a recovery action by Maelstrom. The outcome check
receipt is `.local/w101-live-combat-entry-01/outcome-check/encounter.json`.

Deliberate combat entry belongs to the same live runner that manages the
battle until a verified terminal outcome or explicit player takeover.
During observation gaps it retains the encounter and refreshes evidence.
After the outcome it verifies the exit and completes the configured
recovery. A timed observation or an already-active one-cast pilot is
insufficient to admit entry.

The blocking regression passed. The rebuilt CLI returned exit code 2
with an inert window ID and did not create the requested evidence
directory. All 142 focused tests passed, along with whitespace and
analyzer checks. See `.local/w101-combat-entry-ownership-01/blocked-cli.json`
and `focused.trx` in the same directory.
