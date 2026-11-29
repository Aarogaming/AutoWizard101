"""Bounded combat fields from explicitly supplied, already-rooted UI controls.

This module has no process access, hooks, input, discovery, or live layout
qualification. The owner supplies an async read_bytes(address, count), vetted
control addresses, privacy/ancestry filtering, target lifetime and a hard worker
deadline. Every result remains source-layout-only until independently qualified.
No pointer is included in the returned JSON-compatible observation.
"""

from __future__ import annotations

import asyncio
from dataclasses import dataclass
import struct
import time

VERSION = "w101-combat-fields-v1"
MAX_BYTES = 65536
MAX_READS = 768
MAX_CARDS = 16
MAX_PARTICIPANTS = 8
MAX_EFFECTS = 8
MAX_STRING = 128
MAX_SECONDS = 2.0


@dataclass(frozen=True)
class ControlBinding:
    """Internal-only root traversal binding. Never serialize this object."""

    index: int
    address: int
    kind: str  # card or participant; provided by the owning tree's allowlist
    displayed_health: str | None = None  # Exact visible HUD child, if unambiguous.


@dataclass(frozen=True)
class _Layout:
    spell_pointer: int
    grayed: int
    checked: int | None
    participant_pointer: int
    spell_id: int
    treasure: int
    template_type: int
    health: int
    pip_pointer: bool


# Definitions are deliberately separate. Never probe several offsets until one
# looks plausible. An image pin for the root hook does not qualify these fields.
_LAYOUTS = {
    "archived-wizwalker": _Layout(952, 1024, None, 1656, 272, 265, 312, 236, False),
    "deimos-development-df2283f": _Layout(
        1104, 1208, 1028, 1888, 204, 197, 352, 244, True
    ),
    # DRAFT for client 12fe6958 (owner-accepted, NOT reviewed). Static decompile evidence only:
    # CombatantDataControl and the shared control base grew by 8 bytes, so the participant pointer
    # moved 0x760 -> 0x768 (seen directly in CombatantDataControl::UpdateHealth). The SpellCheckBox
    # spell pointer 0x450 -> 0x458 and grayed 0x4B8 -> 0x4C0 are inferred from that shared base;
    # checked (0x404) lies where the insertion point is unknown, so it is not read (None).
    # GraphicalSpell / SpellTemplate offsets (spell_id, treasure, template_type) were not in the
    # diff and are carried over unverified; CombatParticipant (health) methods are unchanged.
    # Not live-qualified. Selecting it is a separate, reviewed change to the owning tree.
    "deimos-12fe6958-draft": _Layout(
        0x458, 0x4C0, None, 0x768, 204, 197, 352, 244, True
    ),
}

# Which layouts a known client build may use. A known build with a layout outside its set is
# refused before any read, so old offsets cannot run against a moved layout. Unknown builds keep
# the previous behaviour (the owning tree gates them separately).
_OWNER_ACCEPTED_IMAGE_12FE6958 = (
    "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960"
)
_IMAGE_LAYOUTS = {
    "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114": frozenset(
        {"deimos-development-df2283f"}
    ),
    _OWNER_ACCEPTED_IMAGE_12FE6958: frozenset({"deimos-12fe6958-draft"}),
}
_DRAFT_LAYOUT_IMAGES = {"deimos-12fe6958-draft": _OWNER_ACCEPTED_IMAGE_12FE6958}

# Alternate class names independently observed in a paired run on this image.
# The base-layout field validations still apply, and output stays candidate-only.
_TYPED_VARIANT_IMAGE = (
    "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114"
)
_DIAGNOSTIC_TYPES = {
    "CombatParticipant": {b"ClientCombatParticipant": "ClientCombatParticipant"},
    "SpellTemplate": {b"TieredSpellTemplate": "TieredSpellTemplate"},
    "Duel": {b"ClientDuel": "ClientDuel"},
}

