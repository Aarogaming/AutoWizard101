"""Synthetic findings only; no Ghidra project, game access or investigation is run."""

from pathlib import Path
import json
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from w101_build_diff import DiffFinding
from w101_hypothesis_ledger import (
    BROKEN,
    HOLDS,
    INVESTIGATING,
    OPEN,
    Ledger,
    LedgerError,
    load,
    save,
)
from w101_update_hash_pipeline import build_update_hash_report

NEW_HASH = "12fe" * 16
OTHER_HASH = "abcd" * 16


def finding(classification, cls="A", method="M"):
    return DiffFinding(
        classification, cls, method, "1000", "2000", f"{classification} detail"
    )


def function(cls, method, address, body="  return 1;\n"):
    return f"// --- {cls}::{method} @ {address}  sig=undefined8 {method}(void) ---\n\n{body}\n\n"


def ledger_with(*classifications):
    ledger = Ledger()
    ledger.add_findings(
        NEW_HASH, [finding(c, "A", f"M{i}") for i, c in enumerate(classifications)]
    )
    return ledger


class AddFindingsTests(unittest.TestCase):
    def test_matched_functions_never_become_hypotheses(self):
        ledger = Ledger()
        created = ledger.add_findings(NEW_HASH, [finding("matched")])
        self.assertEqual(created, [])
        self.assertEqual(len(ledger), 0)

    def test_changed_removed_and_added_each_become_one_open_hypothesis(self):
        ledger = ledger_with("candidate", "removed", "added")
        self.assertEqual(
            {h.kind for h in ledger.all()}, {"changed", "removed", "added"}
        )
        self.assertTrue(all(h.status == OPEN for h in ledger.all()))

    def test_readding_the_same_finding_keeps_progress(self):
        ledger = ledger_with("candidate")
        item = ledger.all()[0]
        ledger.start_investigation(item.id, "owner: offline review")
        again = ledger.add_findings(NEW_HASH, [finding("candidate", "A", "M0")])
        self.assertEqual(again, [])
        self.assertEqual(item.status, INVESTIGATING)

    def test_same_function_in_a_different_build_is_a_separate_hypothesis(self):
        ledger = ledger_with("candidate")
        ledger.add_findings(OTHER_HASH, [finding("candidate", "A", "M0")])
        self.assertEqual(len(ledger), 2)

    def test_blank_build_hash_is_refused(self):
        with self.assertRaises(LedgerError):
            Ledger().add_findings("", [finding("candidate")])

    def test_feeds_directly_from_the_update_hash_report(self):
        old = function("A", "Stable", "1") + function(
            "A", "Changed", "2", "  return 1;\n"
        )
        new = function("A", "Stable", "9") + function(
            "A", "Changed", "3", "  return 2;\n"
        )
        new += function("A", "Fresh", "4")
        report = build_update_hash_report(NEW_HASH, OTHER_HASH, old, new)
        ledger = Ledger()
        # The pipeline's pending list leaves out "added"; the ledger is fed the full diff.
        from w101_build_diff import diff_builds

        ledger.add_findings(NEW_HASH, diff_builds(old, new))
        self.assertEqual(len(report.pending), 1)
        self.assertEqual({h.subject for h in ledger.all()}, {"A::Changed", "A::Fresh"})


class InvestigationGateTests(unittest.TestCase):
    def test_nothing_is_offered_unless_investigations_are_permitted(self):
        ledger = ledger_with("candidate")
        self.assertEqual(ledger.next_investigations(False), [])
        self.assertEqual(ledger.next_investigations(None), [])  # type: ignore[arg-type]
        self.assertEqual(len(ledger.next_investigations(True)), 1)

    def test_offer_can_be_limited_to_one_build(self):
        ledger = ledger_with("candidate")
        ledger.add_findings(OTHER_HASH, [finding("candidate", "B", "N")])
        offered = ledger.next_investigations(True, build_hash=OTHER_HASH)
        self.assertEqual([h.subject for h in offered], ["B::N"])

    def test_starting_needs_a_recorded_permission(self):
        ledger = ledger_with("candidate")
        item = ledger.all()[0]
        for blank in ("", "   "):
            with self.assertRaises(LedgerError):
                ledger.start_investigation(item.id, blank)
        self.assertEqual(item.status, OPEN)

    def test_only_open_hypotheses_can_be_started(self):
        ledger = ledger_with("candidate")
        item = ledger.all()[0]
        ledger.start_investigation(item.id, "owner")
        with self.assertRaises(LedgerError):
            ledger.start_investigation(item.id, "owner")

    def test_started_hypotheses_are_no_longer_offered(self):
        ledger = ledger_with("candidate")
        ledger.start_investigation(ledger.all()[0].id, "owner")
        self.assertEqual(ledger.next_investigations(True), [])

    def test_unknown_id_is_refused(self):
        with self.assertRaises(LedgerError):
            Ledger().start_investigation("nope", "owner")


