# MC-SETTINGS-CONTROLS-01

Live read-only PASS for identifying the 12 chunks option within a five-face light Settings row. Build based on 9736a2ae with the claimed files, binary SHA256 5AD11520F05CA2D11AC8754355FEF38A1C05517B52D9C06A206DF042F2E361BC. Built in an isolated checkout because the canonical locked build requested lockfile changes. Native Rust WgcWindowCapturer and WinRT OCR; no input, no focus change. Verified Minecraft.Windows PID 22864 and HWND 1435832446 immediately before capture.

Command: settings_controls.exe --hwnd 1435832446. Full-frame 2560x1380. Before owner scroll, [1935,707,2163,791); after, [1935,140,2163,224). Both observations independently discovered five faces and one target with two exact OCR reads. All five faces moved up 567 px. These are visible face bounds, not a verified hit-test. An earlier native-scale capture abstained; area-averaging the text crop before OCR recovered agreement. Other labels still exhibited recognition errors.

Offline with --frame FILE 2048 1104: saved selection [1548,565,1730,632); synthetic 100-pixel shift followed; erased target and duplicated label both abstained. Receipts directory:
C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de/control-discovery/
Live receipts live-normalized.json and live-after-scroll.json. Regression receipts saved-normalized.json, translated-normalized.json, missing-target-normalized.json, duplicate-label-normalized.json. Next: shuffled-position holdout, independent themes, focus and clipping faults, then integrate with the resident subscriber.
