"""Arrival prompt vocabulary tests: exact match, build gate, fail-closed ambiguity."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from arrival_prompt_registry import (
    ArrivalPromptRegistry,
    PromptDefinition,
)  # noqa: E402

BUILD = "a" * 64
OTHER = "b" * 64


def prompt(
    pid="dance-game", text="Dance Game", build=BUILD, zone="WizardCity/WC_PET_Park"
):
    return PromptDefinition(pid, "wizard101", text, build, zone, ("Dance Challenge",))


class ArrivalPromptRegistryTests(unittest.TestCase):
    def test_exact_match_trims_and_casefolds(self):
        registry = ArrivalPromptRegistry("wizard101", (prompt(),))
        result = registry.resolve("  dance game  ", BUILD)
        self.assertTrue(result["resolved"])
        self.assertEqual(result["promptId"], "dance-game")
        self.assertEqual(result["text"], "Dance Game")
        self.assertEqual(
            registry.resolve("Dance Challenge", BUILD)["promptId"], "dance-game"
        )

    def test_wrong_text_or_build_fails_closed(self):
        registry = ArrivalPromptRegistry("wizard101", (prompt(),))
        self.assertEqual(
            registry.resolve("Dance Gaem", BUILD)["reason"],
            "prompt-not-in-build-vocabulary",
        )
        self.assertEqual(
            registry.resolve("Dance Game", OTHER)["reason"],
            "prompt-not-in-build-vocabulary",
        )
        self.assertEqual(
            registry.resolve(None, BUILD)["reason"], "no-prompt-observation"
        )

    def test_ambiguous_prompt_never_picks_one(self):
        registry = ArrivalPromptRegistry(
            "wizard101",
            (prompt(), prompt("dance-alt", "Dance Game", BUILD, "Zone/Other")),
        )
        result = registry.resolve("Dance Game", BUILD)
        self.assertFalse(result["resolved"])
        self.assertEqual(result["reason"], "ambiguous-prompt")

    def test_export_and_invalid_definitions(self):
        exported = ArrivalPromptRegistry("wizard101", (prompt(),)).export()
        self.assertEqual(exported["prompts"][0]["text"], "Dance Game")
        with self.assertRaises(ValueError):
            prompt(build="short").validate()
        with self.assertRaises(ValueError):
            prompt(text="").validate()

    def test_backend_entries_are_candidate_and_build_gated(self):
        from arrival_prompt_registry import world_prompt_entries
        from backend_registry import Registry

        registry = ArrivalPromptRegistry("wizard101", (prompt(),))
        entries = world_prompt_entries(registry, "c" * 64)
        stored = Registry("w101", build_sha256="c" * 64)
        stored.ingest(entries, "arrival_prompt_registry", "c" * 64)
        self.assertEqual(
            stored.entry("world.prompt.dance-game")["qualification"], "candidate"
        )
        self.assertEqual(stored.get("world.prompt.dance-game")["text"], "Dance Game")


if __name__ == "__main__":
    unittest.main()
