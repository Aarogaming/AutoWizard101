"""Persistent UI-tree session worker. UNREVIEWED: needs owner review before any live use.

The reviewed single-shot worker (w101_ui_tree.py) attaches, installs the root-window hook, observes,
restores the hook and exits on every read; the saved runs show about 2.1 s per read, most of it that
setup and teardown. This worker keeps ONE attached client for a session and serves many reads over
stdin/stdout, reusing the reviewed `validate_request` and `observe` unchanged. Only the hook lifetime
changes: it is installed on the first read and restored once, when the session ends.

Honesty contract: a read inside a session reports `hookRestored: false`, `sessionHookHeld: true` and
`cleanupConfirmed: false`, because the hook is still installed; only the final `closed` line reports
whether it was restored. Callers that require a confirmed cleanup per read must not use a session.

Protocol (one JSON object per line, at most 32 KiB):
  parent -> {"op":"open","sessionVersion":"w101-ui-session-v1","idleSeconds":N,"request":{<template>}}
  worker -> {"op":"ready","sessionId":...}
  parent -> {"op":"observe","request":{<a reviewed w101-ui-tree-v1 request>}}
  worker -> {"op":"event","runId":...,"value":{...}} ... {"op":"result","runId":...,"result":{...}}
  parent -> {"op":"close"}            (also: stdin closed, idle timeout, stop file, session limits)
  worker -> {"op":"closed","reason":...,"hookRestored":bool,"reads":N}

Every read must match the session template's target, source digest and context flags. Pose and
resource contexts are refused (pose hooks are supervised-only; the resource stage swaps hooks).
"""

from __future__ import annotations

import argparse
import asyncio
import json
from pathlib import Path
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import w101_ui_tree as tree  # noqa: E402

SESSION_VERSION = "w101-ui-session-v1"
MAX_LINE = 32768
MAX_IDLE_SECONDS = 120
MAX_SESSION_SECONDS = 3600
MAX_READS = 10000
SHUTDOWN_SECONDS = 3
FIXED_FIELDS = (
    "target",
    "sourceRoot",
    "sourceSha256",
    "includeQuestContext",
    "includeCombatContext",
    "includeDanceEntryContext",
)
REFUSED_CONTEXTS = ("includePoseContext", "includeResourceContext")


class SessionClient:
    """One reviewed UiClient held open across reads. `observe` closes its client after every read;
    here that close only ends the read, and `shutdown` restores the hook."""

    _own = ("_inner", "opened", "reads", "failed", "restore_failed")

    def __init__(self, inner):
        object.__setattr__(self, "_inner", inner)
        object.__setattr__(self, "opened", False)
        object.__setattr__(self, "reads", 0)
        object.__setattr__(self, "failed", False)
        object.__setattr__(self, "restore_failed", False)

    def __getattr__(self, name):
        return getattr(self._inner, name)

    def __setattr__(self, name, value):
        if name in self._own:
            object.__setattr__(self, name, value)
        else:
            setattr(self._inner, name, value)

    async def open(self):
        if self.failed:
            raise ValueError("Session client already failed")
        if not self.opened:
            try:
                await self._inner.open()
            except BaseException:
                # The reviewed scope marks itself touched before writing, so a failed open may
                # leave partial hook bytes: restore them now, exactly as a single-shot read does.
                object.__setattr__(self, "failed", True)
                try:
                    await asyncio.wait_for(self._inner.close(), SHUTDOWN_SECONDS)
                except BaseException:
                    object.__setattr__(self, "restore_failed", True)
                raise
            object.__setattr__(self, "opened", True)
        object.__setattr__(self, "reads", self.reads + 1)

    async def close(self):
        return None

    async def shutdown(self):
        if self.opened:
            object.__setattr__(self, "opened", False)
            await self._inner.close()


def validate_opening(opening):
    if not isinstance(opening, dict) or opening.get("op") != "open":
        raise ValueError("Session must start with an open request")
    if opening.get("sessionVersion") != SESSION_VERSION:
        raise ValueError("Unsupported session version")
    idle = opening.get("idleSeconds")
    if type(idle) is not int or not 1 <= idle <= MAX_IDLE_SECONDS:
        raise ValueError("Bound the idle timeout to 1 through 120 seconds")
    template = tree.validate_request(opening.get("request"))
    if any(template.get(name) for name in REFUSED_CONTEXTS):
        raise ValueError("Pose and resource contexts are not available in a session")
    return template, idle


