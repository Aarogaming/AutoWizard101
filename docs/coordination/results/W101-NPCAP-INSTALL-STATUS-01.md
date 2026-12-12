# W101-NPCAP-INSTALL-STATUS-01 — capture-driver install status (for Codex)

2026-11-23. Companion note to `docs/coordination/tasks/W101-FEED-CAPTURE-01.md`, which does
not mention the capture driver. This doc only covers driver install status — read-only,
no capture, no decode.

## Why this matters for the handoff

`moonlight_adapter.py decode live` and any Scapy `sniff()`-based capture need a kernel
packet-capture driver on Windows. None was installed before this (confirmed: no `npcap`
service, no `C:\Program Files\Npcap`, no uninstall registry entry). Without it, a live
capture attempt fails at the driver layer before reaching any of the decode logic this
handoff is scoped around.

## What happened (owner-directed)

- Downloaded the official free-edition installer directly from `https://npcap.com/dist/npcap-1.90.exe`
  (the link the vendor's own download page serves, fetched live, not guessed).
  Saved locally; SHA-256 `682b57e1c05ef375931975c9d6ded40888f4bfdf9f4b11571e654f962f1199b6`,
  1,325,256 bytes.
- Npcap's free edition has **no silent/unattended installer** — that's an OEM-only paid
  feature (confirmed on the vendor's own page). The installer is GUI-only and needs an
  interactive UAC consent plus a click-through wizard; neither can be automated from this
  session (no desktop/GUI control tool available here).
- Launched the installer with elevation; a UAC prompt and the install wizard were handed to
  the owner to complete.

## Update: install confirmed complete

`Get-Service -Name npcap` now reports **Status: Running, StartType: System** (starts
automatically at boot). `C:\Program Files\Npcap` contains the full driver set
(`npcap.sys`, `npcap.inf`, `npcap.cat`, `NPFInstall.exe`, `Uninstall.exe`, etc.). The
one-line check below now passes -- the driver-layer blocker on live capture is cleared.

## What Codex should check before relying on live capture

The install is confirmed done (above), but re-verify before a capture rather than trusting
this note's timestamp — the driver could still be removed or disabled later:
```powershell
Get-Service -Name npcap -ErrorAction SilentlyContinue | Select-Object Name, Status
```
A `Running` status confirms it's ready. If the service doesn't exist or isn't running, don't
attempt a live capture — it will fail at the driver layer, not the decode layer, and that
failure should not be read as a problem with the DML defs or decoder.

## Not authorized by this note

This note does not itself authorize a capture — `W101-FEED-CAPTURE-01.md`'s own safeguards
(owner's explicit go, exact target identity, countdown, cancellation) still apply in full.
It only removes one blocker (or confirms it is not yet removed) ahead of that work.
