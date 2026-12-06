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

## Audit note (pass 160, 2026-11-25, checked by running the tool and searching `tools/`)

**This is a skeleton and a draft; the DoD above is not met.**

- **No calibration data exists.** There is no `games/` directory and no `calib.json` for any game, so `list` prints nothing and `show w101` prints
  `null`. The heading "Live calib params (W101)" and the table below it are a to-do list, not measured values; the pose and combat rows say TBD.
- **Nothing uses it.** `load_calib` / `perception_calibrator` appear nowhere in `tools/` except the module itself, so no reader reads these params.
- **Test and loader (updated in pass 161).** When this note was written there was no test, and the loader accepted a wrong-typed value
  (`"pose_gain": "fast"`), left `[1, 100]` as a list, dropped misspelled keys, and raised `AttributeError` / `TypeError` on a list file or an `__init__` key.
  Pass 161 made the loader strict (`CalibError` for a non-object, unknown key, wrong type, bad range, non-finite number, bad game id, or oversize file;
  tuples normalized) and added `tools/tests/test_perception_calibrator.py` (17 tests, temp files only). Still true: **no version field**, so "versioned"
  is not delivered, and there is no data and no consumer.
- **The `layout_id` row is mislabeled.** `ReaderCalib.layout_id` is described in the code as a "pose/combat reader profile override", while the table
  attributes it to `w101_ui_tree.py`'s `profile_for(image)`. `profile_for` does exist and returns `r13-current` / `r15-archived`, but it selects by the
  client image hash inside the worker; it does not read any calibration file.
- **The cited claim ID does not exist.** `G5-CALIB-01` is not in `docs/coordination/claims.json`. The claim registered for this work is
  `CORE-G5-PERCEPTION-CALIBRATION-01`, which owns `docs/G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING.md`, not this `_Q1` file.
- The `W101IdentityService`-style wording in the DoD is not meaningful: that class is a static W101 helper (see `G4_GENERIC_IDENTITY_GEOMETRY_SERVICE.md`).
- Q2 (`tools/fixtures/reader_negatives/v1`) and Q3 (`tools/eval_reader_precision_recall.py`) now exist; see `G5_NEGATIVES_DATASET_START.md` for their limits.

## Claim(s)
- CORE-VISION: ~~`G5-CALIB-01`~~ not registered; see `CORE-G5-PERCEPTION-CALIBRATION-01` above.
