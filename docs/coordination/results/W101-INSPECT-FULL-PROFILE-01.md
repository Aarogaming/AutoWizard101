# Inspect Current Wizard full profile

The Inspection card has an identity mode and a full mode. Full mode reads the main school totals and advanced page 1 for the same displayed wizard. The live card uses the existing scheduler, captures the main page, clicks the visually matched advanced tab, and checks native Idle before building the profile. The two supplied pages were tested offline. Live tab selection and cleanup still need qualification.

## Build or replay a profile

Open **Wizard profile** in the Deck Builder, select the main and advanced screenshots, and save a new JSON file. The window displays all eight school rows with their original units. The equivalent offline command is:

```text
ProjectMaelstrom.exe --Inspect-Current-Wizard --full --screens main.png advanced.png new-profile.json [capture-receipt.json]
maelstrom-combat-log.exe --predict-hand ui-result.json --what-if-profile new-profile.json
```

The screenshot reader matches page headings and school-icon rows, reads digits inside each cell and verifies the name and level on both pages. Both source hashes are recorded. The supplied capture size is the tested size. Advanced page 2 and individual gear items are outside the two screenshots.

The optional capture receipt references both exact PNG hashes, capture times, target, backend observations and equipment observations. The builder retains qualified wizard identity, level, gold and resource readings from the same client and subject. A loadout hash requires complete, unchanged equipment observations bracketing both captures, including item instance and modifier evidence. The matching combat owner and an independently matching current gear hash are required by the Rust bound mode. No qualified live producer for the complete gear list or the school totals was found. Name and level alone support a what-if profile.

## Offline evidence

The native shortcut read Luke Skywalker, level 108, from both pages. All 48 school cells and all three scalar values matched manual transcription. The first screenshot used for both inputs was rejected with exit 1 and produced no profile. Source image hashes, values and binding status are in `.local/w101-inspect-full-result/wizard-build.json`.

The Rust worker replayed the saved Twoface round 3 hand with the screenshot profile and with the Fire and Shadow rows exchanged. Both proposed the same Fire Dragon on the same two enemies. The modeled immediate damage changed from 972 to 621. A bound replay of the screenshot-only profile waited for identity and equipment evidence. The exact commands, exits, hashes and generated reports are in `.local/w101-inspect-full-result/rust-profile-replay.json`. A controlled hand with equal-strength Fire and Life attacks switched selection when the Life profile became stronger. Damage and piercing affect this comparison. Critical and block are ratings, and the remaining observed fields are retained for subsequent scoring.

The Release build passed with warnings treated as errors. The focused profile, inspection and deck-host suite passed 74 of 74. The test project used the existing targeted build exclusion for two unrelated test sources. See `.local/w101-inspect-full-result/wizard-profile-host.trx`. Five Rust coach tests and five combat-log tests passed. This run used saved screens and hands throughout.
