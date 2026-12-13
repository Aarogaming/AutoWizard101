# MaelstromVision

`MaelstromVision` is the shared read-only vision, OCR, anchor-tracking, and desktop-grounding subsystem for Maelstrom. Game packs supply labels, contrast presets, and action policies; `MaelstromVision` owns frame reading, OCR, multi-scale template matching, and context-relative coordinates without owning input dispatch.

## Core Modules

- **[MaelstromVision.cs](../ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromVision.cs)** — Shared Windows OCR engine (`ReadTextRegionAsync`, `PrepareOcrAsync`, `IsOcrAvailable`), `FindTextAsync`, `FindTemplateAsync`, and `FindButtonRows`.
- **[TemplateButtonFinder.cs](../ProjectMaelstrom/ProjectMaelstrom/Utilities/TemplateButtonFinder.cs)** — Pure-C# multi-scale zero-mean normalized cross-correlation (ZNCC) matcher across `0.65x–1.40x` scales for resolution/scale/position invariance.
- **[ContextAnchorRegistry.cs](../ProjectMaelstrom/ProjectMaelstrom/Utilities/ContextAnchorRegistry.cs)** — Shared `(Context, Label) -> ContextAnchor` cache that fast-paths matching frames/epochs and re-acquires anchors automatically on resize or `TransitionEpoch` changes.
- **[DesktopUiAutomation.cs](../ProjectMaelstrom/ProjectMaelstrom/Vision/DesktopUiAutomation.cs)** — Tier 1 Win32 child-control inspector (`InspectChildControls`, `FindControlByText`) for sub-millisecond control bounds on standard desktop windows without OCR.
- **[MaelstromVisionOcr.cs](../ProjectMaelstrom/ProjectMaelstrom/Vision/MaelstromVisionOcr.cs)** — `IOcrBackend` / `WindowsOcrBackend` delegating to `MaelstromVision.ReadTextRegionAsync`.
- **[MaelstromVisionVlm.cs](../ProjectMaelstrom/ProjectMaelstrom/Vision/MaelstromVisionVlm.cs)** — Tier 3 local Ollama VLM client for zero-shot desktop/MMORPG screen grounding.
- **[MaelstromVisionEngine.cs](../ProjectMaelstrom/ProjectMaelstrom/Vision/MaelstromVisionEngine.cs)** — Unified tiered router (`ResolveControlAsync`: Tier 1 UIA -> Tier 2a Template Anchor -> Tier 2b ROI OCR -> Tier 3 VLM; `ProbeWhereAmIAsync`; `RunBoundedAction`).
- **[ScreenBoundedActionLoop.cs](../ProjectMaelstrom/ProjectMaelstrom/Utilities/ScreenBoundedActionLoop.cs)** — Context-relative execution loop bounded by live screen predicates (`untilSatisfied`, `TransitionEpoch`, and `loading` state).

## Softwired Configuration

`MaelstromVisionEngine` and `MaelstromVisionVlm` read environment overrides (with explicit constructor overrides taking precedence):

| Variable | Default | Purpose |
| :--- | :--- | :--- |
| `MAELSTROM_VISION_MIN_CONFIDENCE` | `0.80` | Minimum ZNCC template match confidence (`(0.1, 1.0]`). |
| `MAELSTROM_VISION_OCR` | `true` | Enables/disables Tier 2 ROI OCR fallback (`false` disables). |
| `MAELSTROM_VISION_VLM` | `false` | Enables Tier 3 local VLM fallback when `true`. |
| `MAELSTROM_VLM_MODEL` | `qwen2.5vl:3b` | Ollama model tag (e.g. `qwen2.5vl:7b`, `ui-tars`). |
| `MAELSTROM_VLM_ENDPOINT` | `http://127.0.0.1:11434/api/generate` | Local Ollama generate endpoint. |
| `MAELSTROM_VLM_TIMEOUT_SECONDS` | `45` | VLM HTTP request timeout (`1–300` seconds). |

## Model-Free by Default (VLM Optional)

`MaelstromVisionEngine` **never requires a neural/VLM model** to operate:
- **Default path (zero model reliance)**: Tier 1 (`DesktopUiAutomation`) + Tier 2a (`ContextAnchorRegistry` / `TemplateButtonFinder`) + Tier 2b (`WindowsOcrBackend`) + `EntityTrackletRegistry`.
- **Optional Tier 3 (`MaelstromVisionVlm`)**: Disabled by default (`MAELSTROM_VISION_VLM=false`). Only runs when explicitly enabled via `MAELSTROM_VISION_VLM=true` or `allowVlm: true`.

## Training Dataset Export (`wizard101` & Generic RPGs)

Export any Maelstrom capture directory (`ui-observations.jsonl` / `.events.jsonl` + `input-events.json` + saved frames) into dense, temporally aligned `dataset.jsonl` + `manifest.json`:

```powershell
python tools/export_vision_training_dataset.py --capture-dir <capture_dir> --output-dir <dataset_dir> --game wizard101
python tools/export_vision_training_dataset.py --capture-dir <capture_dir> --output-dir <dataset_dir> --game generic-rpg
```

## Typical Usage

```csharp
var vision = new MaelstromVisionEngine();
var target = await vision.ResolveControlAsync(
    windowHwnd: hwnd,
    frame: capturedBitmap,
    label: "PLAY",
    template: playTemplate,
    context: "character-select",
    transitionEpoch: subscriber.TransitionEpoch);
```
