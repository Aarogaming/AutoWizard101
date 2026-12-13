# W101-LIVE-TRAFFIC-CAPTURE-SCOPE-01 — scope for a live, passive traffic-decode diagnostic

2026-11-23. This is a scope proposal, not an implementation. No capture has run. No capture
driver has been installed. This exists to get an explicit go/no-go from the owner on a
specific, bounded plan before any capture or decode code is written, per the owner's
"scope it first" decision this session.

## Why this is being scoped separately from the capture itself

Capturing live Wizard101 network traffic on Windows needs a kernel packet-capture driver
(Npcap or WinPcap) installed system-wide — Scapy's `PcapReader`, already wired into
`tools/moonlight_adapter.py`, only replays an existing `.pcap` file; it cannot sniff a live
interface without one. Installing a system driver is a materially different decision than
writing Python against an already-saved capture, and AGENTS.md requires explicit approval
before any install and before any new production dependency. That approval is the first
thing this doc asks for — everything else below is moot without it.

## What this would and would not do

**Permitted basis:** `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md` line 21, owner-approved
2026-11-17 — "passive, read-only decoding of live client traffic through a reviewed,
owner-scoped client-side adapter is permitted as diagnostics when it injects nothing,
modifies no traffic and sends no data to any server."

**In scope:**
- Capture only traffic on the local machine to/from the Wizard101 client's own process/port,
  for one bounded window (e.g., one duel, a few minutes), started and stopped explicitly.
- Decode offline afterward with the existing `moonlight_adapter.py` → Moonlight/Scapy path.
- Use the decoded fields only to cross-check/qualify the memory-offset readers (combat
  participant, hand, pips) against a second, build-stable source — diagnostics, not a new
  live-input path.

**Out of scope, explicitly:**
- No packet injection, replay, or rewriting; no auth/session manipulation; no write to the
  server. (Already excluded project-wide, restated here because it's the thing a packet
  tool makes easy to drift into.)
- No open-ended or background capture — a fixed window, stopped by the same countdown/
  cancellation discipline used for every other live task in this project.
- No automation built on the decoded feed until it is separately qualified; this is a
  read-only cross-check, not a new input source for the scheduler.
- No attempt to defeat or bypass the game's traffic encryption as its own goal. Per
  `docs/WIZARD101_INTEGRATION_GUIDE.md:51`, Moonlight has only ever decoded synthetic,
  unencrypted test data — "current game traffic decryption is outside the tool's
  capabilities." If the real capture turns out to be encrypted (likely), decoding stops
  there; this scope does not extend to building a decryptor.

## What a capture actually contains, and the privacy handling that implies

A real PCAP of live gameplay traffic is not limited to the combat fields we want — it can
carry session/account-adjacent metadata (connection IPs, session tokens, timing) even if we
never read those fields. Handling:
- Saved locally only, under `.local/`, never transmitted anywhere (consistent with the
  exception's own "sends no data to any server").
- Decode only the DML fields already named in `W101-PACKET-MAP-01.md` (health/pips/hand/
  spell/phase/round); do not parse or log authentication, session, or account fields even
  if present in the same stream.
- Short retention — delete the raw capture once the decode cross-check is recorded; keep
  the decoded field values (which are game state, not credentials), not the packets.

## Sequencing if approved

1. Owner approves installing a capture driver (Npcap, user-mode, no elevation beyond what
   its own installer requires) — a one-time, explicit step, separate from this project's
   code.
2. One bounded capture: a single duel, stopped by timer or explicit stop, exactly as scoped
   above.
3. Offline decode with the existing `moonlight_adapter.py`/Moonlight path — no new decode
   code needed for the already-named fields; new code only if the real traffic turns out to
   need something Moonlight doesn't already handle (e.g., it stays fully encrypted, in which
   case this stops here and gets reported, not worked around).
4. Compare decoded values against the same moment's memory-offset read (where qualified) or
   against known HUD values; record agreement/disagreement as a receipt, the same evidentiary
   bar used everywhere else in this project.
5. Report back before doing anything with the result beyond that cross-check.

## Relationship to parallel work

`W101-PACKET-MAP-01.md` (static decompile only, no capture) and
`W101-COMBAT-LAYOUT-GATE1-818DBE66-01.md` §4d (memory-offset path, confirmed blocked for the
spell-side fields pending a deeper xref trace) are both still valid and unaffected by this
proposal. If approved, the traffic-decode path and the memory-offset path proceed in
parallel, exactly as `W101-PACKET-MAP-01.md`'s own "next" list already proposes.
