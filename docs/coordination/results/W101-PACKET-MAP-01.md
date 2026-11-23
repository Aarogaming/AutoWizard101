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

## 4. What it unlocks + next
Enemies (Health/Stats/Pips/Participant) and cards (HandData/SpellID/IsTreasureCard) are on the
feed as fixed-schema messages — decode them without chasing offsets. Next: (a) attribute fields
to individual messages (finer trace), (b) capture a PCAP and decode with Moonlight (needs a
capture go), (c) finish the memory-offset path in parallel.

## Evidence
Decompile `all-matched-decompiled.c` (ClientDuelManager MSG_ block ~45043–51400); handler list
`ClientDuelManager::MSG_*`, `GameClient::MSG_*`; `tools/moonlight_adapter.py`;
`W101_CLIENT_SIDE_EXCEPTION_20261110.md` §21.