# Grounded in GameClient.cpp (missed-classes-decompiled.c):
# Explicit lifecycle state at GameClient + 0x215B0. Emote jump, chat, and
# input dispatch are strictly rejected unless state is 0x6 (in-zone).
# Receipt of MSG_Disconnect_Afk sets state to 0xc (afk-disconnected).
GAME_CLIENT_STATE_OFFSET = 0x215B0
GAME_CLIENT_STATES = {
    0: "select",
    1: "login",
    2: "character-select",
    3: "loading",
    4: "reconnecting",
    5: "zone-transition",
    6: "in-zone",
    11: "not-admitted",
    12: "afk-disconnected",
}

# Grounded in WizardGraphicalClient::HandleCombatPhase (0x141399d50) and
# WizardAutobotManager::CombatPhase (0x14227d4b0).
# Autobot hooks NewPhase == 0x02 to trigger BeginBattle.
COMBAT_PHASE_STARTING = 0
COMBAT_PHASE_PRE_PLANNING = 1
COMBAT_PHASE_PLANNING = 2
COMBAT_PHASE_PRE_EXECUTION = 3
COMBAT_PHASE_EXECUTION = 4
COMBAT_PHASE_RESOLUTION = 5
COMBAT_PHASE_VICTORY = 6
COMBAT_PHASE_ENDING = 7

COMBAT_PHASES = {
    COMBAT_PHASE_STARTING: "starting",
    COMBAT_PHASE_PRE_PLANNING: "pre-planning",
    COMBAT_PHASE_PLANNING: "planning",
    COMBAT_PHASE_PRE_EXECUTION: "pre-execution",
    COMBAT_PHASE_EXECUTION: "execution",
    COMBAT_PHASE_RESOLUTION: "resolution",
    COMBAT_PHASE_VICTORY: "victory",
    COMBAT_PHASE_ENDING: "ended",
}


def is_planning_phase(phase_code: int) -> bool:
    """Return True if the phase is active turn planning (kPhase_Planning == 2)."""
    return phase_code == COMBAT_PHASE_PLANNING


class _Rejected(Exception):
    """Fixed reason code only; external exception text may contain addresses."""

    expected_type: str | None = None
    observed_type: str | None = None


def _address(value, alignment=1):
    if (
        type(value) is not int
        or not 65536 <= value < 0x7FFFFFFFFFFF
        or value % alignment
    ):
        raise _Rejected("invalid-pointer")
    return value


def _flag(value):
    if value not in (0, 1):
        raise _Rejected("invalid-boolean")
    return bool(value)


