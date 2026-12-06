"""Wizard profile offline tests (validate + create via main, vs WizardProfileStore bounds)."""

from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
import io
import json
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from wizard_profile import main, validate


def run(argv):
    import unittest.mock

    with unittest.mock.patch.object(sys, "argv", ["wizard_profile"] + argv):
        out = io.StringIO()
        with redirect_stdout(out), redirect_stderr(io.StringIO()):
            code = main()
    return code, out.getvalue()


class ValidateTests(unittest.TestCase):
    def test_valid_profile(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "p.json"
            p.write_text(
                json.dumps(
                    {
                        "SchemaVersion": 1,
                        "Id": "a" * 32,
                        "Name": "Mae",
                        "School": "Fire",
                        "LastKnownLevel": 7,
                    }
                )
            )
            self.assertIsNone(validate(json.loads(p.read_text())))

    def test_rejects_unknown_school(self):
        self.assertIsNotNone(
            validate(
                {
                    "SchemaVersion": 1,
                    "Id": "a" * 32,
                    "Name": "M",
                    "School": "Plasma",
                    "LastKnownLevel": 1,
                }
            )
        )

    def test_rejects_out_of_range_level(self):
        self.assertIsNotNone(
            validate(
                {
                    "SchemaVersion": 1,
                    "Id": "a" * 32,
                    "Name": "M",
                    "School": "Fire",
                    "LastKnownLevel": 0,
                }
            )
        )


class CreateTests(unittest.TestCase):
    def test_create_prints_valid_profile(self):
        code, out = run(["create", "Mae", "Fire", "7"])
        self.assertEqual(code, 0)
        profile = json.loads(out)
        self.assertIsNone(validate(profile))
        self.assertEqual(
            (profile["Name"], profile["School"], profile["LastKnownLevel"]),
            ("Mae", "Fire", 7),
        )
        self.assertTrue(profile["Id"] and len(profile["Id"]) == 32)

    def test_create_bad_school_exits_2(self):
        code, _ = run(["create", "M", "Plasma", "1"])
        self.assertEqual(code, 2)

    def test_create_writes_out_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            out_path = Path(tmp) / "w.json"
            code, out = run(["create", "Mae", "Ice", "3", "--out", str(out_path)])
            self.assertEqual(code, 0)
            self.assertEqual(out.strip(), str(out_path))
            self.assertIsNone(validate(json.loads(out_path.read_text())))


if __name__ == "__main__":
    unittest.main()
