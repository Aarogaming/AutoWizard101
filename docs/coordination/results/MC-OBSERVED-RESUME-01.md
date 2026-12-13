# Observed settings and Resume control

Scope: a reusable observed-label resolver and a bounded pause-to-HUD transition. Source: crates/maelstrom-platform/src/observed_control.rs. The caller supplies current client-space rectangles, target identity, frame sequence and a lease-enforcing click operation. A dispatch attempt is consumed even on error. Only a successful dispatch followed by newer same-surface evidence of pause gone and HUD present can verify success. The module is awaiting production host integration.

Read-only observations: the separate screenshot survey of the 1280×676 pause menu found four bright rectangular controls. Standard OCR read Settings at [147,321,607,359], Browse Add-ons!, Save & Quit and Fiesume Game. The spelling error persisted with nearest-neighbor enlargement at 2× and 3×. Exact matching should abstain; a second independently validated recognizer can resolve it. The Settings-center unit fixture uses that recorded rectangle. No automated click, submenu visit, HUD transition or calibrated movement is claimed.

Saved configuration: 518 lines in the observed Bedrock options file. A filtered inventory retains numeric settings and omits sensitive/free-text values. Standard keyboard profile: W/A/S/D, jump Space, inventory E, sneak Ctrl, sprint Shift. Full keyboard gameplay 0; alternate profile differs. No live key dispatch was used to verify those bindings. The declared candidate Sprint/Sneak bindings in the Minecraft pack require reconciliation.

Survey contract for pack-neutral reuse: record screen identity and breadcrumb, visible controls and current values, enabled/disabled status, source frame and client-space bounds. Verify page changes with a page-specific landmark. Scroll with overlapping rows and retain newly seen controls. Stop at verified bottom or report incomplete coverage. Backtrack to the parent and verify it. Unknown labels remain pending. Navigational controls alone are actionable during read-only settings surveys; never change option values to discover them.

Evidence directory: C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de. Files: bedrock-settings-inventory.json, bedrock-resume-current.png, bedrock-pause-menu-ocr.json, survey-menu-frame.py.

A thresholded secondary OCR pass within the observed button rectangle read Resume Game exactly at 100% and 125% on the same recorded layout. It still missed at 75%. The primary pass found Settings at all three scales. This is calibration on one frame; live HUD transition and unseen-layout validation remain open.

## Foreground Escape replay

An interactive-desktop process refresh confirmed Minecraft.Windows, PID 22864, HWND 1435832446. Rust WGC captured 2560x1380 at frame timestamp 659007894. The narrow Settings detector found zero option rows, which leaves the current screen unknown. Actual game input count: 0.

The isolated Rust resident host passed observed_escape_replay_requires_fresh_focused_pause_and_checks_hud (1 passed, 196 filtered). On a focused, fresh, pinned pause fixture it dispatched one Escape through the in-memory actuator, producing key down and key up and clean release. Missing lease, wrong window, missing focus, stale frame, unknown pause state and attempting live mode were rejected before mock input. A missing HUD after a press kept the outcome unverified. This test exercises pause to gameplay; Settings to pause is still pending. The repository module has the Escape transition; resident integration is staged in isolation until platform lib.rs registration. The test was not run on the installed host.

Evidence: C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de/control-discovery/escape-test.log and bedrock-progression-preflight.json.

Full-frame live Rust preflight (read-only): Minecraft.Windows PID 22864, HWND 1435832446; 2560x1380, WGC timestamp 659470688. Full-window OCR read both "Resume Game" and "Game is paused". This identifies the pause menu. Command: bedrock_screen_preflight.exe 1435832446 current-bedrock.bgra. Binary SHA256 7306CD9714E736061F59ACC9EC18CBE332F0AF5786D995A8B42C5411F5F327B4. Receipt: C:/Users/aarog/.codex/visualizations/2026/10/30/01a18afe-7c09-7500-af76-c80a05ab85de/control-discovery/current-bedrock.json. Zero game inputs. Next live transition: foreground verified pause, one Escape through the booked controller, then a fresh HUD observation.