class _Reader:
    def __init__(self, read, layout, reviewed_variants):
        self.read = read
        self.layout = layout
        self.reviewed_variants = reviewed_variants
        self.bytes = 0
        self.calls = 0
        self.deadline = time.monotonic() + MAX_SECONDS
        self.participant_identities = {}

    async def get(self, address, count):
        _address(address)
        if (
            type(count) is not int
            or not 0 < count <= 2048
            or address + count > 0x7FFFFFFFFFFF
            or self.bytes + count > MAX_BYTES
            or self.calls >= MAX_READS
        ):
            raise _Rejected("read-budget")
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            raise _Rejected("read-timeout")
        self.bytes += count
        self.calls += 1
        try:
            data = await asyncio.wait_for(
                self.read(address, count), min(0.25, remaining)
            )
        except asyncio.TimeoutError:
            raise _Rejected("read-timeout") from None
        except Exception:
            raise _Rejected("read-failed") from None
        if not isinstance(data, (bytes, bytearray)) or len(data) != count:
            raise _Rejected("short-read")
        return bytes(data)

    async def ptr(self, address):
        return _address(struct.unpack("<Q", await self.get(address, 8))[0], 8)

    async def typed(self, address, expected):
        """Validate the documented PropertyClass type-name stub, not RTTI guesses."""
        try:
            return await self._verify_type(address, expected)
        except _Rejected as error:
            error.expected_type = expected
            raise

    async def _verify_type(self, address, expected):
        vtable = await self.ptr(address)
        function = _address(struct.unpack("<Q", await self.get(vtable, 8))[0])
        prefix = await self.get(function, 5)
        if prefix[0] == 0xE9:
            function = _address(function + 5 + struct.unpack("<i", prefix[1:])[0])
        lea = await self.get(function + 63, 7)
        if lea[:3] != b"\x48\x8d\x0d":
            raise _Rejected("type-instruction")
        name_address = _address(function + 70 + struct.unpack("<i", lea[3:])[0])
        name = await self.get(name_address, 60)
        actual, terminator, _ = name.partition(b"\0")
        if terminator and actual == expected.encode("ascii"):
            return expected
        alternative = (
            _DIAGNOSTIC_TYPES.get(expected, {}).get(actual) if terminator else None
        )
        if alternative and self.reviewed_variants:
            return alternative
        error = _Rejected("type-mismatch")
        error.observed_type = alternative
        raise error

    async def string(self, address):
        header = await self.get(address, 24)
        length = struct.unpack_from("<Q", header, 16)[0]
        if not 0 < length <= MAX_STRING:
            raise _Rejected("string-length")
        raw = (
            header[:length]
            if length < 16
            else await self.get(_address(struct.unpack_from("<Q", header)[0]), length)
        )
        if header != await self.get(address, 24):
            raise _Rejected("changed-string")
        if length >= 16 and raw != await self.get(
            _address(struct.unpack_from("<Q", header)[0]), length
        ):
            raise _Rejected("changed-string")
        try:
            text = raw.decode("utf-8")
        except UnicodeDecodeError:
            raise _Rejected("string-encoding") from None
        if not text.isprintable():
            raise _Rejected("string-characters")
        return text

    async def effects(self, address):
        header = await self.get(address, 16)
        start, end = struct.unpack("<QQ", header)
        if start == end == 0:
            pointers = b""
        else:
            _address(start, 8)
            _address(end, 8)
            size = end - start
            if size < 0 or size % 16 or size > MAX_EFFECTS * 16:
                raise _Rejected("effect-vector")
            pointers = await self.get(start, size) if size else b""
        result, seen = [], set()
        for offset in range(0, len(pointers), 16):
            effect = _address(struct.unpack_from("<Q", pointers, offset)[0], 8)
            if effect in seen:
                raise _Rejected("duplicate-effect")
            seen.add(effect)
            # Variants can contain conditionals/random/nested effects. Reject
            # rather than flattening one into a known base damage effect.
            await self.typed(effect, "SpellEffect")
            data = await self.get(effect + 72, 88)
            effect_type, parameter, disposition, school = struct.unpack_from(
                "<iiiI", data
            )
            target, rounds, per_round = struct.unpack_from("<iii", data, 68)
            if not 0 <= effect_type <= 1024 or not 0 <= target <= 17:
                raise _Rejected("effect-enum")
            if not -10000000 <= parameter <= 10000000 or not 0 <= rounds <= 10000:
                raise _Rejected("effect-range")
            cloaked = _flag(data[85])
            result.append(
                {
                    "effectType": effect_type,
                    "parameter": parameter,
                    "disposition": disposition,
                    "schoolId": school,
                    "target": target,
                    "rounds": rounds,
                    "parameterPerRound": per_round,
                    "cloaked": cloaked,
                }
            )
            if data != await self.get(effect + 72, 88):
                raise _Rejected("changed-effect")
        if header != await self.get(address, 16):
            raise _Rejected("changed-effect-vector")
        if pointers and pointers != await self.get(start, len(pointers)):
            raise _Rejected("changed-effect-vector")
        return result

    async def control_flags(self, address):
        flags = struct.unpack("<I", await self.get(address + 156, 4))[0]
        if not flags & 1:
            raise _Rejected("hidden-control")
        return flags

    async def card(self, binding):
        control = binding.address
        await self.typed(control, "SpellCheckBox")
        flags = await self.control_flags(control)
        spell = await self.ptr(control + self.layout.spell_pointer)
        await self.typed(spell, "GraphicalSpell")
        template = await self.ptr(spell + 120)
        runtime_type = await self.typed(template, "SpellTemplate")
        identity = await self.get(spell + 128, 12)
        template_id, accuracy, school = (
            struct.unpack_from("<I", identity)[0],
            identity[4],
            struct.unpack_from("<I", identity, 8)[0],
        )
        spell_id = await self.get(spell + self.layout.spell_id, 4)
        if not template_id or accuracy > 100:
            raise _Rejected("spell-range")
        enchantment = struct.unpack("<I", await self.get(spell + 80, 4))[0]
        # Current dynamic effects, not template estimates or catalog averages.
        effects = await self.effects(spell + 88)
        name = await self.string(template + 96)
        spell_type = await self.string(template + self.layout.template_type)
        grayed = _flag((await self.get(control + self.layout.grayed, 1))[0])
        checked = (
            _flag((await self.get(control + self.layout.checked, 1))[0])
            if self.layout.checked is not None
            else None
        )
        treasure = _flag((await self.get(spell + self.layout.treasure, 1))[0])
        if (
            spell != await self.ptr(control + self.layout.spell_pointer)
            or template != await self.ptr(spell + 120)
            or identity != await self.get(spell + 128, 12)
            or spell_id != await self.get(spell + self.layout.spell_id, 4)
            or enchantment != struct.unpack("<I", await self.get(spell + 80, 4))[0]
            or treasure != _flag((await self.get(spell + self.layout.treasure, 1))[0])
            or flags != await self.control_flags(control)
            or grayed != _flag((await self.get(control + self.layout.grayed, 1))[0])
            or (
                self.layout.checked is not None
                and checked
                != _flag((await self.get(control + self.layout.checked, 1))[0])
            )
        ):
            raise _Rejected("changed-card")
        return {
            "controlIndex": binding.index,
            "templateId": template_id,
            "spellId": struct.unpack("<I", spell_id)[0],
            "templateName": name,
            "runtimeType": runtime_type,
            "spellType": spell_type,
            "schoolId": school,
            "accuracy": accuracy,
            "enchantmentId": enchantment,
            "treasure": treasure,
            "grayedCandidate": grayed,
            "castableCandidate": not grayed and not flags & 0x80000000,
            "checkedCandidate": checked,
            "selected": None,
            "effects": effects,
        }

    async def participant(self, binding):
        control = binding.address
        await self.typed(control, "CombatantDataControl")
        flags = await self.control_flags(control)
        participant = await self.ptr(control + self.layout.participant_pointer)
        runtime_type = await self.typed(participant, "CombatParticipant")
        current_client = runtime_type == "ClientCombatParticipant"
        # ModifyHealth reads +0xFC. CombatantDataControl::UpdateHealth uses
        # GetCurMaxHP (+0x1A4) for the HUD, which may differ from the base cap.
        # The legacy visibility offset aliases the first byte of current health.
        hp_offset = (0xFC if current_client else self.layout.health) - 112
        data = await self.get(
            participant + 112, hp_offset + (8 if current_client else 9)
        )
        owner_id, template_id = struct.unpack_from("<QQ", data)
        team_id, school = struct.unpack_from("<iI", data, 32)
        if not owner_id:
            raise _Rejected("participant-owner-missing")
        if current_client:
            # Round correlation depends on stable identity, even if a later
            # health or pip read cannot qualify this participant's stats.
            if (
                data[:8] != await self.get(participant + 112, 8)
                or participant
                != await self.ptr(control + self.layout.participant_pointer)
                or flags != await self.control_flags(control)
            ):
                raise _Rejected("changed-participant-identity")
            self.participant_identities[binding.index] = {
                "controlIndex": binding.index,
                "ownerId": str(owner_id),
                "runtimeType": runtime_type,
            }
        if current_client:
            visible_cap = await self.get(participant + 0x1A4, 4)
            health, resolver_cap = struct.unpack_from("<ii", data, hp_offset)
            hud_cap = struct.unpack("<i", visible_cap)[0]
            if not any(
                0 < candidate <= 10000000 for candidate in (hud_cap, resolver_cap)
            ):
                raise _Rejected("participant-max-health-range")
            label = binding.displayed_health
            if not label or len(label) > 32 or label.count("/") != 1:
                raise _Rejected("participant-visible-health-unavailable")
            try:
                displayed_health, max_health = (
                    int(part.strip().replace(",", "")) for part in label.split("/")
                )
            except ValueError:
                raise _Rejected("participant-visible-health-unavailable") from None
            if displayed_health != health or max_health not in (hud_cap, resolver_cap):
                raise _Rejected("participant-visible-health-disagrees")
        else:
            health, max_health = struct.unpack_from("<ii", data, hp_offset)
        player_flag = data[16]
        hidden_flag = 0 if current_client else data[hp_offset + 8]
        if player_flag not in (0, 1):
            if hidden_flag not in (0, 1):
                raise _Rejected("participant-player-and-visibility-flags-invalid")
            raise _Rejected("participant-player-flag-invalid")
        if hidden_flag not in (0, 1):
            raise _Rejected("participant-visibility-flag-invalid")
        is_player, hidden_health = bool(player_flag), bool(hidden_flag)
        if not 0 <= team_id <= 1024:
            raise _Rejected("participant-team-range")
        if not 0 < max_health <= 10000000:
            raise _Rejected("participant-max-health-range")
        if not 0 <= health <= max_health:
            raise _Rejected("participant-health-range")
        if self.layout.pip_pointer:
            pip_pointer = _address(struct.unpack_from("<Q", data, 40)[0], 8)
            await self.typed(pip_pointer, "PipCount")
            pip_bytes = await self.get(pip_pointer + 80, 10)
            if sum(pip_bytes[:9]) > 7 or pip_bytes[9] > 2:
                raise _Rejected("pip-range")
            if pip_bytes != await self.get(pip_pointer + 80, 10):
                raise _Rejected("changed-pips")
            pips = dict(
                zip(
                    (
                        "generic",
                        "power",
                        "balance",
                        "death",
                        "fire",
                        "ice",
                        "life",
                        "myth",
                        "storm",
                        "shadow",
                    ),
                    pip_bytes,
                )
            )
        else:
            ordinary, power, shadow = data[40:43]
            if ordinary + power > 7 or shadow > 2:
                raise _Rejected("pip-range")
            pips = {"generic": ordinary, "power": power, "shadow": shadow}
        if (
            participant != await self.ptr(control + self.layout.participant_pointer)
            or data != await self.get(participant + 112, len(data))
            or current_client
            and visible_cap != await self.get(participant + 0x1A4, 4)
            or flags != await self.control_flags(control)
        ):
            raise _Rejected("changed-participant")

        charms = []
        wards = []
        try:
            hanging_raw = await self.get(participant + 0x2B0, 16)
            head_ptr, effect_count = struct.unpack("<QQ", hanging_raw)
            if 0 < effect_count <= 64 and head_ptr != 0:
                curr_node = _address(
                    struct.unpack("<Q", await self.get(head_ptr, 8))[0], 8
                )
                visited = set()
                for _ in range(min(effect_count, 16)):
                    if curr_node == 0 or curr_node == head_ptr or curr_node in visited:
                        break
                    visited.add(curr_node)
                    node_data = await self.get(curr_node, 0x40)
                    next_node = _address(struct.unpack_from("<Q", node_data, 0)[0], 8)
                    cloak_flag = struct.unpack_from("<I", node_data, 8)[0]
                    spell_id = struct.unpack_from("<Q", node_data, 0x18)[0]
                    effect_type, damage_type = struct.unpack_from(
                        "<II", node_data, 0x20
                    )
                    effect_amount = struct.unpack_from("<i", node_data, 0x28)[0]
                    multiplier = (
                        round(abs(effect_amount) / 100.0, 4)
                        if abs(effect_amount) <= 200
                        else float(abs(effect_amount))
                    )
                    effect_record = {
                        "spellId": spell_id,
                        "effectType": effect_type,
                        "damageType": damage_type,
                        "amount": effect_amount,
                        "multiplier": multiplier,
                        "cloaked": bool(cloak_flag != 0),
                    }
                    if effect_type in (2, 4):
                        wards.append(effect_record)
                    else:
                        charms.append(effect_record)
                    curr_node = next_node
        except (ValueError, OSError, KeyError, struct.error, _Rejected):
            charms = []
            wards = []

        return {
            "controlIndex": binding.index,
            "ownerId": str(owner_id),
            "runtimeType": runtime_type,
            "templateId": str(template_id),
            "teamId": team_id,
            "isPlayer": is_player,
            "schoolId": school,
            "health": None if hidden_health else health,
            "maxHealth": None if hidden_health else max_health,
            "healthHidden": hidden_health,
            "pips": pips,
            "schoolPipsKnown": self.layout.pip_pointer,
            "charms": charms,
            "wards": wards,
            "relation": None,
        }


