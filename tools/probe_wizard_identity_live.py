#!/usr/bin/env python
"""probe_wizard_identity_live.py — read-only client identity probe, no UI/Capture.

Reads the running W101 client's module base, size and SHA-256 with minimal process
rights, then checks whether w101_identity.py has a reviewed profile for that build.
Optionally (--with-identity) uses the reviewed wizwalker hook only to obtain the
current stats base and calls read_identity(); no UI tree, window capture or input.

Requires the deimos env (pymem + wizwalker). Usage:
  .local/envs/deimos/Scripts/python.exe tools/probe_wizard_identity_live.py --pid 66616
"""
from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import w101_identity  # noqa: E402


def probe(pid: int, with_identity: bool = False) -> dict:
    import pymem
    from pymem.process import module_from_name

    pm = pymem.Pymem(pid)
    module = module_from_name(pm.process_handle, "WizardGraphicalClient.exe")
    base, size = module.lpBaseOfDll, module.SizeOfImage
    digest = hashlib.sha256(pm.read_bytes(base, size)).hexdigest()
    result = {
        "pid": pid,
        "base": hex(base),
        "image_size": hex(size),
        "image_sha256": digest,
        "reviewed_profile": w101_identity.supports_image(digest),
        "characterKey": None,
        "reason": None,
    }
    if not result["reviewed_profile"]:
        result["reason"] = "owner-profile-unreviewed"
        return result
    if not with_identity:
        return result
    # Reviewed hook path: stats base only, then the bounded pure reader. No capture.
    from wizwalker import Client

    client = Client(handle_from_pid(pid))
    import asyncio

    async def read_identity():
        await client.activate_hooks()
        stats = await client.hook_handler.read_current_player_stat_base()
        return await w101_identity.read_identity(
            client.hook_handler.read_bytes, base, size, stats, image_sha256=digest
        )

    identity = asyncio.run(read_identity())
    result.update(
        characterKey=identity.get("characterKey"),
        status=identity.get("status"),
        reason=identity.get("reason"),
        nodesVisited=identity.get("nodesVisited"),
        readCalls=identity.get("readCalls"),
        readBytes=identity.get("readBytes"),
    )
    return result


def handle_from_pid(pid: int) -> int:
    """Best-effort main-window handle for the process, via ctypes EnumWindows."""
    from ctypes import WINFUNCTYPE, wintypes
    import ctypes

    found = []

    @WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def callback(hwnd, _):
        process_id = wintypes.DWORD()
        ctypes.windll.user32.GetWindowThreadProcessId(hwnd, ctypes.byref(process_id))
        if process_id.value == pid and ctypes.windll.user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    ctypes.windll.user32.EnumWindows(callback, 0)
    if not found:
        raise RuntimeError("No visible window for PID %d" % pid)
    return found[0]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pid", type=int, required=True)
    ap.add_argument("--with-identity", action="store_true")
    args = ap.parse_args()
    result = probe(args.pid, args.with_identity)
    print(json.dumps(result, indent=2))
    return 0 if result.get("status") == "observed" or not args.with_identity else 1


if __name__ == "__main__":
    raise SystemExit(main())
