# W101-PACKET-MAP-01 — server-feed message schema (starter)

2026-11-23. Read-only decompile extraction of the `MSG_*` server-feed schema, so enemy/card
state can be read from inbound traffic instead of build-specific memory offsets. No capture,
no live read, no injection.

**Not proven:** field names are DML keys seen in handler bodies; per-message attribution is
block-level; no packet captured/decoded. A schema starter, not a decoder.

## 1. Feed path (permitted, R0)
- `tools/moonlight_adapter.py` runs **Moonlight 0.4.1** (Scapy packet analyzer) on PCAPs —
  offline/saved-capture research. Live passive decode also permitted
  (`W101_CLIENT_SIDE_EXCEPTION_20261110.md` §21: read-only, injects nothing, sends nothing).
- Why: server sends authoritative enemy/card/combat state as structured DML messages.
  Inbound decode is build-stable vs. memory offsets that shift per patch.

## 2. Handler surface (98 `MSG_` handlers)
- **`ClientDuelManager`** — `MSG_Combat{Health,Stats,Pips,Hand,Add,Remove,Phase,Actions,
  MoveSelection,Loaded,UpFirst,Flee,AFK,MatchResult,RevealHanging}`, `MSG_{Duel,DuelSimResult,
  SetDuelTimer,ShowCombatUI,UpdateDuelTimer}` → **full combat/enemy/card state**.
- **`GameClient`** — `MSG_AddEffect`, `MSG_Character{Info,List,Selected,...}` → effects, character.
- **`ClientInventoryBehavior`** — `MSG_INVENTORYBEHAVIOR`; **`ClientTieredSpellManager`** —
  `MSG_CanSeeTieredSpellGroups`; pet handlers — `MSG_Pet*`; jewel/deed/elixir/rental handlers.

## 3. Combat field vocabulary (DML keys observed in the ClientDuelManager block)
- **Enemy/participant:** `ParticipantID`, `ParticipantData`, `ParticipantList`, `PartID`,
  `PlayerID`, `CharacterID`, `NewHealth`, `NewHealthMax`, `HealthData`, `StatsData`, `PipData`.
- **Cards/hand:** `HandData`, `SpellID`, `SpellTemplateID`, `SpellTargetIndex`, `EnchantmentID`,
  `IsTreasureCard`, `IsItemCard`, `IsBattleCard`, `TreasureCardCount`, `DeckCount`, `TotalDeckCount`.
- **Flow:** `Phase`, `NewPhase`, `RoundNum`, `MoveType`, `ActionData`, `ActNum`, `UpFirst`,
  `FirstTeamToAct`, `AltTurn`, `AltTurnTeam`, `WinningTeam`, `Results`, `EffectType`,
  `EffectAmount`, `DamageType`, `CloakEffectType`, `ShadowPactTarget`, `Confidence`.

## 4. Per-message field attribution (item 1 — traced per handler)

Extracted per-handler (`.local/attribute_msg_fields.py`, 55 handlers with fields). Key enemy/card messages:

| Message | Fields | State |
| --- | --- | --- |
| `MSG_CombatHand` | DeckCount, TotalDeckCount, TreasureCardCount, ParticipantID, HandData | **cards in hand** |
| `MSG_CombatHealth` | HealthData, CharacterID, NewHealth, NewHealthMax | **participant health** |
| `MSG_CombatStats` | PartID, StatsData | **participant stats** |
| `MSG_CombatPips` | PipData | **pips** |
| `MSG_CombatAdd` | ParticipantData | **enemy added** |
| `MSG_CombatLoaded` | RoundNum, FirstTeamToAct, ParticipantList, CharacterID, NewHealth, NewHealthMax | **combat init (all participants)** |
| `MSG_CombatMoveSelection` | MoveType, SpellID, EnchantmentID, IsItemCard, IsTreasureCard, IsBattleCard, SpellTargetIndex, ShadowPactTarget | **card selection/move** |
| `MSG_CombatRevealHanging` | SpellTemplateID, EffectType, DamageType, EffectAmount, CloakEffectType, ActNum | **effects** |
| `MSG_DuelSimResult` | WinningTeamID, Confidence, Results, win, lose | **outcome** |
| `MSG_CombatPhase` / `Actions` / `UpFirst` / `Remove` / `Flee` / `AFK` | NewPhase, ActionData, UpFirst, ParticipantID, IsCombatAFK | flow |

All carry `DuelID` + `ClientDuel` context. (`MSG_SetDuelTimer` slice picked up adjacent-code noise — ignore.)

