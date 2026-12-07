# Minecraft Achievement Operations Workspace (`PROP-MC-ACHIEVEMENT-OPERATIONS-01`)

Disposable, versioned offline corpus for training and verifying extended-run `OperationEnvelopeV1` chains against measurable `intent -> execution -> independent reward` loops.

## Safety & Authority Boundaries

1. **Zero Mods / Zero Installed-File Writes:** Uses vanilla datapack advancement definitions and disposable seed metadata only. No `.jar` mods, loaders, plugins, or launcher edits are permitted.
2. **Authoritative Keep-Out Semantics:** `overwrite_save`, `delete_world`, `modify_game_files`, `install_mod`, `crown_purchase`, and `volume_change` are hard-blocked at compile time by `crates/maelstrom-platform/src/mc_achievement_ops.rs`.
3. **Calibration vs. Holdout Isolation:** Every entry in `corpus_manifest.json` declares `"split": "calibration"` or `"split": "held_out"` with a 64-character SHA-256 digest. Offline parameter tuning (`tune_and_verify_holdout`) reads **only** `calibration` entries and stages a digest-bound `CandidatePatchSet` (`BindingStatus::Candidate`); `held_out` entries are evaluated strictly read-only without tuner access.
4. **Facts != Authority != Actions:** An advancement toast (`hud.advancement_toast`) or inventory delta (`vital.reward_delta_ratio`) is an observation fact, never dispatch authority. Live execution (Slice E) remains gated on a pinned 64-hex `Minecraft.Windows.exe` SHA-256 fingerprint, an owner-scoped `Play` session, and a single `UserInputLease`.

## Offline Verification

Run the Slices A–D compiler, milestone-session, tuner, and holdout test suite offline:

```powershell
cargo test -p maelstrom-platform --lib mc_achievement_ops --locked
```

## Specialized Robotics Test Tracks (`robotics_test_tracks.json`)

Six curated **Java Edition** seeds in [robotics_test_tracks.json](robotics_test_tracks.json) isolate distinct failure modes—low-friction ice-boat drift (`-62987873005198693`), multi-island water crossings (`482838561269378721`), 3D verticality & daylight-to-darkness mineshaft drift (`-5815759509554359052`), tight-quarters Trial Chamber combat & `TON` cooldowns (`-4214219318972524774`), Deep Dark `XIO` stealth suppression (`7980363013909395816`), and desert scarcity & TNT trap avoidance (`4571223105962777273`)—mapped to target Constellation nodes.
