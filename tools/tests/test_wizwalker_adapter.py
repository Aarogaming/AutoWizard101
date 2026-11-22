"""Offline fake clients only: never import wizwalker, ctypes or pymem."""

import asyncio
import copy
import hashlib
import json
from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import wizwalker_adapter as adapter


def request(operation=None):
    return dict(
        schemaVersion=1,
        runId="a" * 32,
        operation=operation or adapter.VERSION,
        enabled=True,
        networkAllowed=False,
        sourceRoot="unused",
        sourceSha256="b" * 64,
        timeoutSeconds=1,
        target=dict(
            handle=42,
            processId=123,
            startedUtcTicks=1,
            processName="WizardGraphicalClient",
            imagePath="unused",
            imageSha256="c" * 64,
        ),
    )


def combat_request():
    return request(adapter.COMBAT_READ_VERSION)


SAMPLE_HAND = [
    dict(
        name="Fireblade",
        typeName="Charm",
        templateId=1,
        spellId=2,
        accuracy=100,
        treasureCard=False,
        itemCard=False,
    )
]
SAMPLE_MEMBERS = [
    dict(
        name="Wizard",
        isPlayer=True,
        isMonster=False,
        isMinion=False,
        isBoss=False,
        isStunned=False,
        isDead=False,
        templateId=3,
        normalPips=4,
        powerPips=1,
        shadowPips=0,
        health=100,
        maxHealth=100,
        mana=50,
        maxMana=50,
        level=10,
    )
]


class CombatClient:
    def __init__(
        self,
        in_battle=False,
        hand=None,
        members=None,
        fail=False,
        block=False,
        hook_fails=False,
    ):
        self.in_battle, self.hand, self.members = in_battle, hand, members
        self.fail, self.block, self.hook_fails = fail, block, hook_fails
        self.hooked = False
        self.closed = False

    async def hook(self, timeout):
        if self.hook_fails:
            raise OSError("private diagnostic must not escape")
        self.hooked = True

    async def read(self):
        if self.block:
            await asyncio.sleep(100)
        if self.fail:
            raise OSError("private diagnostic must not escape")
        if not self.in_battle:
            return dict(inBattle=False, roundNumber=None, hand=None, members=None)
        return dict(inBattle=True, roundNumber=1, hand=self.hand, members=self.members)

    async def close(self):
        self.closed = True


class Client:
    def __init__(self, value=False, fail=False, fail_close=False, block=False):
        self.value, self.fail, self.fail_close, self.block = (
            value,
            fail,
            fail_close,
            block,
        )
        self.closed = False

    async def loading(self):
        if self.block:
            await asyncio.sleep(100)
        if self.fail:
            raise OSError("private diagnostic must not escape")
        return self.value

    async def close(self):
        self.closed = True
        if self.fail_close:
            raise OSError("disconnect")


