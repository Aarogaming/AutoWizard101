# G5 Q1 — Perception calibrator skeleton (per-game calibration params for readers)

2026-11-23. Rolling (do before live G6/G9). DoD: `W101IdentityService`-style seam — one
`<game>.json` per game carrying the reader-specific calibration params; versioned, git-tracked,
tested by a unit test. Start skeleton: params + how they load.

## Live calib params (W101, from G5-a audit — fill as measured)
| Reader | Param | Notes |
| --- | --- | --- |
| `w101_ui_tree.py` | `layout_id` | profile_for(image) — select r13-current/r15-archived |
| `w101_pose_reader.py` | thresholds (motion, yaw-gain, deadband) | TBD from games |
| `w101_combat_reader.py` | bounds on health/max/pip | TBD |

## Structure (calibrator)
```python
# tools/perception_calibrator.py — loads games/<id>/calib.json; typed access
@dataclass
class ReaderCalib: health_max: Range|None = None; pose_gain: float = 1.0; ...
def load_calib(game_id) -> ReaderCalib | None
```

## Next (rolling)
- Q1 skeleton (this doc + `perception_calibrator.py`), Q2 negatives, Q3 P/R harness.

## Claim(s)
- CORE-VISION: `G5-CALIB-01`