class AdversarialResolutionTests(unittest.TestCase):
    def started(self):
        ledger = ledger_with("candidate")
        item = ledger.all()[0]
        ledger.start_investigation(item.id, "owner: offline decompile review")
        return ledger, item

    def test_cannot_confirm_without_a_falsification_attempt(self):
        ledger, item = self.started()
        with self.assertRaises(LedgerError):
            ledger.resolve_holds(item.id, "looks the same to me")
        self.assertEqual(item.status, INVESTIGATING)

    def test_attempt_needs_both_what_would_disprove_it_and_the_result(self):
        ledger, item = self.started()
        with self.assertRaises(LedgerError):
            ledger.record_falsification_attempt(item.id, "", "found nothing")
        with self.assertRaises(LedgerError):
            ledger.record_falsification_attempt(item.id, "a moved field offset", " ")

    def test_attempts_only_while_investigating(self):
        ledger = ledger_with("candidate")
        with self.assertRaises(LedgerError):
            ledger.record_falsification_attempt(ledger.all()[0].id, "x", "y")

    def test_confirm_after_an_attempt_and_evidence(self):
        ledger, item = self.started()
        ledger.record_falsification_attempt(
            item.id, "offset +0x70 moved", "offset still +0x70"
        )
        ledger.resolve_holds(
            item.id, "decompile lines 12-14 identical apart from address"
        )
        self.assertEqual(item.status, HOLDS)

    def test_confirm_needs_evidence_text(self):
        ledger, item = self.started()
        ledger.record_falsification_attempt(item.id, "a", "b")
        with self.assertRaises(LedgerError):
            ledger.resolve_holds(item.id, "  ")

    def test_broken_needs_evidence_but_not_an_attempt(self):
        ledger, item = self.started()
        with self.assertRaises(LedgerError):
            ledger.resolve_broken(item.id, "")
        ledger.resolve_broken(item.id, "vtable slot moved from 0x70 to 0x78")
        self.assertEqual(item.status, BROKEN)

    def test_cannot_resolve_an_open_hypothesis(self):
        ledger = ledger_with("candidate")
        with self.assertRaises(LedgerError):
            ledger.resolve_broken(ledger.all()[0].id, "x")

    def test_a_settled_hypothesis_can_be_reopened_and_must_be_retested(self):
        ledger, item = self.started()
        ledger.record_falsification_attempt(item.id, "a", "b")
        ledger.resolve_holds(item.id, "same")
        ledger.reopen(item.id, "a later trace disagreed")
        self.assertEqual(item.status, OPEN)
        self.assertEqual(item.falsification_attempts, [])
        self.assertTrue(any(h.startswith("reopened:") for h in item.history))
        ledger.start_investigation(item.id, "owner")
        with self.assertRaises(LedgerError):
            ledger.resolve_holds(item.id, "same again")

    def test_only_settled_hypotheses_can_be_reopened(self):
        ledger = ledger_with("candidate")
        with self.assertRaises(LedgerError):
            ledger.reopen(ledger.all()[0].id, "why")
        ledger2, item = self.started()
        ledger2.record_falsification_attempt(item.id, "a", "b")
        ledger2.resolve_holds(item.id, "e")
        with self.assertRaises(LedgerError):
            ledger2.reopen(item.id, " ")