class AdapterTests(unittest.IsolatedAsyncioTestCase):
    async def test_real_binding_uses_only_loading_read_and_handle_close(self):
        calls = []

        class Backend:
            process_id = 123

            def __init__(self, hwnd):
                calls.append(("open", hwnd))
                self._pymem = types.SimpleNamespace(
                    close_process=lambda: calls.append("close")
                )

            async def is_loading(self):
                calls.append("loading")
                return True

            async def activate_hooks(self):
                raise AssertionError("Hooks must not be activated")

        with patch.dict(
            sys.modules, {"wizwalker": types.SimpleNamespace(Client=Backend)}
        ):
            result = await adapter.observe(
                request(), adapter.LoadingClient, lambda _: True, lambda: False
            )
        self.assertEqual("observed", result["status"])
        self.assertEqual([("open", 42), "loading", "close"], calls)

    async def run_client(self, client, **kwargs):
        return await adapter.observe(
            request(),
            lambda _: client,
            kwargs.get("identity", lambda _: True),
            kwargs.get("stop", lambda: False),
        )

    async def test_true_and_false_are_observations_not_unknown(self):
        for value in (True, False):
            with self.subTest(value=value):
                client = Client(value)
                result = await self.run_client(client)
                self.assertEqual("observed", result["status"])
                self.assertIs(value, result["loading"])
                self.assertIsNone(result["errorType"])
                self.assertTrue(result["cleanupConfirmed"])
                self.assertTrue(client.closed)
                self.assertGreater(result["observedUtcTicks"], adapter.EPOCH_TICKS)

    async def test_unknown_value_and_failure_do_not_become_false(self):
        for client, expected_error_type in (
            (Client(None), "ValueError"),
            (Client(0), "ValueError"),
            (Client(fail=True), "OSError"),
        ):
            with self.subTest(client=client):
                result = await self.run_client(client)
                self.assertEqual("unavailable", result["status"])
                self.assertIsNone(result["loading"])
                self.assertEqual(expected_error_type, result["errorType"])
                self.assertTrue(client.closed)
                self.assertNotIn("private", json.dumps(result))

    async def test_preflight_rejects_before_prepare_or_open(self):
        def unexpected(*_):
            self.fail("Game dependency reached")

        result = await adapter.observe(
            request(), unexpected, lambda _: False, lambda: False, unexpected
        )
        self.assertEqual("unavailable", result["status"])
        self.assertTrue(result["cleanupConfirmed"])

    async def test_missing_backend_dependency_does_not_open_or_require_recovery(self):
        original = __import__

        def missing(name, *args, **kwargs):
            if name == "wizwalker":
                raise ModuleNotFoundError("private dependency details")
            return original(name, *args, **kwargs)

        with patch.object(adapter, "prepare_source"), patch(
            "builtins.__import__", side_effect=missing
        ):
            result = await adapter.observe(
                request(),
                lambda _: self.fail("opened"),
                lambda _: True,
                lambda: False,
                lambda: adapter.prepare_backend(request(), "unused"),
            )
        self.assertEqual("dependency-unavailable", result["code"])
        self.assertIsNone(result["loading"])
        self.assertTrue(result["cleanupConfirmed"])
        self.assertNotIn("private", json.dumps(result))

    async def test_disabled_and_network_grants_never_open(self):
        for change in (
            {"enabled": False},
            {"networkAllowed": True},
            {"operation": "teleport"},
            {"command": "packet"},
        ):
            with self.subTest(change=change), self.assertRaises(ValueError):
                await adapter.observe(
                    request() | change,
                    lambda _: self.fail("opened"),
                    lambda _: True,
                    lambda: False,
                )

    async def test_replaced_target_after_read_discards_snapshot_and_closes(self):
        calls = 0

        def identity(_):
            nonlocal calls
            calls += 1
            return calls <= 3

        result = await self.run_client(Client(), identity=identity)
        self.assertEqual("unavailable", result["status"])
        self.assertIsNone(result["loading"])
        self.assertTrue(result["cleanupConfirmed"])

    async def test_stop_before_open_does_not_prepare(self):
        result = await adapter.observe(
            request(),
            lambda _: self.fail("opened"),
            lambda _: True,
            lambda: True,
            lambda: self.fail("prepared"),
        )
        self.assertEqual("cancelled", result["status"])
        self.assertTrue(result["cleanupConfirmed"])

    async def test_stop_during_read_waits_for_disconnect(self):
        client = Client(block=True)
        stops = 0

        def stop():
            nonlocal stops
            stops += 1
            return stops >= 4

        result = await self.run_client(client, stop=stop)
        self.assertEqual("cancelled", result["status"])
        self.assertTrue(client.closed)

    async def test_timeout_disconnects_and_has_no_observation(self):
        client = Client(block=True)
        result = await self.run_client(client)
        self.assertEqual("timeout", result["code"])
        self.assertIsNone(result["loading"])
        self.assertTrue(client.closed)

    async def test_partial_construction_never_claims_disconnect(self):
        def failed(_):
            raise OSError("partly opened")

        result = await adapter.observe(request(), failed, lambda _: True, lambda: False)
        self.assertFalse(result["cleanupConfirmed"])
        self.assertEqual("unavailable", result["status"])

    async def test_failed_disconnect_requires_recovery(self):
        result = await self.run_client(Client(fail_close=True))
        self.assertFalse(result["cleanupConfirmed"])
        self.assertEqual("cleanup_failed", result["status"])
        self.assertEqual("OSError", result["errorType"])
        self.assertIsNone(result["loading"])

    async def test_tests_use_no_real_backend_imports(self):
        original = __import__

        def guarded(name, *args, **kwargs):
            if name.split(".")[0] in {"wizwalker", "pymem", "ctypes"}:
                self.fail("Offline test imported game access")
            return original(name, *args, **kwargs)

        with patch("builtins.__import__", side_effect=guarded):
            self.assertEqual("observed", (await self.run_client(Client()))["status"])


