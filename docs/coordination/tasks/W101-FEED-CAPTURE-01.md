# W101-FEED-CAPTURE-01 — Codex handoff: capture + decode the W101 server feed

Owner-directed 2026-11-23. Root built the feed-decode path offline; **Codex runs the live
capture session** and completes decoding. Read the packet-map first:
`docs/coordination/results/W101-PACKET-MAP-01.md`.

## Objective
Capture the W101 client's **inbound** network traffic passively and decode it to read
enemy/card/combat state (`MSG_CombatHealth/Stats/Pips/Hand/Add/Loaded/MoveSelection`),
proving the feed path end-to-end. This is the alternative to build-specific memory offsets.

## Hard boundaries (do not cross)
- **Passive, read-only only** (`W101_CLIENT_SIDE_EXCEPTION_20261110.md` §21): inject nothing,
  modify no traffic, send nothing to any server. No crafted/replayed packets, no traffic
  rewriting, no auth/session manipulation, no teleport/speed/fly. Capture + decode only.
- Live session safeguards: exact target identity (image SHA-256 `818dbe66…`, HWND/PID/start
  ticks), countdown, cancellation, user takeover, cleanup verification. Never interrupt the
  owner's gameplay; capture only on the owner's explicit go.
- Installed game files stay read-only. No new production dependencies (Moonlight/Scapy already
  in `.local/envs/moonlight`).

## What is ready (root's offline artifacts)
- **DML defs:** `.local/w101-dml-defs/W101Combat.xml` — 45 typed messages (one protocol,
  `_ProtocolInfo` + records). **ServiceID=1 is a PLACEHOLDER.**
- **Decoder:** `tools/moonlight_adapter.py` + `.local/envs/moonlight/Scripts/python.exe`.
  Validated: `decode pcap <defdir> <in.pcap> <out.json>` loads the defs and reads KI framing
  (`\x0D\xF0`). CLI also has `decode live`.
- **Schema + field types:** packet-map doc §3–4; generator `.local/gen_dml_defs.py`;
  converter→type map in doc §6.

## Codex tasks
1. **Register a claim** for the capture work (exact owned paths; this brief is root's).
2. **Resolve ServiceID + numeric msg_id** for the combat/duel service from the decompile
   (`w101-client.rep`) or a capture — names alone don't match packets. Update the DML defs.
3. **Capture a real PCAP** of inbound client traffic (passive; owner go + safeguards). Prefer
   an existing capture if one exists; else a bounded live capture.
4. **Decode** with `moonlight_adapter.py decode pcap` against the corrected defs; refine
   nested-record fields (HealthData/StatsData/PipData/DuelID defaulted to STR).
5. **Verify** decoded enemy/card values against an independent observation (UI/memory) —
   candidate facts only, not action authority.

## Acceptance / evidence (relay rule 7)
Return a result doc with: exact capture command + exit code, PCAP path + SHA-256, decode
command + exit code, decoded JSON path, the resolved ServiceID/msg_id with decompile citation,
and a sample decoded `MSG_CombatHealth`/`MSG_CombatHand` cross-checked against an independent
observation. State what the evidence does **not** prove. No "qualified" claim from one capture.

## Not authorized
Traffic injection/modification/sending, teleport/speed/fly, editing root's packet-map doc or
the owned combat readers (`W101-COMBAT-PARTICIPANT-DIAGNOSTICS-01`), unattended background
capture, new dependencies.
