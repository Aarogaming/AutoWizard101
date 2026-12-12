# Wizard101 feed capture baseline

On November 23, the interactive Windows session confirmed Npcap running and
one established connection owned by the selected Wizard101 process. The game
image SHA-256 begins `818dbe66`. The read-only game-window capture from the
current tested build showed native Idle at the Bastion Mini Game Sigil with
two of four potion bottles usable. The installed and older source executables
both rejected the changed UI helper before completing their own frame capture.

## Message definitions from the current installation

The installed `Data/GameData/Root.wad` directory contains 29 members matching
the message-definition filename pattern. The existing archive reader extracted
these two members without modifying the installation. Moonlight loaded the
unmodified XML and assigned message IDs using its name-order rule because the
records have no explicit order. These are archive-derived IDs pending
confirmation from live wire evidence.

| Archive member | Service | Relevant message IDs |
| --- | ---: | --- |
| `Messages/WizCombatMessages.xml` | 51 | Hand 8, Health 9, Loaded 10, MoveSelection 13, Stats 20, UpFirst 21 |
| `Messages/Dueling_DiegoMessages.xml` | 47 | Rewards 3, with score and game name |

The combat file has 36 records and the Diego file has three. Exact XML hashes
are in `.local/w101-feed-owner-check-20261123/definition-sources.json`.
The authentic archive schemas supersede the generated ServiceID 1 placeholder
for replay of these two services. The Diego declaration alone establishes
neither traffic direction nor a usable live result source.
Two synthetic messages decoded the expected Diego score/name and Combat Hand
participant/deck fields using the original schemas. The combat identifiers
are `GID` fields. The outer schemas declare `HandData`, `HealthData`,
`PipData`, `ParticipantList` and `StatsData` as strings. The contents of
those strings still need corroboration from an actual encounter.

## Bounded live baseline

From the repository root, the capture command was:

```powershell
$root = '.local/w101-feed-owner-check-20261123'
& '.local/envs/moonlight/Scripts/python.exe' -B "$root/capture_inbound.py" "$root/scope-idle.json" "$root/idle-capture" 14
& '.local/envs/moonlight/Scripts/python.exe' -B tools/moonlight_adapter.py decode pcap "$root/installed-defs" "$root/idle-capture/inbound.pcap" "$root/idle-decoded.json"
```

The first command captured only server-to-client payload packets matching
the addresses and ports of that exact process-owned connection. Both commands
exited 0. The 14-second sample held 100 payload packets. Its SHA-256 was
`fdc253ed70baf8fd5e6bbe2d5ad5c8386d38150c6215a5a56c497527bcc6219a`.
The sample did not contain the Moonlight KI frame marker in any individual
payload or across 30,159 contiguous bytes after TCP reassembly. The
decoder returned an empty list. The Idle capture does not
establish transport encryption, show that combat uses the same connection,
confirm wire message IDs, or establish a live combat reader.

Neither operation sent input, changed focus, transmitted traffic, or altered
the running client. The capture and extracted definitions stay in the local
evidence folder. The next feed check needs an active, user-driven encounter
and an independent hand or health observation from that same encounter.

## November 23 active-encounter preparation

The 2:37 p.m. Eastern window frame again showed the wizard in native Idle
at the Bastion Mini Game Sigil. The baseline's original 100-packet count
included three ACK-only packets whose Ethernet padding Scapy presented as
payload. The corrected review bounds the payload by the IPv4 and TCP header
lengths. It confirmed 97 TCP data packets and the same 30,159 contiguous
bytes with no KI frame marker.

The local runner in `.local/w101-feed-combat-20261123-143703/` rechecks the
game identity and terminates recording when the selected connection changes.
The offline decoder recovered one synthetic registered combat health
message split across two reordered segments with a duplicate. It also
withheld conflicting bytes and left the saved Idle capture undecoded.
These checks prepare the active-encounter capture. They provide no live
combat fields, and no action was dispatched.

The owner then directed the approach to the adjacent Bastion battle sigil.
After the open minigame selector was closed, Maelstrom completed two right
turns and three forward pulses, each with a completed input release and
native Idle check. The last game image showed the blue sigil with separate
Enter and Team Up controls. The saved read-only UI tree independently
identified `Twoface's Lair`, with loading, menu and dialogue clear. The
observer restored its hook. See `twofaces-lair-observation.json` and the
movement receipts in the same local folder. The approach is complete.
For the live feed recording, solo entry awaits explicitly arranged human
control for the battle itself.

## Diego replay

The already built native test assembly passed 142 focused Diego, result-reader
and Fairgrounds visit tests, with the retained guided result and reduced
playfield fixtures enabled. See
`.local/w101-feed-owner-check-20261123/diego-board-and-result-replay-verified.trx`.
The initial run timed out connecting to its test host and executed no tests.
This is saved gameplay evidence. Automatic guided closure and an owned
jump followed by verified landing still need live evidence.

## Combat replay checks

The existing combat seat, turn, battle, card and Safe Harbor finalizer
tests passed 146 offline cases. The retained Albino Lasher and Interrogator
Rentenius encounters were enabled for the seat-binding cases. See
`.local/w101-feed-owner-check-20261123/combat-round-and-scheduler-replay.trx`.
The native host still lacks a qualified live Battle adapter. The replay
result does not admit a live cast or standalone entry.
