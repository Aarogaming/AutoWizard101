# G4 — Generic target-identity & geometry service (spec + extract)

2026-11-23. Rolling task (DoD: one identity provider + one geometry normalizer consumed by all
adapters; no game-specific logic in the generic service; fail-closed on stale identity).

## State (live, this pass)
- **W101IdentityProvider** (`ProjectMaelstrom/.../Utilities/W101IdentityProvider.cs`) resolves a
  `GameWindow` → `WizwalkerTarget` (Handle, ProcessId, StartedUtcTicks, ProcessName, ImagePath,
  ImageSha256) via `WizwalkerTarget.FromWindow` — per-game W101 logic (uses `Process.GetProcessById`,
  `MainModule.FileName`).
- **Geometry freshness:** observed `Products/.../Utilities/Circuit/CircuitSnapshot.cs` has `IsCurrent`,
  `AARoneous.../Cartesian.cs` (identity/geometry normalizers, appears general).

## Gaps found
- `GameWorkspaceCatalog` hardcodes Dodge routing (`IsDodgeWindow`, `RequireDodgePack`) — a
  GameWorkspace is a window title + process name match; there is no generic "identity provider"
  consuming it for all games.
- Identity (image SHA-256 allowlist) is currently per-game hardcoded in
  `W101IdentityProvider`/readers — move into a shared `IGameIdentityProvider` + `GameTargetIdentity`
  (already a struct, now shared by the adapter seam).

## Next (rolling)
- Extract a `W101IdentityService` (`IGameIdentityService`) consolidating: `Resolve(window)` +
  `IsCurrent(identity)` + `SignedChecksum(image)` (allowlist) + geom-freshness — port `W101IdentityProvider`
  onto it (no behavior change) and make `W101Adapter.Identity` a facade over it.

## Claim(s)
- G4 slices below as opened; rolling-list `CORE-DOMAIN-SPLIT-G8-01`-style claims.