async def read_combat_fields(read_bytes, controls, *, layout_id, client_image=None):
    """Read source-layout candidates only; this is not an executable snapshot.

    ``controls`` is a list/tuple of ControlBinding values supplied exclusively by
    the owning root traversal. Indices must be unique, snapshot-local 0..383;
    pointers must not be persisted or reused in a future observation. Unsupported
    types/layouts and changing data fail closed. External exception text is never
    exposed. Cancellation propagates. The owner must discard results on loading,
    target changes, incomplete tree traversal, stale sampling or cleanup failure.
    """
    if type(layout_id) is not str or layout_id not in _LAYOUTS:
        raise ValueError("Unsupported combat source layout")
    if client_image in _IMAGE_LAYOUTS and layout_id not in _IMAGE_LAYOUTS[client_image]:
        raise ValueError("Combat source layout does not match the client build")
    if (
        layout_id in _DRAFT_LAYOUT_IMAGES
        and client_image != _DRAFT_LAYOUT_IMAGES[layout_id]
    ):
        raise ValueError("Draft combat layout is limited to its client build")
    if (
        type(controls) not in (list, tuple)
        or len(controls) > MAX_CARDS + MAX_PARTICIPANTS
    ):
        raise ValueError("Invalid combat control list")
    seen_indices, seen_addresses = set(), set()
    kinds = {"card": 0, "participant": 0}
    for binding in controls:
        if (
            type(binding) is not ControlBinding
            or type(binding.index) is not int
            or not 0 <= binding.index < 384
            or type(binding.address) is not int
            or type(binding.kind) is not str
            or binding.index in seen_indices
            or binding.address in seen_addresses
            or binding.kind not in kinds
        ):
            raise ValueError("Invalid combat control binding")
        try:
            _address(binding.address, 8)
        except _Rejected:
            raise ValueError("Invalid combat control binding") from None
        seen_indices.add(binding.index)
        seen_addresses.add(binding.address)
        kinds[binding.kind] += 1
    if kinds["card"] > MAX_CARDS or kinds["participant"] > MAX_PARTICIPANTS:
        raise ValueError("Combat control budget exceeded")
    reviewed_variants = (
        client_image == _TYPED_VARIANT_IMAGE
        and layout_id == "deimos-development-df2283f"
    ) or (
        client_image == _OWNER_ACCEPTED_IMAGE_12FE6958
        and layout_id == "deimos-12fe6958-draft"
    )
    reader = _Reader(read_bytes, _LAYOUTS[layout_id], reviewed_variants)
    result = {
        "schemaVersion": 1,
        "layoutId": layout_id,
        "qualification": "source-layout-only",
        "metadataQualified": False,
        "phase": None,
        "round": None,
        "selectedCard": None,
        "cards": [],
        "participants": [],
        "rejected": [],
    }
    for binding in controls:
        try:
            value = await (
                reader.card(binding)
                if binding.kind == "card"
                else reader.participant(binding)
            )
            result["cards" if binding.kind == "card" else "participants"].append(value)
        except _Rejected as error:
            if str(error) == "changed-participant":
                reader.participant_identities.pop(binding.index, None)
            failure = {
                "controlIndex": binding.index,
                "kind": binding.kind,
                "reason": str(error),
            }
            if error.expected_type is not None:
                failure["expectedType"] = error.expected_type
            if error.observed_type is not None:
                failure["observedType"] = error.observed_type
            result["rejected"].append(failure)
            if str(error) in ("read-budget", "read-timeout"):
                # No partial-budget observation is suitable even for comparison.
                result["cards"].clear()
                result["participants"].clear()
                reader.participant_identities.clear()
                break
    if reader.participant_identities:
        identities = list(reader.participant_identities.values())
        owners = {identity["ownerId"] for identity in identities}
        if len(owners) == len(identities):
            result["participantIdentities"] = identities
    result["bytesRead"] = reader.bytes
    result["readCalls"] = reader.calls
    return result