class PromotionBlockerTests(unittest.TestCase):
    def test_a_build_with_no_hypotheses_is_not_clear(self):
        blockers = Ledger().promotion_blockers(NEW_HASH)
        self.assertEqual(len(blockers), 1)
        self.assertIn("no hypotheses recorded", blockers[0])

    def test_open_investigating_and_broken_all_block(self):
        ledger = ledger_with("candidate", "removed", "added")
        first, second, third = ledger.all()
        ledger.start_investigation(second.id, "owner")
        ledger.start_investigation(third.id, "owner")
        ledger.resolve_broken(third.id, "slot moved")
        self.assertEqual(len(ledger.promotion_blockers(NEW_HASH)), 3)
        self.assertEqual(first.status, OPEN)

    def test_clear_only_when_every_hypothesis_holds(self):
        ledger = ledger_with("candidate", "added")
        for item in ledger.all():
            ledger.start_investigation(item.id, "owner")
            ledger.record_falsification_attempt(item.id, "a", "b")
            ledger.resolve_holds(item.id, "e")
        self.assertEqual(ledger.promotion_blockers(NEW_HASH), [])

    def test_another_builds_hypotheses_do_not_count(self):
        ledger = ledger_with("candidate")
        self.assertEqual(len(ledger.promotion_blockers(OTHER_HASH)), 1)
        self.assertIn(
            "no hypotheses recorded", ledger.promotion_blockers(OTHER_HASH)[0]
        )


class PersistenceTests(unittest.TestCase):
    def roundtripped(self):
        ledger = ledger_with("candidate", "removed")
        first = ledger.all()[0]
        ledger.start_investigation(first.id, "owner")
        ledger.record_falsification_attempt(first.id, "a", "b")
        ledger.resolve_holds(first.id, "e")
        return ledger, Ledger.from_json(ledger.to_json())

    def test_json_roundtrip_is_lossless(self):
        original, restored = self.roundtripped()
        self.assertEqual(original.to_json(), restored.to_json())

    def test_save_and_load(self):
        original, _ = self.roundtripped()
        with tempfile.TemporaryDirectory() as directory:
            path = str(Path(directory) / "ledger.json")
            save(original, path)
            self.assertEqual(load(path).to_json(), original.to_json())
            self.assertEqual(
                [p.name for p in Path(directory).iterdir()], ["ledger.json"]
            )

    def test_missing_file_is_an_empty_ledger(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertEqual(len(load(str(Path(directory) / "absent.json"))), 0)

    def test_corrupt_file_raises_instead_of_resetting(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "ledger.json"
            path.write_text("{not json", encoding="utf-8")
            with self.assertRaises(LedgerError):
                load(str(path))
            self.assertEqual(path.read_text(encoding="utf-8"), "{not json")

    def mutated(self, change):
        _, restored = self.roundtripped()
        payload = json.loads(restored.to_json())
        change(payload["hypotheses"])
        return json.dumps(payload)

    def test_hand_edited_file_cannot_claim_a_refused_result(self):
        def holds_without_attempt(items):
            items[1]["status"] = "holds"
            items[1]["evidence"] = ["e"]

        def holds_without_evidence(items):
            items[0]["evidence"] = []

        def investigating_without_permission(items):
            items[1]["status"] = "investigating"
            items[1]["permission"] = ""

        def broken_without_evidence(items):
            items[1]["status"] = "broken"

        for change in (
            holds_without_attempt,
            holds_without_evidence,
            investigating_without_permission,
            broken_without_evidence,
        ):
            with self.subTest(change=change.__name__):
                with self.assertRaises(LedgerError):
                    Ledger.from_json(self.mutated(change))

    def test_tampered_identity_unknown_status_and_version_are_refused(self):
        def tamper_id(items):
            items[0]["id"] = "0" * 12

        def bad_status(items):
            items[0]["status"] = "confirmed"

        for change in (tamper_id, bad_status):
            with self.subTest(change=change.__name__):
                with self.assertRaises(LedgerError):
                    Ledger.from_json(self.mutated(change))
        with self.assertRaises(LedgerError):
            Ledger.from_json(json.dumps({"version": "other", "hypotheses": []}))
        with self.assertRaises(LedgerError):
            Ledger.from_json(
                json.dumps({"version": "w101-hypothesis-ledger-v1", "hypotheses": {}})
            )

    def test_duplicate_ids_are_refused(self):
        _, restored = self.roundtripped()
        payload = json.loads(restored.to_json())
        payload["hypotheses"].append(payload["hypotheses"][0])
        with self.assertRaises(LedgerError):
            Ledger.from_json(json.dumps(payload))


if __name__ == "__main__":
    unittest.main()
