import json
import tempfile
import unittest
from pathlib import Path

from tools.export_vision_training_dataset import export_capture


class ExportVisionTrainingDatasetTests(unittest.TestCase):
    def test_exports_wizard101_and_generic_rpg_captures_with_inputs_and_tags(
        self,
    ) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cap = root / "capture"
            out = root / "dataset"
            cap.mkdir()

            (cap / "ui-observations.jsonl").write_text(
                "\n".join(
                    [
                        json.dumps(
                            {
                                "kind": "tree",
                                "observedUtcTicks": 1000,
                                "loading": False,
                                "states": {
                                    "nativeIdle": True,
                                    "interactionPrompt": False,
                                },
                                "interactionTitle": None,
                            }
                        ),
                        json.dumps(
                            {
                                "kind": "tree",
                                "observedUtcTicks": 2000,
                                "loading": False,
                                "states": {
                                    "nativeIdle": True,
                                    "interactionPrompt": True,
                                },
                                "interactionTitle": "Wooden Chest",
                            }
                        ),
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            (cap / "input-events.json").write_text(
                json.dumps([{"utcTicks": 1500, "key": "X", "action": "press"}]),
                encoding="utf-8",
            )

            manifest = export_capture(cap, out, game="generic-rpg")
            self.assertEqual(manifest["samplesWritten"], 2)
            self.assertEqual(manifest["game"], "generic-rpg")
            self.assertIn("game:generic-rpg", manifest["tagVocabulary"])
            self.assertIn("interaction:Wooden Chest", manifest["tagVocabulary"])

            rows = [
                json.loads(line)
                for line in (out / "dataset.jsonl")
                .read_text(encoding="utf-8")
                .splitlines()
            ]
            self.assertEqual(len(rows), 2)
            self.assertEqual(rows[0]["nextStates"]["interactionPrompt"], True)
            self.assertEqual(rows[1]["inputEvent"]["key"], "X")


if __name__ == "__main__":
    unittest.main()
