"""Offline tests for tools/skeleton_autofill.py."""

from __future__ import annotations

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

from skeleton_autofill import (  # noqa: E402
    SCHEMA_VERSION,
    AutofillError,
    bind_knowledge,
    build_patch,
    discover_bindings,
    discover_decks,
    discover_sensors,
    main,
)


def make_trace(samples: list[dict]) -> dict:
    return {
        "schemaVersion": SCHEMA_VERSION,
        "gameId": "minecraft",
        "packRevision": "mc-demo-v1",
        "session": "synthetic-walk",
        "samples": samples,
    }


def hold_forward() -> list[dict]:
    return [
        {
            "tMs": 100,
            "event": {"type": "keyDown", "token": "W"},
            "observation": {"pose": {"x": 0.0, "y": 0.0, "yaw": 0.0}, "promptText": ""},
        },
        {
            "tMs": 600,
            "event": {"type": "keyUp", "token": "W"},
            "observation": {"pose": {"x": 5.0, "y": 0.0, "yaw": 0.0}, "promptText": ""},
        },
    ]


class SkeletonAutofillTests(unittest.TestCase):
    def test_bind_discovery_from_hold_click_and_labelled_intent(self):
        samples = hold_forward()
        samples.append(
            {
                "tMs": 700,
                "event": {"type": "mouseClick", "button": 2},
                "observation": {"promptText": "Open Chest"},
            }
        )
        samples.append(
            {
                "tMs": 800,
                "event": {"type": "keyDown", "token": "SPACE", "intent": "Jump"},
                "observation": {},
            }
        )
        bindings, _ = discover_bindings(samples)
        by_action = {b["semanticAction"]: b for b in bindings}
        self.assertEqual(by_action["MoveForward"]["inputToken"], "W")
        self.assertEqual(by_action["MoveForward"]["occurrences"], 1)
        self.assertIn(
            "pose-delta-after-hold", by_action["MoveForward"]["evidenceNotes"]
        )
        self.assertEqual(by_action["Interact"]["inputToken"], "MOUSE_RIGHT")
        self.assertEqual(by_action["Jump"]["inputToken"], "SPACE")
        for binding in bindings:
            self.assertEqual(binding["status"], "Candidate")
            self.assertEqual(binding["provenance"], "EmpiricalDemo")
            self.assertEqual(binding["revision"], 1)

    def test_sensor_discovery_dedupes_and_rejects_unknown_kind(self):
        samples = [
            {
                "tMs": 1,
                "event": {"type": "mouseClick", "button": 2},
                "observation": {
                    "promptText": "Open Chest",
                    "sensors": [
                        {
                            "factId": "vital.health_ratio",
                            "kind": "bar_gauge",
                            "roiKey": "hud.hearts",
                        },
                        {
                            "factId": "vital.health_ratio",
                            "kind": "bar_gauge",
                            "roiKey": "hud.hearts",
                        },
                        {
                            "factId": "hud.prompt_text",
                            "kind": "ocr_region",
                            "roiKey": "hud.actionbar",
                        },
                    ],
                },
            }
        ]
        sensors = discover_sensors(samples)
        self.assertEqual(
            [s["factId"] for s in sensors], ["hud.prompt_text", "vital.health_ratio"]
        )
        health = next(s for s in sensors if s["factId"] == "vital.health_ratio")
        self.assertEqual(health["orientation"], "horizontal")
        self.assertEqual(health["status"], "Candidate")
        prompt = next(s for s in sensors if s["factId"] == "hud.prompt_text")
        self.assertEqual(prompt["orientation"], "")
        bad = [
            {
                "tMs": 1,
                "event": {"type": "keyDown", "token": "W"},
                "observation": {
                    "sensors": [{"factId": "x", "kind": "magic", "roiKey": "hud.x"}]
                },
            }
        ]
        with self.assertRaises(AutofillError):
            discover_sensors(bad)

    def test_deck_discovery_requires_repetition_and_collapses_repeats(self):
        ordered = [
            ("MoveForward", "run-a"),
            ("MoveForward", "run-a"),
            ("Interact", "run-a"),
            ("MoveForward", "run-b"),
            ("Interact", "run-b"),
        ]
        decks = discover_decks(ordered, min_occurrences=2)
        self.assertEqual(len(decks), 1)
        self.assertEqual(decks[0]["occurrences"], 2)
        self.assertEqual(
            [e["leafActionId"] for e in decks[0]["entries"]],
            ["MoveForward", "Interact"],
        )
        self.assertEqual([e["costUnits"] for e in decks[0]["entries"]], [2, 1])
        self.assertEqual(discover_decks(ordered[:3], 2), [])

    def test_knowledge_binding_uses_compiled_lookup_and_reports_unknown(self):
        snapshot = {
            "entities": [
                {"entityId": "mc.creeper", "displayName": "Creeper", "kind": "enemy"},
                {"entityId": "mc.pig", "displayName": "Pig", "kind": "passive"},
            ],
            "relationships": [
                {
                    "subjectEntityId": "mc.creeper",
                    "typeId": "effective_against",
                    "objectEntityId": "tool.diamond_sword",
                }
            ],
        }
        result = bind_knowledge(snapshot, [" creeper ", "Unknown Mob"])
        self.assertEqual(result["entities"][0]["entityId"], "mc.creeper")
        self.assertEqual(
            result["entities"][0]["relationships"][0]["objectEntityId"],
            "tool.diamond_sword",
        )
        self.assertEqual(
            result["unbound"], [{"entity": "Unknown Mob", "reason": "unknown-entity"}]
        )

    def test_build_patch_is_candidate_only_and_deterministic(self):
        samples = hold_forward()
        samples[1]["observation"]["entities"] = ["Creeper"]
        samples[1]["observation"]["sensors"] = [
            {
                "factId": "vital.health_ratio",
                "kind": "bar_gauge",
                "roiKey": "hud.hearts",
            }
        ]
        trace = make_trace(samples)
        knowledge = {
            "entities": [
                {"entityId": "mc.creeper", "displayName": "Creeper", "kind": "enemy"}
            ],
            "relationships": [
                {
                    "subjectEntityId": "mc.creeper",
                    "typeId": "effective_against",
                    "objectEntityId": "tool.diamond_sword",
                }
            ],
        }
        patch = build_patch(trace, knowledge)
        self.assertEqual(build_patch(trace, knowledge), patch)
        self.assertEqual(patch["gameId"], "minecraft")
        self.assertEqual(len(patch["candidates"]["bindings"]), 1)
        self.assertEqual(len(patch["candidates"]["sensors"]), 1)
        self.assertEqual(len(patch["knowledge"]["entities"]), 1)
        blob = json.dumps(patch)
        self.assertNotIn('"Verified"', blob)
        self.assertIn("Candidate", blob)

    def test_cli_writes_patch_and_rejects_bad_trace(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            trace_path = root / "trace.json"
            trace_path.write_text(
                json.dumps(make_trace(hold_forward())), encoding="utf-8"
            )
            out_path = root / "nested" / "patch.json"
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                code = main(["--trace", str(trace_path), "--output", str(out_path)])
            self.assertEqual(code, 0)
            payload = json.loads(out_path.read_text(encoding="utf-8"))
            self.assertEqual(payload["candidates"]["bindings"][0]["inputToken"], "W")
            self.assertEqual(json.loads(buf.getvalue())["bindings"], 1)

            bad_path = root / "bad.json"
            bad_path.write_text('{"schemaVersion":99}', encoding="utf-8")
            err = io.StringIO()
            with contextlib.redirect_stderr(err):
                code = main(
                    ["--trace", str(bad_path), "--output", str(root / "bad-out.json")]
                )
            self.assertEqual(code, 2)
            self.assertIn("schemaVersion", err.getvalue())


if __name__ == "__main__":
    unittest.main()
