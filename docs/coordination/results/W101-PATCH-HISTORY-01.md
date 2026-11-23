# Wizard101 Patch History and launcher settings

November 23, 2026 · Source implementation with a native Tool Center command and
the headless `--cli patch-history --output <new-report.json>` command. Each run
uses the existing installed-game discovery and one local history directory per
installation. The CLI accepts the usual `--data-root` selection.

The initial scan records a baseline. Subsequent scans distinguish added,
removed and changed files and retain a new snapshot only when the installation
or its saved video settings changed. The executable and minigame fingerprints,
package list and per-package CRC records use SHA-256. WADs contribute size
and modification metadata, with no bulk archive hashing. The inventory is read
again before publication so a detected mid-scan change cannot replace the
baseline. Scans are explicit, with no background poll. Existing patch XML
manifest comparison remains available in Tool Center.

## Launcher findings

The installed `Wizard101.exe` is a 32-bit bootstrap. Its saved static analysis
names `PatchClientLauncher` and the launcher-bank selector. Both installed
PatchClient banks contain a `WizardLauncher.exe` and `Configurator.exe` pair.
Their launcher hashes agree across banks, and their configurator hashes agree
across banks. The binaries' bounded static string check found `Configurator.exe`
and `config.xml` in the launcher, and `VideoSettings`, `IsFullscreen`,
`Resolution`, `BitDepth` and `ShadowDetail` in the configurator.

The installed `Bin/config.xml` contains `VideoSettings/RECORD` with typed fields.
Patch History saves the allowlisted display and graphics values separately from
patch changes, including resolution, fullscreen, interface size and scale,
texture detail and shadows. Files, preferences and volume in Wizard101 are
untouched. Neither launcher bank was executed. The audit did not independently
test an interactive pre-launch change or restore, and snapshots are not applied
to the game. Account, launcher log contents and server configuration are
excluded from the recorded data.

## Installed read and recheck

Both native CLI calls exited 0. The first saved 5,218 entries, including
2,600 WADs, 2,601 CRC records and 10 minigame DLLs. The second found the same
content and settings and reused the snapshot. The saved display record included
2560 × 1440, windowed, and raw UI size and scale. See
`.local/w101-patch-history-01/qualification-1c2a3b59/` for both receipts.

## Spellbook tools in the same host

The Spellbook now opens the native Card Workshop after a fresh exact-window
check confirms the host has finished active or pending work. Opening it does
not request foreground. The Variables view uses the same snapshot cadence and
lists value, alias, type, source, freshness and applicable routine scope. It
clears stale values on target changes and adds no scan demand or second owner.
The existing Workshop remains the editor for save, versioning and replay.

The game-neutral follow-up starts with a narrow target and observation adapter
contract around existing bindings. Keep Patch History, Wizard101 owner layouts
and spell/loot rules on the Wizard101 side. Prove that a second game supplies
the same scheduler and replay contracts before changing pack authority or
moving Rust domain modules. [Game-neutrality audit](GAME-AGNOSTIC-GAP-AUDIT-01.md)
