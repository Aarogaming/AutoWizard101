# Wizard101 native Idle after Alt-Tab

On November 22, 2026 at 11:30 p.m. Eastern, Maelstrom admitted one Idle-only operation through the native job-deck host. The host used an isolated test data directory and the normal per-user input owner. Wizard101 was the selected foreground game. The preliminary UI observer verified native Idle and confirmed hook restoration.

The user used the Windows switching chord during the countdown. A 50 ms foreground sampler recorded two away-and-back intervals, approximately 1.42 seconds and 0.71 seconds. The same operation `a86dec07706e447fbb49c68b8e01d151` remained active, completed, and independently rechecked native Idle. Both Idle reports recorded zero actions. The test host exited 0. This qualifies focus recovery at the countdown and Idle boundary. Gameplay during held movement and other routine phases need separate live evidence.

Receipts are under `.local/w101-alt-tab-live-16a79649/`. The trial summary is `trial.json`. The scheduler receipt and both `idle-cycle.json` files are in the operation directory. Two earlier preflights stopped before action admission. One script handled receipt property casing incorrectly and the other detected desktop activity before starting.

The target-scoped keyboard monitor distinguishes the Alt-Tab chord from a gameplay keypress. It holds dispatch while Alt is down, preserves ordinary Tab and Escape, and requires fresh focus and ownership before resuming. Removed the conflicting automatic foreground snapping from launch and continuous runs. A genuine focus change stays with the user.

The read-only `potions-observation` endpoint reported unavailable vitals on client image prefix `818dbe66`. The resource observer reported `stats-layout-unreviewed` and restored its hook. Before a live potion click, qualify the resource layout and confirm a positive active-overworld and flask-control reading on that same client build.

The Safe Harbor projection consumes existing owned UI and capture results for loading and native Idle. A correction verifies client and capture dimensions independently because the real capture includes a border. The final readback on the corrected projection stayed pending because Wizard101 was out of foreground. Native Idle is independent of combat departure, patrol clearance, and landing qualification. Those sources are still required for live recovery dispatch.