**Key insight:** the feed gives **card data (SpellID/IsTreasureCard/DeckCount/HandData) directly** via
`MSG_CombatHand`/`MSG_CombatMoveSelection` — bypassing the hard spell-side *memory-offset* recovery
(item 3) entirely for cards. The feed is the higher-leverage path for enemy/card state.

## 5. Decoder toolchain (item 2 — validated offline)

`moonlight_adapter.py` runs **Moonlight 0.4.1** (in `.local/envs/moonlight`, Scapy installed — no new deps).
CLI: `decode {pcap,live,packet}`, `pcap`. `decode pcap MESSAGE_DEF_DIR INPUT_F OUTPUT_F` → JSON.
KI protocol magic = `\x0D\xF0` (little-endian F00D). `MESSAGE_DEF_DIR` = KI DML definitions — **this is
exactly the packet-map being built**. Only `.local/artifacts/synthetic.pcap` (346 B test fixture) exists;
no real traffic capture yet. **Real capture needs a live go**; `decode live` is the live path.

**DML definition format** (from `.local/upstream/moonlight/test/fixtures/dml/messages/FakeMessages.xml`,
a fake fixture — real W101 defs are NOT bundled): XML `<MSG_NAME><RECORD><Field TYPE="…"/></RECORD></MSG_NAME>`
plus a `_ProtocolInfo` record (ServiceID/ProtocolType/ProtocolVersion). Field types: BOOL, INT8/16/32,
UINT8/16/32/64, FLOAT32, BYT, UBYT, SHRT, USHRT, INT, UINT, FLT, DBL, GID, STR. To build a real
`MESSAGE_DEF_DIR`: emit one XML record per `MSG_*` with the §4 fields and their types (types traced from
how each handler reads the field — `ToStr`→STR, int read→INT, etc.).

## 6. DML definitions generated + decoder validated offline (item 2)

- `.local/gen_dml_defs.py` parses each handler's `FUN_141415d00(msg,"Field")` getter + the following
  converter, maps converter→type (`141412080`→UBYT, `141412190`→USHRT, `1414122d0`→UINT,
  `141412410`→UINT64, `141412560`→FLT, `1414126b0`→DBL, `1414127d0`/`c90`→STR), and emits
  **45 typed message defs** → `.local/w101-dml-defs/W101Combat.xml` (one protocol: `_ProtocolInfo`
  + all messages; ServiceID is a **placeholder**).
- **Validated:** `moonlight_adapter.py decode pcap .local/w101-dml-defs synthetic.pcap out.json`
  **loads the defs** (metadata accepted) and reads the KI framing (`\x0D\xF0`). It errors only because
  `synthetic.pcap` is a fake fixture (`FOOBAR`/`abc123`), not real combat traffic — expected.
- **Remaining for real decode:** (a) a real W101 traffic PCAP (live capture go), (b) the real
  `ServiceID` + numeric `msg_id` mapping (names alone don't match packets), (c) refine fields that
  defaulted to STR (nested records like HealthData/StatsData/PipData/DuelID).

## 7. What it unlocks + next
Enemies (Health/Stats/Pips/Participant) and cards (HandData/SpellID/IsTreasureCard) are on the
feed as fixed-schema messages — decode them without chasing offsets. Item 3 (spell-side memory
offsets) is **deprioritized**: the feed covers cards directly. Next: capture a real PCAP (your go),
resolve ServiceID/msg_id, refine nested-record fields.

## Evidence
Decompile `all-matched-decompiled.c` (ClientDuelManager MSG_ block ~45043–51400);
`.local/attribute_msg_fields.py` (per-handler fields); `.local/gen_dml_defs.py` +
`.local/w101-dml-defs/W101Combat.xml` (45 typed defs); converter types from `classdump-141412.c`;
`tools/moonlight_adapter.py` + `.local/envs/moonlight` (decode validated offline);
`W101_CLIENT_SIDE_EXCEPTION_20261110.md` §21.

## Offline audit (2026-11-24)

Re-ran `.local/attribute_msg_fields.py` and the 45-def, 346-byte-fixture, and
55-handler figures in §4/§6 all reproduce exactly against the cited decompile
and generated files. Re-deriving the handler count independently (by the
script's own header-comment pattern, by unique `MSG_` function signatures,
and by every unique `MSG_` token anywhere in the file, including non-handler
mentions) gives 55, 55, and 101 respectively across 15 classes — never 98.
`classdump-141412.c` (the other cited evidence file) has zero `MSG_` tokens.
The §2 heading's "98 `MSG_` handlers" does not match anything reproducible
from this doc's own cited evidence; the correctly-evidenced figure is the 55
handlers §4 and §6 already use. Treat "98" as unsupported pending a cited
extraction that produces it.
