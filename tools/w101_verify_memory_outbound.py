"""The outbound half of "--verify-memory": actually read the live GameClient lifecycle
state through the existing read_game_client_lifecycle_state() reader and report whether
it came back usable or rejected. w101_layout_self_check.py only validates that our own
offset table is internally consistent; this is what actually asks a live, attached
process -- the GameClient lifecycle state is the one combat-field-adjacent read that
needs no bound UI control (no card, no participant, no open combat screen), which is why
it is the piece that can run unconditionally on startup, the same way the UI-tree root
hook check can.

Resolving game_client_address itself (finding GameClient in a live process) is a
separate, already-existing concern -- the same root-hook/pointer-resolution machinery
the UI-tree reader already uses -- and is not reinvented here. This takes that address as
a given input, exactly as read_game_client_lifecycle_state() itself already does.
"""

from __future__ import annotations

from dataclasses import dataclass

from w101_combat_reader import _Rejected, read_game_client_lifecycle_state

VERSION = "w101-verify-memory-outbound-v1"


@dataclass(frozen=True)
class MemoryVerificationResult:
    usable: bool
    state_name: str | None
    reason: str | None
    message: str


async def verify_memory_outbound(
    read_bytes, game_client_address
) -> MemoryVerificationResult:
    """Live-read GameClient's lifecycle state and classify the outcome. Never raises for
    an expected rejection (type mismatch, read budget, timeout); only a programmer error
    (wrong argument types) escapes, same discipline as the rest of this reader family.
    """

    try:
        state = await read_game_client_lifecycle_state(read_bytes, game_client_address)
    except _Rejected as error:
        return MemoryVerificationResult(
            usable=False,
            state_name=None,
            reason=str(error),
            message=f"Live GameClient lifecycle read rejected: {error}.",
        )
    return MemoryVerificationResult(
        usable=True,
        state_name=state["stateName"],
        reason=None,
        message=f"Live GameClient lifecycle read succeeded: {state['stateName']}.",
    )