class CombatReadAdapterTests(unittest.IsolatedAsyncioTestCase):
    async def run_combat(self, client, **kwargs):
        return await adapter.observe_combat(
            combat_request(),
            lambda _: client,
            kwargs.get("identity", lambda _: True),
            kwargs.get("stop", lambda: False),
        )

    async def test_real_binding_only_hooks_root_window_and_duel_then_closes(self):
        calls = []

        class Backend:
            process_id = 123

            def __init__(self, hwnd):
                calls.append(("open", hwnd))
                self._pymem = types.SimpleNamespace(
                    close_process=lambda: calls.append("close")
                )
                self.hook_handler = types.SimpleNamespace(
                    activate_root_window_hook=self._activate("root"),
                    activate_duel_hook=self._activate("duel"),
                    deactivate_root_window_hook=self._deactivate("root"),
                    deactivate_duel_hook=self._deactivate("duel"),
                    activate_player_hook=self._forbidden("player"),
                    activate_all_hooks=self._forbidden("all"),
                )

            def _activate(self, name):
                async def go(timeout=None):
                    calls.append(("activate", name))

                return go

            def _deactivate(self, name):
                async def go():
                    calls.append(("deactivate", name))

                return go

            def _forbidden(self, name):
                async def go(*a, **k):
                    raise AssertionError(f"Hook {name} must not be activated")

                return go

            async def in_battle(self):
                calls.append("in_battle")
                return False

        with patch.dict(
            sys.modules,
            {
                "wizwalker": types.SimpleNamespace(Client=Backend),
                "wizwalker.combat": types.SimpleNamespace(
                    CombatHandler=lambda client: types.SimpleNamespace(client=client)
                ),
            },
        ):
            result = await adapter.observe_combat(
                combat_request(),
                adapter.CombatReadClient,
                lambda _: True,
                lambda: False,
            )
        self.assertEqual("observed", result["status"])
        self.assertFalse(result["inBattle"])
        self.assertEqual(
            [
                ("open", 42),
                ("activate", "root"),
                ("activate", "duel"),
                "in_battle",
                ("deactivate", "duel"),
                ("deactivate", "root"),
                "close",
            ],
            calls,
        )

    async def test_not_in_battle_reports_no_hand_or_members(self):
        client = CombatClient(in_battle=False)
        result = await self.run_combat(client)
        self.assertEqual("observed", result["status"])
        self.assertFalse(result["inBattle"])
        self.assertIsNone(result["hand"])
        self.assertIsNone(result["members"])
        self.assertTrue(client.closed)

    async def test_in_battle_reports_hand_and_members(self):
        client = CombatClient(in_battle=True, hand=SAMPLE_HAND, members=SAMPLE_MEMBERS)
        result = await self.run_combat(client)
        self.assertEqual("observed", result["status"])
        self.assertTrue(result["inBattle"])
        self.assertEqual(1, result["roundNumber"])
        self.assertEqual(SAMPLE_HAND, result["hand"])
        self.assertEqual(SAMPLE_MEMBERS, result["members"])
        self.assertIsNone(result["errorType"])
        self.assertGreater(result["observedUtcTicks"], adapter.EPOCH_TICKS)

    async def test_hook_or_read_failure_does_not_escape_as_private_detail(self):
        for client in (
            CombatClient(hook_fails=True),
            CombatClient(in_battle=True, fail=True),
        ):
            with self.subTest(client=client):
                result = await self.run_combat(client)
                self.assertEqual("unavailable", result["status"])
                self.assertEqual("OSError", result["errorType"])
                self.assertIsNone(result["hand"])
                self.assertTrue(client.closed)
                self.assertNotIn("private", json.dumps(result))

    async def test_stop_during_hook_or_read_cancels_and_closes(self):
        client = CombatClient(in_battle=True, block=True)
        stops = 0

        def stop():
            nonlocal stops
            stops += 1
            return stops >= 4

        result = await self.run_combat(client, stop=stop)
        self.assertEqual("cancelled", result["status"])
        self.assertTrue(client.closed)

    async def test_timeout_during_read_disconnects(self):
        client = CombatClient(in_battle=True, block=True)
        result = await self.run_combat(client)
        self.assertEqual("timeout", result["code"])
        self.assertIsNone(result["hand"])
        self.assertTrue(client.closed)

    async def test_failed_close_requires_recovery(self):
        client = CombatClient(in_battle=False)

        async def failing_close():
            raise OSError("disconnect")

        client.close = failing_close
        result = await self.run_combat(client)
        self.assertEqual("cleanup_failed", result["status"])
        self.assertEqual("OSError", result["errorType"])
        self.assertIsNone(result["hand"])

    def test_select_runtime_dispatches_by_operation(self):
        runner, factory = adapter.select_runtime(combat_request())
        self.assertIs(adapter.observe_combat, runner)
        self.assertIs(adapter.CombatReadClient, factory)

        runner, factory = adapter.select_runtime(request())
        self.assertIs(adapter.observe, runner)
        self.assertIs(adapter.LoadingClient, factory)

        sentinel = object()
        _, factory = adapter.select_runtime(combat_request(), sentinel)
        self.assertIs(sentinel, factory)


