# G4 — Generic target-identity & geometry service (spec + extract)

2026-11-23. Rolling task (DoD: one identity provider + one geometry normalizer consumed by all
adapters; no game-specific logic in the generic service; fail-closed on stale identity).

## State (live, this pass)
- **W101IdentityProvider** (`ProjectMaelstrom/.../Utilities/W101IdentityProvider.cs`) resolves a
  `GameWindow` → `WizwalkerTarget` (Handle, ProcessId, StartedUtcTicks, ProcessName, ImagePath,
  ImageSha256) via `WizwalkerTarget.FromWindow` — per-game W101 logic (uses `Process.GetProcessById`,
  `MainModule.FileName`).
- **Geometry freshness:** ~~observed `Products/.../Utilities/Circuit/CircuitSnapshot.cs` has `IsCurrent`,
  `AARoneous.../Cartesian.cs` (identity/geometry normalizers, appears general).~~ **Not supported (pass 157, 2026-11-25).**
  `ProjectMaelstrom/ProjectMaelstrom/Utilities/Circuit/CircuitSnapshot.cs` exists but contains no `IsCurrent` or freshness member, and no
  `Cartesian.cs` exists anywhere in the repo. No geometry normalizer or geometry-freshness code is part of the identity service.

## Gaps found
- `GameWorkspaceCatalog` hardcodes Dodge routing (`IsDodgeWindow`, `RequireDodgePack`) — a
  GameWorkspace is a window title + process name match; there is no generic "identity provider"
  consuming it for all games.
- Identity (image SHA-256 allowlist) is currently per-game hardcoded in
  `W101IdentityProvider`/readers — move into a shared `IGameIdentityProvider` + `GameTargetIdentity`
  (already a struct, now shared by the adapter seam).
  *Corrections (pass 157):* `GameTargetIdentity` is a `sealed record` (a class), not a struct. `W101IdentityProvider` holds no allowlist; it
  only forwards to `W101IdentityService`. The reviewed-hash allowlists live elsewhere (`W101BuildHashCheck.ReviewedBuilds`,
  `W101UiTreeOperation.SupportsClientImage`, `tools/w101_ui_tree.py`). `IGameIdentityProvider` already existed before this slice.

## Next (rolling)
- Extract a `W101IdentityService` (`IGameIdentityService`) consolidating: `Resolve(window)` +
  `IsCurrent(identity)` + `SignedChecksum(image)` (allowlist) + geom-freshness — port `W101IdentityProvider`
  onto it (no behavior change) and make `W101Adapter.Identity` a facade over it.

## Status of the `W101IdentityService` slice (pass 157 audit, verified against code; nothing run live)

Commit `a915f598` ("G4 generic identity service") is smaller than its name and the "Next" item above suggest. **Draft, not a completed G4.**

- It adds `W101IdentityService`, a **static, W101-named** class with three members: `Resolve(window)` (calls `WizwalkerTarget.FromWindow`),
  `IsCurrent(identity)` (calls `GameWindows.IsCurrent`) and `SignedChecksum(path)`. `W101IdentityProvider` now forwards to it. This is a
  pure move; the G4 DoD "no game-specific logic in the generic service" is not met, because the service is W101-specific
  (`FromWindow` requires process name `WizardGraphicalClient`).
- There is no `IGameIdentityService` interface and no second game using it. `GameWorkspaceCatalog`'s Dodge routing (`IsDodgeWindow`,
  `RequireDodgePack`) is untouched.
- `SignedChecksum` is a plain SHA-256 of the file via `GameExperiments.Digest` (which rejects missing or reparse-point files). Nothing is signed,
  there is no allowlist, and **no code calls it** (`WizwalkerTarget.FromWindow` calls `GameExperiments.Digest` directly).
- Tests: `W101IdentityProviderTests.cs` covers the provider's delegation (e.g. `IsCurrent` matches `GameWindows.IsCurrent`); the service has no test of its own.
- "Fail-closed on stale identity": `FromWindow` throws for a non-current window and `IsCurrent` re-checks, which is real, but it predates this slice.

## Claim(s)
- G4 slices below as opened; rolling-list `CORE-DOMAIN-SPLIT-G8-01`-style claims.