class Session:
    def __init__(self, opening, factory, identity, stop, write, prepare):
        self.template, self.idle_seconds = validate_opening(opening)
        self.factory, self.identity, self.stop = factory, identity, stop
        self.write, self.prepare = write, prepare
        self.client = None
        self.started = time.monotonic()
        self.closed = None

    def refusal(self, request):
        if any(request.get(name) for name in REFUSED_CONTEXTS):
            return "context-refused-in-session"
        for name in FIXED_FIELDS:
            if request.get(name, False) != self.template.get(name, False):
                return "request-does-not-match-session"
        return None

    async def observe(self, request):
        run_id = request.get("runId") if isinstance(request, dict) else None
        try:
            tree.validate_request(request)
        except (ValueError, TypeError, KeyError):
            await self.write(dict(op="error", runId=run_id, code="invalid-request"))
            return
        refused = self.refusal(request)
        if refused:
            await self.write(dict(op="error", runId=run_id, code=refused))
            return
        if self.client is None:
            self.prepare()
            self.client = SessionClient(self.factory(self.template["target"]))

        written = 0

        async def emit(value):
            nonlocal written
            line = dict(op="event", runId=run_id, value=value)
            written += len(json.dumps(line, allow_nan=False))
            if written > tree.MAX_TRACE_BYTES:
                raise ValueError("Trace budget exceeded")
            await self.write(line)

        result = await tree.observe(
            request,
            lambda _: self.client,
            self.identity,
            self.stop,
            emit,
            prepare=lambda: None,
        )
        client = self.client
        held = client.opened
        if client.failed:
            # The attach failed and was undone; a later read starts from a fresh client.
            self.client = None
        restored = not client.restore_failed and result.get("cleanupConfirmed", False)
        result.update(
            hookRestored=False if held else restored,
            sessionHookHeld=held,
            cleanupConfirmed=False if held else restored,
            sessionReads=client.reads,
        )
        if client.restore_failed:
            result.update(status="cleanup_failed", code="ui-restoration-unconfirmed")
        await self.write(dict(op="result", runId=run_id, result=result))

    async def shutdown(self, reason):
        if self.closed is not None:
            return self.closed
        restored = True
        reads = 0
        if self.client is not None:
            reads = self.client.reads
            try:
                await asyncio.wait_for(self.client.shutdown(), SHUTDOWN_SECONDS)
            except BaseException:
                restored = False
        self.closed = dict(
            op="closed", reason=reason, hookRestored=restored, reads=reads
        )
        try:
            await self.write(self.closed)
        except Exception:
            pass  # the parent may be gone; the restore above has already run
        return self.closed


def start_reader(stream, loop, queue):
    """Reads lines on a dedicated thread (the reviewed reader keeps a one-thread executor busy)."""

    def run():
        while True:
            raw = stream.readline(MAX_LINE + 1)
            if not raw or len(raw) > MAX_LINE:
                loop.call_soon_threadsafe(queue.put_nowait, None)
                return
            loop.call_soon_threadsafe(queue.put_nowait, raw)

    threading.Thread(target=run, name="session-stdin", daemon=True).start()


async def serve(session, queue):
    """Serves requests until close, stdin end, idle timeout, stop file or a session limit."""
    reads = 0
    while True:
        if session.stop():
            return await session.shutdown("stop-requested")
        if (
            time.monotonic() - session.started > MAX_SESSION_SECONDS
            or reads >= MAX_READS
        ):
            return await session.shutdown("session-limit")
        try:
            raw = await asyncio.wait_for(queue.get(), session.idle_seconds)
        except asyncio.TimeoutError:
            return await session.shutdown("idle-timeout")
        if raw is None:
            return await session.shutdown("parent-gone")
        try:
            message = json.loads(raw)
        except ValueError:
            return await session.shutdown("malformed-message")
        op = message.get("op") if isinstance(message, dict) else None
        if op == "close":
            return await session.shutdown("closed")
        if op != "observe":
            return await session.shutdown("unknown-message")
        reads += 1
        await session.observe(message.get("request"))
        if session.client is not None and not session.identity(
            session.template["target"]
        ):
            return await session.shutdown("target-changed")


def run_session(stdin, stdout, factory, identity, stop, prepare):
    """Runs one session over binary stdin / text stdout; returns the closing record."""
    lock = threading.Lock()

    async def write(value):
        line = json.dumps(value, allow_nan=False) + "\n"
        with lock:
            stdout.write(line)
            stdout.flush()

    async def main():
        from concurrent.futures import ThreadPoolExecutor

        asyncio.get_running_loop().set_default_executor(
            ThreadPoolExecutor(max_workers=1)
        )
        raw = stdin.readline(MAX_LINE + 1)
        if len(raw) > MAX_LINE:
            raise ValueError("Request exceeds budget")
        session = Session(json.loads(raw), factory, identity, stop, write, prepare)
        await write(dict(op="ready", sessionVersion=SESSION_VERSION))
        queue = asyncio.Queue()
        start_reader(stdin, asyncio.get_running_loop(), queue)
        try:
            return await serve(session, queue)
        except BaseException:
            # Any failure (a broken stdout, an interrupt) still restores the hook first.
            await session.shutdown("worker-error")
            raise

    return asyncio.run(main())


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--directory", required=True)
    directory = Path(parser.parse_args().directory).resolve()
    holder = {}

    def factory(target):
        template = holder["template"]
        return tree.UiClient(
            target,
            template.get("includeQuestContext", False),
            template.get("includeCombatContext", False),
            False,
            template.get("includeDanceEntryContext", False),
        )

    class Stdin:
        """Captures the template from the opening line for the factory."""

        def __init__(self, stream):
            self.stream, self.first = stream, True

        def readline(self, limit):
            raw = self.stream.readline(limit)
            if self.first:
                self.first = False
                opening = json.loads(raw) if raw else {}
                holder["template"] = (
                    opening.get("request", {}) if isinstance(opening, dict) else {}
                )
            return raw

    run_session(
        Stdin(sys.stdin.buffer),
        sys.stdout,
        factory,
        tree.common.current_target,
        lambda: (directory / "stop.request").exists(),
        lambda: tree.common.prepare_backend(holder["template"], directory),
    )


if __name__ == "__main__":
    main()
