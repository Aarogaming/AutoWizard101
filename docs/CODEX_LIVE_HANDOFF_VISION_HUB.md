# Codex Live Handoff — MaelstromVision, DataHub & CapabilityRouter

All offline implementation and verification on `maelstrom/rust-architecture-v1` is complete. This guide gives Codex a plug-and-play checklist for **live qualification** when `WizardGraphicalClient.exe` (`12fe6958...`) is in the foreground and no other capture holds `scheduler.lock`.

## 1. Architecture Summary (Input -> Truth -> Output)

- **Input / Data Side (`MaelstromDataHub`, `MaelstromDataHubInspector`, `MaelstromVisionEngine`, `W101ObservationSubscriber`, `W101GroundingSubscriber`)**:
  - **6 Categorized Data Domains + Topic Pub/Sub**: `MaelstromDataHub` mirrors Rust `maelstrom_core::data_service` (`Context`, `Knowledge`, `Intent`, `Resources`, `Actions`, `Governance`) over a `DataTopic` bitmask subscriber bus (`SubscribeTopics`), automatically pre-seeding default W101 `WorldTopologyPack` and `CombatKnowledgePack` on startup without advancing sensor staleness (`ObservedUtcTicks`).
  - **Live Telemetry Inspector, Pump & HUD**: `MaelstromDataHubInspector` subscribes to `DataTopic.All` (bounded 64-event ring buffer) and feeds `data.inspect`, `DiagnosticsService.FormatDataHubDiagnostics`, and `MaelstromHomeForm` / `OverlayHudForm.BindToDataHub`. `MaelstromDataHubObservationPump` (also reachable via `data.poll-telemetry`) ingests read-only `W101TelemetryData` and verified `W101UiTreeResult` frames with fail-closed hook/cleanup guards and monotonic `TransitionEpoch` advancement.
  - **Lock-free multi-subscriber observation tailer**: `W101ObservationSubscriber` reads `ui-observations.jsonl` with `FileShare.ReadWrite | FileShare.Delete` (zero `scheduler.lock` contention, zero second hook).
  - **Tiered clock (`PlannerTier`)**:
    - `Reflex` (`16 ms`): tail poll + immediate `TransitionEpoch` invalidation on `loading: true -> false`.
    - `ShortTerm` (`250 ms`): on-demand / post-transition `"where am I"` grounding + quiet suppression once satisfied.
    - `LongTerm` (`2000 ms`): energy regen monitor (goes quiet at `100%`, wakes below `100%`).
  - **MaelstromVision (`MaelstromVision.cs` + `Vision/` + `TemplateButtonFinder.cs` + `ContextAnchorRegistry.cs`)**:
    - Single Windows OCR truth (`MaelstromVision.ReadTextRegionAsync` / `IsOcrAvailable`).
    - Pure-C# (`TemplateButtonFinder`) and Rust (`crates/maelstrom-reflex/src/template_finder.rs` -> `maelstrom_find_template_bgra`) multi-scale ZNCC matching (`0.65x–1.40x`) + `EntityTrackletRegistry` velocity prediction.
    - Model-free by default (`MAELSTROM_VISION_VLM=false`). Optional Tier 3 Ollama VLM (`qwen2.5vl:3b` verified present locally on `127.0.0.1:11434`) auto-distills patches into Tier 2 `ContextAnchorRegistry`.
- **Output Side (`MaelstromCapabilityRouter`, `JobDeckHost`)**:
  - `JobDeckHost.Handle("borrow")` returns the current `DataBorrow` (`Sequence`, `TransitionEpoch`, `ObservedUtcTicks`, `Loading`, `Grounded`, `Location`, plus the 6 domain snapshots).
  - `JobDeckHost.Handle("capability-catalog")` lists all `27` registered capabilities (`data.*`, `vision.*`, `nav.*`, `combat.*`, `deck.*`, `inventory.*`, `progression.*`, `dungeon.*`, `side.*`, `supervisor.step`, `chest.solve`, `fishing.evaluate`, `learn.*`, `onboard.*`).
  - `JobDeckHost.Handle("route-capability")` dispatches any registered capability — enforcing `!Loading && !IsStale && EpochMatch` before any Navigation or Action runs.

## 2. Pre-Live Build Step (Run Once `ProjectMaelstrom.exe` Is Unlocked)

```powershell
# 1. Build Release native + managed binaries (requires no running Release ProjectMaelstrom.exe locking bin\Release)
$env:DOTNET_PROCESSOR_COUNT='2'
dotnet build ProjectMaelstrom/ProjectMaelstrom/ProjectMaelstrom.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror
dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter "FullyQualifiedName~MaelstromUnifiedHostTests|FullyQualifiedName~MaelstromCategorizedDataServiceTests|FullyQualifiedName~W101DataServiceExecutionIntegrationTests"
cargo test --workspace --offline
```

## 3. Live Qualification Sequence (Follow `docs/MAELSTROM_OPERATIONS_FOR_DUMMIES.md`)

1. **Look-only check (no game contact)**:
   ```powershell
   $exe = "ProjectMaelstrom\ProjectMaelstrom\bin\Release\net9.0-windows10.0.22621.0\ProjectMaelstrom.exe"
   & $exe --cli windows --output .local\live-windows.json
   & $exe --cli status --output .local\live-status.json
   ```
2. **Lock-free subscriber check (if another capture owns `scheduler.lock`)**:
   ```powershell
   & $exe --cli facts-subscribe --workspace F:\Modlists\AutoWizard101 --duration-seconds 5 --output .local\live-subscribe.json
   # Writes .local\live-subscribe.json + .local\live-subscribe.events.jsonl
   ```
3. **Watch (`module-observe`, asks user first, combat OFF)**:
   - Confirm `Wizard101` window identity (`handle`, `processId`, `startedUtcTicks`), run `module-observe`, and verify `W101GroundingSubscriber` grounds `TransitionEpoch` cleanly.
4. **Act (`idle-cycle --cycle-mode idle`, asks user first + Wizard101 in front)**:
   - Verify `DataBorrow.CanAct(...) == true` and confirm verified native `Idle` cleanup.
5. **Offline Dataset Export (post-session)**:
   ```powershell
   python tools/export_vision_training_dataset.py --capture-dir <capture_dir> --output-dir <dataset_dir> --game wizard101
   ```