async def read_game_client_lifecycle_state(read_bytes, game_client_address):
    """Read GameClient lifecycle state at offset 0x215B0.

    Grounded in GameClient.cpp (missed-classes-decompiled.c):
    - 0: Select
    - 1: Login
    - 2: CharacterSelect
    - 3: Loading
    - 4: Reconnecting
    - 5: ZoneTransition
    - 6: InZone (Gameplay active, world loaded)
    - 11: NotAdmitted
    - 12: AfkDisconnected (from MSG_Disconnect_Afk / MSG_Disconnect_Login_Afk)

    Jumping, movement, and interaction require state == 6.
    """
    _address(game_client_address, 8)
    reader = _Reader(read_bytes, None, False)
    await reader.typed(game_client_address, "GameClient")
    raw = await reader.get(game_client_address + GAME_CLIENT_STATE_OFFSET, 4)
    state_code = struct.unpack("<i", raw)[0]
    state_name = GAME_CLIENT_STATES.get(state_code, f"unknown-{state_code}")
    return {
        "stateCode": state_code,
        "stateName": state_name,
        "isInZone": state_code == 6,
        "isAfkDisconnected": state_code == 12,
        "canDispatchGameplay": state_code == 6,
    }


async def read_native_pip_state(read_bytes, participant_address):
    """Read authoritative pip allocation and shadow gauge directly from CombatParticipant.

    Grounded in:
    - CombatParticipant::AddPip / AddPowerPip / AddSchoolPip (combat-quest-decompiled.c L2410-2490)
    - CombatParticipant_PipState at participant + 0x98:
        +0x48: schoolPips (7-byte uint8 array for Balance, Death, Fire, Ice, Life, Myth, Storm)
        +0x50: regularPips (uint8_t)
        +0x51: powerPips (uint8_t)
    - CombatParticipant::CheckShadowPip (combat-quest-decompiled.c L2419, descriptor at +0x148):
        +0x3EC: base_generation_rate (float)
        +0x3F0: rating_modifier (float)
        +0x3F4: accumulated_progress (float)
        +0x3F8: threshold (float)
        +0x3FC: discrete_shadow_pips (int32_t)
    """
    _address(participant_address, 8)
    reader = _Reader(read_bytes, None, False)
    await reader.typed(participant_address, "CombatParticipant")

    # 1. Read PipState pointer at +0x98
    pip_state_ptr = await reader.ptr(participant_address + 0x98)

    # 2. Read 7-school array at +0x48 and regular/power pips at +0x50, +0x51
    pip_raw = await reader.get(pip_state_ptr + 0x48, 10)
    school_pips_bytes = pip_raw[:7]
    regular_pips = pip_raw[8]
    power_pips = pip_raw[9]

    if regular_pips + power_pips > 7 or sum(school_pips_bytes) > 7:
        raise _Rejected("pip-range")

    school_pips = dict(
        zip(
            ("balance", "death", "fire", "ice", "life", "myth", "storm"),
            school_pips_bytes,
        )
    )

    # 3. Read shadow descriptor pointer at +0x148 (if present)
    shadow_ptr_raw = await reader.get(participant_address + 0x148, 8)
    shadow_ptr = struct.unpack("<Q", shadow_ptr_raw)[0]

    shadow_gauge = None
    shadow_pips_count = 0
    if shadow_ptr != 0:
        _address(shadow_ptr, 8)
        shadow_data = await reader.get(shadow_ptr + 0x3EC, 20)
        base_rate, rating_mod, progress, threshold, discrete_count = struct.unpack(
            "<ffffi", shadow_data
        )
        if 0 <= discrete_count <= 2 and threshold >= 0.0:
            shadow_pips_count = discrete_count
            shadow_gauge = {
                "baseRate": base_rate,
                "ratingModifier": rating_mod,
                "accumulatedProgress": progress,
                "threshold": threshold,
                "discreteShadowPips": discrete_count,
                "progressRatio": (
                    0.0
                    if threshold <= 0.0
                    else max(0.0, min(1.0, progress / threshold))
                ),
            }

    return {
        "regularPips": regular_pips,
        "powerPips": power_pips,
        "shadowPips": shadow_pips_count,
        "schoolPips": school_pips,
        "shadowGauge": shadow_gauge,
    }
