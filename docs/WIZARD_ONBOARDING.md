# Wizard onboarding & the wizard profile

2026-11-25. The "character set-up department" exists. Its onboarding surface is
`WizardProfile` (`ProjectMaelstrom/Utilities/WizardProfileStore.cs`), with registration and
identity rules in `W101CharacterOperation` + `W101InspectCurrentWizard`.

## The profile (what we build on)

```
WizardProfile(SchemaVersion, Id, Name, School, LastKnownLevel,
              VerifiedCharacterId, ActiveHouseId, Houses[])
```

Validated by `WizardProfileStore.Validate` (SchemaVersion 1, GUID Id, Name 1-100,
School 1-30, LastKnownLevel 1-1000, ≤50 houses). "Level is mutable metadata"
(`W101CharacterOperation`); identity = one name + one unambiguous school.

## Onboarding surfaces (read-only)

1. **`W101InspectCurrentWizard`** (`--Inspect-Current-Wizard`) — reads the visible
   character sheet via OCR (name + level), verifies native Idle, writes
   `current-wizard.json`. Its `Sheet(Name, Level)` feeds onboarding.
2. **`W101CharacterOperation`** (`Utilities/W101CharacterOperation.cs`) — selection-screen
   qualification: school titles (Fire=Pyromancer, Ice=Thaumaturge, …), name+school matching,
   CharacterInfo/Play/GoHome pulses.

## "Wizard owner ID" = `VerifiedCharacterId`

The field the live battle path needs (`--w101-twofaces-battle`, a `ulong`) is
`WizardProfile.VerifiedCharacterId` — the verified character identity onboarded here.

## Offline tool

`tools/wizard_profile.py` — validates + creates a profile JSON from
`name, school, level[, verified_character_id]` (mirrors `WizardProfileStore.Validate`
bounds + the 7 schools). See `tools/tests/test_wizard_profile.py`.

Claims: `WIZARD-PROFILE-01` (root).
