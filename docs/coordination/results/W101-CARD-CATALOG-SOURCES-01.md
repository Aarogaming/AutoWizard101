# Wizard101 card and pet snack catalog sources

The installed `Root.wad` directory supplied 180,711 member names. The
read-only scan counted 18,621 under `Spells/`, including 1,764 under
`Spells/TreasureCards/`. It also found 478 snack-named entries under
`ObjectData/PetSnacks/`. The private
[source index](../../../.local/w101-card-catalog-source-index.json) records
paths and the exact current journal digest. Names alone do not decode item
effects or identify the complete set of cards playable by a wizard. The
archive includes enemy-only, event, tiered, item and other spell variants.

Read-only samples of one tiered spell, one treasure card and one snack
were all `BINd` despite the XML filenames. The archive also includes
`Locale/en-US/Spell.lang`, `Spells.lang`, `TieredSpells.lang` and
`PetSnacks.lang`. Join localized labels to decoded template records
instead of deriving IDs or effect semantics from filenames.
The [English localization index](../../../.local/w101-card-localization-index.json)
retains 5,860 `Spells`, 6,307 `Spell`, 51 `TieredSpells`, and 530
`PetSnacks` text records with their source keys. Each table had unique keys.
These are labels, descriptions and interface strings. Counts of playable
variants will come from the template join.

The catalog should join stable template IDs to display names, variant
families, rules and build provenance. Keep learned, item, pet, treasure and
encounter-provided spell variants distinct. Keep pet snack rank, school,
training stats and Happiness effects in their own records. Preserve missing
fields as unknown and validate representative records against in-game text.
Use the existing `PetSnackPlanner` for snack decisions and preserve its
inventory reserves and feeding policy.

- Use the installed archive as the starting point for versioned templates.
  Compare the existing WAD reader and the archive-to-database strategy in
  [wizdb](https://github.com/MajorPain1/wizdb).
- Use public rendered card records for names and variant comparisons,
  including the visual distinction between item and treasure cards.
  [WizSpells archive](https://www.wizspells.com/browse/)
- Use the official guides for item-use semantics. Treasure cards are
  single-use and drawn from their own deck pool. Snacks are used for pet
  training, with pet preferences affecting the result.
  [Spell and Treasure Cards](https://www.wizard101.com/w101playersguide/spell-cards3)
  · [Feeding pets](https://eu.wizard101.com/w101playersguide/pet-games6)

Availability stays per wizard and per session. A learned or equipped spell
must be in a verified actionable hand. Treasure-card and snack actions
require observed counts and the player's configured consumption policy.
The source index is an inventory of files and does not enable actions.

## Spell categories for search and decisions

Store a list of ordered effects for each variant. Give each effect an
independent target and timing. The Workshop can filter by any of the
categories, and the combat evaluator can choose which it understands.

| Field | Examples |
| --- | --- |
| Effect family | Direct damage, damage over time, drain, heal, heal over time, charm, ward, aura, global, enchant, pip change, cleanse, steal, or swap. |
| Effect subtype | Blades and weaknesses are different charms. Shields, traps, and absorbs are different wards. Record whether an effect adds, removes, converts, or moves one. |
| Recipient and scope | Self, one friendly or enemy combatant, all allies, all enemies, a hand card, or the battlefield. Area of effect is a scope that can apply to damage, healing, shields, and other effects. |
| Timing and order | Immediate, over multiple rounds, on a later trigger, or conditional on another effect. Preserve which effect is applied first. |
| Cast and mode rules | School, regular/school/shadow pip costs, accuracy, PvE/PvP or encounter restrictions, and any required target or card selection. |
| Variant and consumption | Learned rank, item or pet grant, treasure copy, or encounter grant. A display name can refer to multiple variants. |

For example, a multi-effect card can damage all enemies, then shield the
caster. It should match both attack and shield filters. If one effect is
undecoded, preserve that missing interpretation. The combat planner should
only use that card under a policy that explicitly understands the remaining
uncertainty. The base categories follow the game's
[spell card guide](https://www.wizard101.com/w101playersguide/spell-cards).

## Decoded template join

`tools/w101_card_catalog.py` reads the build-pinned archive directory and
bounds both individual and aggregate decoding. It parses the size-prefixed
`BINd` properties by their field hash. For mapped template classes it reads
the internal name, school, category, and localization keys where present.
It joins the exact namespace and key. A missing key produces a null value,
and shared display names preserve each distinct archive member.

| Template family | Exact display-name joins | Decoded with no display-name join |
| --- | ---: | ---: |
| Spell outside the treasure-card folder | 15,164 | 886 |
| Treasure card | 1,583 | 179 |
| Pet snack | 478 | 0 |

The run examined 19,099 archive members and produced 18,290 decoded
records. It skipped 799 unmapped serialized types and 10 oversized
members. The local
[joined catalog](../../../.local/w101-card-catalog-joined.json) retains
the archive journal, source members, member hashes and localization
provenance. For example, the archive's Fireblade treasure-card variant
joins to Fireblade and Charm, Gargantuan joins to Enchantment, and the
Krakamari snack joins to its display name and Myth school.

Numeric template IDs, detailed effect targets, costs, and snack growth
stats still require more field mappings. The importer neither assumes
these values nor grants cards permission to play. The framing follows
the deep ObjectProperty serialization described by the local
[Katsuba implementation](https://github.com/vbe0201/katsuba).

Four catalog tests passed. They cover exact key namespaces, compressed
objects, bit-alignment padding, bounds, duplicate properties, archive
provenance and preservation of regular and treasure variants.

## One numeric field, evidence-identified: accuracy

Katsuba's own README says its property-name type list is only produced by
running `wiztype` against an attached, live game client; that is out of
scope here. Separately, the [Kronos Project's string-id
page](https://kronos-project.github.io/grimoire/internals/string-id.html)
documents KingsIsle's 32-bit property-name hash algorithm (no multiply, a
5-bits-per-byte rotating XOR fold), confirming the field hashes in
`SPELL_TEXT`/`SPELL_NUMERIC` are that same scheme, but without a source for
the literal property-name strings that hash to them, the algorithm alone
cannot recover a name -- it only explains the shape of the keys already in
this file.

Hash `0x61883165` was instead identified empirically: a plain 4-byte field
present on every decoded spell record whose value clusters into a small
set of per-school modes that match Wizard101's publicly known base
accuracy rates exactly -- Storm 70, Fire 75, Ice/Myth 80, Death/Balance 85,
Life 90, non-attack schools 100 -- both overall and restricted to
`spell_category == "Damage"` alone. `tools/w101_card_catalog.py` now
decodes it as `accuracy` on spell records (not snacks). 17,812 of 18,290
decoded records carry a value; the remainder are the 478 pet snacks (which
do not have this field) plus a small number of malformed or odd-length
values left absent by design.

This is the first numeric gameplay field this catalog exposes, build-matched
to the installed archive rather than sourced from an external wiki. Pip cost
and spell damage were not found at this top level: the per-effect data
(target, effect type, magnitude) lives in a separate, recursively nested
property block (`0x1618D5EB` and siblings) that this pass located and
partially read (confirmed enum strings like `kDamage`, `kCaster`,
`kEnemySingle` inside it) but did not fully decode. That nested effect-list
format is the natural next step for recovering real pip cost and damage
numbers the same way.

Seven catalog tests now pass, covering the new numeric field, its
spell-only scope, non-4-byte values left unset, and duplicate-field
rejection, on top of the four already listed above.