class ContractTests(unittest.TestCase):
    def test_error_type_is_the_class_name_only_never_the_message(self):
        class Fake(Exception):
            pass

        error = Fake("contains a raw address 0x7ffcafefeed and a path C:\\private\\x")
        self.assertEqual("Fake", adapter.error_type(error))
        self.assertEqual("ValueError", adapter.error_type(ValueError("private detail")))

    def test_invalid_identity_and_budgets(self):
        for key, value in [
            ("handle", 0),
            ("processId", True),
            ("startedUtcTicks", -1),
            ("processName", "another-game"),
        ]:
            candidate = request()
            candidate["target"][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                adapter.validate_request(candidate)
        for value in (0, 9, True):
            with self.assertRaises(ValueError):
                adapter.validate_request(request() | {"timeoutSeconds": value})

    def test_source_pin_matches_review_and_native_constant(self):
        root = Path(__file__).resolve().parents[2]
        review = json.loads(
            (root / "tools/fixtures/wizwalker_review.json").read_text(encoding="utf-8")
        )
        self.assertEqual(
            review["sourceSha256"], adapter.source_digest(root / review["sourceRoot"])
        )
        native = (
            root / "ProjectMaelstrom/ProjectMaelstrom/Utilities/WizwalkerOperation.cs"
        ).read_text(encoding="utf-8")
        self.assertIn(review["sourceSha256"], native)
        worker_hash = hashlib.sha256(
            (root / "tools/wizwalker_adapter.py").read_bytes()
        ).hexdigest()
        self.assertIn(worker_hash, native)

    def test_source_change_detected_and_bytecode_not_copied(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            source = root / "original"
            source.mkdir()
            (source / "__init__.py").write_text("# inert fixture", encoding="utf-8")
            (source / "junk.pyc").write_bytes(b"not trusted")
            image = root / "client.exe"
            image.write_bytes(b"inert image")
            candidate = copy.deepcopy(request())
            candidate.update(
                sourceRoot=str(source), sourceSha256=adapter.source_digest(source)
            )
            candidate["target"].update(
                imagePath=str(image),
                imageSha256=hashlib.sha256(image.read_bytes()).hexdigest(),
            )
            before = list(sys.path)
            bytecode = sys.dont_write_bytecode
            try:
                adapter.prepare_source(candidate, root / "run")
                self.assertFalse((root / "run/source/wizwalker/junk.pyc").exists())
                (source / "__init__.py").write_text("# changed", encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "source changed"):
                    adapter.prepare_source(candidate, root / "second")
            finally:
                sys.path[:] = before
                sys.dont_write_bytecode = bytecode


if __name__ == "__main__":
    unittest.main()
