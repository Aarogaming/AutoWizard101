# Maelstrom operations, for dummies

Plain-language guide for the owner. Written 2026-11-25 by Claude. The detailed agent version is
`docs/coordination/CLAUDE_LIVE_RND_HANDLING_GUIDE.md`.

## What Maelstrom is

A helper program that watches Wizard101 and, when you allow it, presses keys and clicks for you. It is one program
(`ProjectMaelstrom.exe`) with a hidden command mode (`--cli`). You normally don't type commands yourself: you tell
Claude what you want, Claude runs the command, and Claude reports what happened.

## The three kinds of command

| Kind | What it does to the game | Examples | Asks you first? |
| --- | --- | --- | --- |
| **Look only (no game contact)** | Nothing. Reads the list of windows and past results. | `windows`, `status`, `help` | No |
| **Watch** | Reads the game's memory for a few seconds (installs a tiny hook, then removes it). Presses nothing. | `module-observe`, `ui-tree-watch`, recordings | Yes, each time |
| **Act** | Presses keys or clicks in the game, after a visible countdown. | `idle-cycle`, `navigation-visit`, `fairgrounds-visit` | Yes, each time, and Wizard101 must be in front |

## Before anything runs

1. **Wizard101 is open and logged in.** One client only.
2. **The game version is known.** After every Wizard101 patch, Maelstrom checks the game's fingerprint (a "hash"). An
   unknown version is refused until it is accepted. Today's version, `12fe6958…`, is accepted by you but **not
   reviewed**, so some features stay off (see "What is off right now").
3. **Nothing else is controlling the game.** Only one Maelstrom job runs at a time.
4. **You said yes** to that specific job in chat.

## How to stop it

- **Say "stop"** in chat. Claude drops a stop file and the job cancels and cleans up.
- **Move the mouse or press a key** during an Act job: it pauses. Escape cancels.
- **If the game acts strangely afterwards** (for example W/S stop moving you): close and restart Wizard101. Tell Claude
  what happened; it will check nothing of Maelstrom is still running.

## What is off right now (build `12fe6958`)

- **Combat reading and auto-combat:** off. The patch moved fields in the combat windows by 8 bytes; a fix is drafted
  (`docs/coordination/drafts/combat-layout-12fe6958/`) but not installed.
- **Position reading ("pose"):** supervised only. It hooks movement code. On 2026-11-25 W/S stopped working during
  a recording (cause not proven; a later walk test with 7 position reads was fine). It is used only with your go,
  never during dialogue or cutscenes, never unattended.
- **Unattended background jobs, snacks, client restart, Crown Shop, volume:** never.

## What works now

- Window and status checks.
- `facts-subscribe`: read-only subscriber that tails an active capture's `ui-observations.jsonl` stream (zero game contact, no `scheduler.lock` needed) and writes timestamped `.events.jsonl` + `DataService` facts.
- `module-observe`: one quick look at what the game shows (Idle, prompts, quest objective). No key presses.
- Quest-only `ui-tree-watch`: objective, prompts and Idle/loading state over 15-60 seconds.
- Screen recordings (video, optional your own key presses, optional quest info). They never press anything.
- `idle-cycle --cycle-mode idle` is ready to try: if you are already in Idle it presses nothing; otherwise one Escape
  and one click on Idle. Not yet run on this build.
- Offline dataset export (`python tools/export_vision_training_dataset.py`): turns saved captures into `dataset.jsonl` + `manifest.json` for Wizard101 or generic RPGs. See [MaelstromVision](MAELSTROM_VISION.md) and [Codex live handoff](CODEX_LIVE_HANDOFF_VISION_HUB.md).

## Typical requests you can make

- "Check the game is ready" → windows, hash, status (no game contact).
- "Subscribe to the active capture" → `facts-subscribe` (no game contact, safe alongside an active recording).
- "Take a look at the game" → one `module-observe`.
- "Record me questing" → screen + your keys + quest info; loading screens split the recording into segments.
- "Put me in Idle" → `idle-cycle` (needs the game in front and your hands off).
- "Review the latest patch" → offline comparison of the game code, no game contact.

## After a Wizard101 patch

1. Claude reads the new hash (no game contact) and runs an offline check that the hooks still match.
2. You decide whether to **accept** the new version so watching can work again. Accepting is not the same as
   reviewed: features that read deeper game data stay off.
3. Claude compares the new game code with the last reviewed version and lists what changed. Each changed piece is a
   "hypothesis" until checked. Today: 453 of 472 checked fine, 9 changed for real, 10 still being checked.

## Reading a result

Every job writes a report. The words to look for:

- `Completed` and `cleanupConfirmed: true` / `HookRestored: true`: finished and left the game as it was.
- `inputCount: 0`: no keys or clicks were sent.
- `liveQualified: false`: the reading is a candidate, not a proven fact. That is normal for now.
- Exit codes: 0 done, 2 not completed, 3 cancelled, 1 setup error.

## Where things live

- Reports and recordings: `.local/claude-runs/` (on this PC only, not in git).
- Job history: `%LOCALAPPDATA%\Maelstrom\operations\`.
- Safety lock: `%LOCALAPPDATA%\Maelstrom\session-locks\game-input.lock` (reads `0` when nothing holds the keyboard).
