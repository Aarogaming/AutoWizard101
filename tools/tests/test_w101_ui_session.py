"""Persistent UI-tree session worker: synthetic client only. Never attaches to a real process."""

import io
import json
from pathlib import Path
import sys
import threading
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_ui_session as session  # noqa: E402
import w101_ui_tree as ui  # noqa: E402


def request(run="a", **changes):
    return (
        dict(
            schemaVersion=1,
            runId=run * 32,
            operation=ui.VERSION,
            enabled=True,
            networkAllowed=False,
            uiTreeEnabled=True,
            durationSeconds=1,
            sourceRoot="unused",
            sourceSha256="b" * 64,
            timeoutSeconds=8,
            target=dict(
                handle=42,
                processId=123,
                startedUtcTicks=1,
                processName="WizardGraphicalClient",
                imagePath="unused",
                imageSha256="c" * 64,
            ),
        )
        | changes
    )


def opening(idle=30, **changes):
    return dict(
        op="open",
        sessionVersion=session.SESSION_VERSION,
        idleSeconds=idle,
        request=request(**changes),
    )


class Client:
    def __init__(self, fail_close=False):
        self.opens = self.closes = 0
        self.fail_close = fail_close

    async def open(self):
        self.opens += 1

    async def loading(self):
        return False

    async def tree(self):
        return dict(
            complete=True,
            nodes=[
                dict(
                    index=0,
                    parent=None,
                    name="WorldView",
                    visible=True,
                    enabled=True,
                    text=None,
                )
            ],
            readBytes=96,
        )

    async def close(self):
        self.closes += 1
        if self.fail_close:
            raise OSError("restore failed")


def lines(*messages):
    return io.BytesIO(b"".join(json.dumps(m).encode() + b"\n" for m in messages))


class BlockingStdin:
    """Serves the given lines, then blocks like a parent that stays open but sends nothing."""

    def __init__(self, *messages):
        self.buffer = lines(*messages)
        self.release = threading.Event()

    def readline(self, limit):
        raw = self.buffer.readline(limit)
        if raw:
            return raw
        self.release.wait(10)
        return b""


def run(
    stdin, client, identity=lambda _: True, stop=lambda: False, factory=None, out=None
):
    out = out or io.StringIO()
    closed = session.run_session(
        stdin, out, factory or (lambda _: client), identity, stop, lambda: None
    )
    return closed, [json.loads(line) for line in out.getvalue().splitlines()]


def results(messages):
    return [m["result"] for m in messages if m["op"] == "result"]


class SessionTests(unittest.TestCase):
    def test_three_reads_share_one_hook_and_restore_once(self):
        client = Client()
        closed, out = run(
            lines(
                opening(),
                dict(op="observe", request=request("a")),
                dict(op="observe", request=request("d")),
                dict(op="observe", request=request("e")),
                dict(op="close"),
            ),
            client,
        )
        self.assertEqual("ready", out[0]["op"])
        reads = results(out)
        self.assertEqual(3, len(reads))
        self.assertEqual([1, 2, 3], [r["sessionReads"] for r in reads])
        for r in reads:
            self.assertEqual("observed", r["status"])
            # The hook is still installed: no read may claim a confirmed cleanup.
            self.assertTrue(r["sessionHookHeld"])
            self.assertFalse(r["hookRestored"])
            self.assertFalse(r["cleanupConfirmed"])
        self.assertEqual((1, 1), (client.opens, client.closes))
        self.assertEqual(
            dict(op="closed", reason="closed", hookRestored=True, reads=3), closed
        )

    def test_parent_going_away_restores_the_hook(self):
        client = Client()
        closed, _ = run(
            lines(opening(), dict(op="observe", request=request("a"))), client
        )
        self.assertEqual(
            ("parent-gone", True), (closed["reason"], closed["hookRestored"])
        )
        self.assertEqual(1, client.closes)

    def test_idle_timeout_ends_the_session_and_restores(self):
        client = Client()
        started = time.monotonic()
        closed, _ = run(
            BlockingStdin(opening(idle=1), dict(op="observe", request=request("a"))),
            client,
        )
        self.assertEqual(
            ("idle-timeout", True), (closed["reason"], closed["hookRestored"])
        )
        self.assertLess(time.monotonic() - started, 6)
        self.assertEqual(1, client.closes)

    def test_reads_must_match_the_session_and_nothing_attaches_for_a_refusal(self):
        client = Client()
        other = request("a")
        other["target"] = dict(other["target"], processId=999)
        closed, out = run(
            lines(
                opening(),
                dict(op="observe", request=other),
                dict(op="observe", request=request("d", includeQuestContext=True)),
                dict(op="observe", request=request("e", includePoseContext=True)),
                dict(op="close"),
            ),
            client,
        )
        codes = [m["code"] for m in out if m["op"] == "error"]
        self.assertEqual(
            [
                "request-does-not-match-session",
                "request-does-not-match-session",
                "context-refused-in-session",
            ],
            codes,
        )
        self.assertEqual((0, 0), (client.opens, client.closes))
        self.assertTrue(closed["hookRestored"])

    def test_pose_and_resource_sessions_are_refused_at_open(self):
        for flag in ("includePoseContext", "includeResourceContext"):
            with self.subTest(flag=flag), self.assertRaises(ValueError):
                session.validate_opening(opening(**{flag: True}))
        with self.assertRaises(ValueError):
            session.validate_opening(opening(idle=0))
        with self.assertRaises(ValueError):
            session.validate_opening(dict(opening(), sessionVersion="other"))

    def test_stop_file_ends_the_session_after_the_current_read(self):
        client = Client()
        reads = []

        def stop():
            return len(reads) >= 1

        class Counting(Client):
            async def open(inner):
                reads.append(1)
                await Client.open(inner)

        counting = Counting()
        closed, out = run(
            lines(
                opening(),
                dict(op="observe", request=request("a")),
                dict(op="observe", request=request("d")),
            ),
            counting,
            stop=stop,
        )
        self.assertEqual("stop-requested", closed["reason"])
        self.assertTrue(closed["hookRestored"])
        self.assertLessEqual(len(results(out)), 1)

    def test_target_change_ends_the_session(self):
        client = Client()
        seen = []

        def identity(_):
            seen.append(1)
            return len(seen) <= 2

        closed, _ = run(
            lines(
                opening(),
                dict(op="observe", request=request("a")),
                dict(op="observe", request=request("d")),
            ),
            client,
            identity=identity,
        )
        self.assertEqual("target-changed", closed["reason"])
        self.assertEqual(1, client.closes)

    def test_a_failed_restore_is_reported_not_hidden(self):
        client = Client(fail_close=True)
        closed, _ = run(
            lines(
                opening(), dict(op="observe", request=request("a")), dict(op="close")
            ),
            client,
        )
        self.assertFalse(closed["hookRestored"])

    def test_unknown_or_malformed_messages_end_the_session_safely(self):
        for bad in (dict(op="write-memory"), "not an object"):
            with self.subTest(bad=bad):
                client = Client()
                closed, _ = run(
                    lines(opening(), dict(op="observe", request=request("a")), bad),
                    client,
                )
                self.assertEqual("unknown-message", closed["reason"])
                self.assertTrue(closed["hookRestored"])


