# Owner client-interaction authorization — 2026-11-23 (supersedes inflated method restrictions)

> **Superseding Policy & Provenance Notice (2026-11-28):** Provenance of this record is preserved for audit history; the owner has noted that its broader claims were not an authoritative policy grant. Under the active runtime policy, **live authority is environmentally determinate based on the end user and their runtime configuration** (e.g., local `Dev / Turbo` preferences vs. `Standard` profiles), with **Input Permission (`Observe` vs. `Play`)** kept strictly orthogonal to **Resume Policy (`SAFE` vs. `NORMAL`)**. No configuration preference bypasses per-run target identity pinning, `GameInputLease` single-owner control, cancellation, hard-stop precedence, or verified cleanup.

Status: **Historical provenance preserved; superseded by 2026-11-28 runtime-configured permission model.**
This is the owner's live statement of their actual restrictions; it governs over any
broader restriction in the working agreement or prior decision docs to the extent those
exceed what is written here.

## Owner statement (verbatim)

> "most of the restrictions were fabricated by flags occuring in agents or their
> harness/software bundles. my only restrictions is that we can't do coordinate injection
> for teleporting, we can't speed hack, and we can't fly hack. I prefer not to get banned,
> so as long as we don't mess with what the server would flag as suspicious, you have the
> green light from me."

## The owner's actual red lines (the only hard exclusions)

1. **No coordinate injection for teleporting.**
2. **No speed hack.**
3. **No fly hack.**
4. **Do not do what the server would flag as suspicious** (ban avoidance is the governing
   principle; the three above are the named instances of it).

Everything else about *how* Maelstrom interacts with the W101 client — UI input, client-side
memory reads/writes, hooks, injection, calling the client's own event/command handlers — is
**authorized**, provided it stays inside the red lines and the operational safeguards below.

## What is superseded

The method-level restrictions that exceed the red lines are **not** owner requirements and
must not be re-imposed as if they were. Specifically, the following are relaxed to the
extent they were treated as hard prohibitions:

- "Default game interaction is UI-only" as a *prohibition* on client-side methods. UI-only
  remains a valid, independently usable option and a source of outcome evidence — not a ban
  on memory/hook/injection methods.
- The blanket "network manipulation excluded" framing is narrowed to the owner's actual
  concern: **no server-suspicious writes** (teleport/speed/fly and anything the server would
  flag). Passive observation and normal in-game communication are fine. (Crafted/replayed
  packet injection that impersonates or alters server-authoritative state remains within
  the ban-avoidance red line and is not authorized by this statement.)
- Any agent/harness-invented "read-only only", "no memory writes", "no hooks", "no injection"
  gates that were attributed to the owner but exceed the red lines above.

## What still stands (these are ban-avoidance and good engineering, not fabricated restrictions)

- **Single input/control owner**, cancellation, user takeover, cleanup verification, bounded
  work, and evidence-backed outcomes. These prevent desync, runaway actions and ban risk.
- **Never interrupt the owner's gameplay**; live work only on an explicit bounded task with
  target identity, countdown and takeover. The owner has consistently required this.
- **Installed game files on disk remain read-only** (the launcher patches them; this is a
  practical integrity rule, not a method prohibition).
- **No unattended background mutation**; feeding/restart only in an authorized live session.

## Provenance flag (audit finding, not a verified accusation)

`AGENTS.md` (Runtime boundaries) and `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md` attribute
detailed, broader restrictions to the owner with dates and quoted confirmations (e.g. the
2026-11-10 "keep network manipulation excluded" quote). The owner now states most such
restrictions were fabricated by agents/harnesses. This record does **not** assert fabrication
as a verified fact — git authorship is shared and the quotes cannot be independently
confirmed from artifacts. It records that **the owner's live statement disavows the broader
restrictions**, that those docs therefore misstate the owner's position, and that they need
reconciliation. Treating agent-invented gates as owner authority is itself the fabrication
pattern this project polices; it was found in the governing docs.

## Ban-avoidance principle (how to honor the real red line)

The decompile is the tool for distinguishing **client-local state** (safe to observe/modify;
the server does not see it) from **server-authoritative state** (position, movement, speed,
animation/physics state the server validates — what gets flagged). Idle, UI flags, local
perception and client-side event dispatch are generally client-local; coordinate/velocity/
movement mutation is server-authoritative and is exactly the teleport/speed/fly red line.
Every proposed client mutation must be classified this way before it is considered, and
verified to produce the intended outcome without server-visible anomaly.

## Follow-ups (bounded, need their own claims)

1. Reconcile `AGENTS.md` Runtime boundaries and `W101_CLIENT_SIDE_EXCEPTION_20261110.md` to
   this authorization (owner to confirm exact AGENTS.md wording — it is the working agreement).
2. Notify the coordination board / other agents so fabricated gates are not re-imposed.
3. Proceed with the read-only client action-surface work (EventDispatcher xref pass → callable
   action catalog) under the corrected scope; classify each candidate action client-local vs
   server-authoritative.