class PartialOpen(Client):
    """Writes part of the hook, then fails: the reviewed scope must still be restored."""

    def __init__(self, fail_close=False):
        super().__init__(fail_close)
        self.touched = False

    async def open(self):
        self.opens += 1
        self.touched = True
        raise OSError("hook setup failed half way")

    async def close(self):
        await super().close()
        self.touched = False


class BrokenOut(io.StringIO):
    """A parent that disappears: stdout fails after the ready line."""

    def __init__(self):
        super().__init__()
        self.lines = 0

    def write(self, value):
        self.lines += 1
        if self.lines > 2:
            raise BrokenPipeError("parent gone")
        return super().write(value)


class ReviewFindingTests(unittest.TestCase):
    def test_a_failed_attach_restores_its_partial_hook_immediately(self):
        made = []

        def factory(_):
            made.append(PartialOpen())
            return made[-1]

        closed, out = run(
            lines(
                opening(),
                dict(op="observe", request=request("a")),
                dict(op="observe", request=request("d")),
                dict(op="close"),
            ),
            None,
            factory=factory,
        )
        self.assertEqual(
            2, len(made)
        )  # each failed attach starts a fresh client next time
        for client in made:
            self.assertEqual(1, client.closes)
            self.assertFalse(client.touched)
        for r in results(out):
            self.assertNotEqual("observed", r["status"])
            self.assertFalse(r["sessionHookHeld"])
            self.assertTrue(r["cleanupConfirmed"])
        self.assertTrue(closed["hookRestored"])

    def test_a_failed_restore_after_a_failed_attach_is_reported(self):
        closed, out = run(
            lines(
                opening(), dict(op="observe", request=request("a")), dict(op="close")
            ),
            PartialOpen(fail_close=True),
        )
        r = results(out)[0]
        self.assertEqual("cleanup_failed", r["status"])
        self.assertFalse(r["cleanupConfirmed"])
        self.assertFalse(r["hookRestored"])

    def test_a_broken_stdout_still_restores_the_hook(self):
        client = Client()
        with self.assertRaises(BrokenPipeError):
            run(
                lines(opening(), dict(op="observe", request=request("a"))),
                client,
                out=BrokenOut(),
            )
        self.assertEqual((1, 1), (client.opens, client.closes))

    def test_idle_limit_is_two_minutes(self):
        session.validate_opening(opening(idle=120))
        with self.assertRaises(ValueError):
            session.validate_opening(opening(idle=121))

    def test_trace_output_is_bounded_per_read(self):
        client = Client()
        original = ui.MAX_TRACE_BYTES
        ui.MAX_TRACE_BYTES = 10
        try:
            closed, out = run(
                lines(
                    opening(),
                    dict(op="observe", request=request("a")),
                    dict(op="close"),
                ),
                client,
            )
        finally:
            ui.MAX_TRACE_BYTES = original
        self.assertNotEqual("observed", results(out)[0]["status"])
        self.assertTrue(closed["hookRestored"])


if __name__ == "__main__":
    unittest.main()
