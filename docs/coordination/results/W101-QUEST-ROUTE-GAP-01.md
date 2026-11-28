# Quest routes require known zones

November 20, 2026. The quest resolver maps exact archive zone IDs through the
existing topology catalog. Unsupported objectives and unknown zone names
produce a review message without a route, next hop, or action. If known zones
lack a connected path, the resolver withholds transit. Find stays advisory.

The saved Quinn offer contains `Go To Fireglobe Theatre in Firecat Alley`.
Using `WizardCity/WC_Hub` as a test starting zone yielded Commons → Shopping
District → Olde Town → Firecat Alley. The starting zone is a test input. The
result establishes the static zone sequence and leaves physical connectors,
the theatre entrance, and current game state unverified.

All five new cases failed against the previous resolver. After the repair, all
88 focused tests passed under `-warnaserror` using
`FullyQualifiedName~QuestAndBootstrapTests|FullyQualifiedName~W101QuestIntentTests|FullyQualifiedName~W101QuestConversation|FullyQualifiedName~ZoneTopology`.
Scoped formatting and analyzers also passed. Receipts are
`.local/iron-butterfly-work/quest-route-gap-before.trx` and
`.local/iron-butterfly-work/quest-route-gap-verified.trx`. No game inputs were sent.

## Fireglobe Theatre zone entry

The adviser now uses the [archive and quest evidence](W101-FIREGLOBE-ROUTE-EVIDENCE-01.md)
for the final link into the theatre. It matches both supported spellings of
the theatre name only for a destination objective in Firecat Alley. The
saved Quinn replay now shows the full five-zone route and the same first
transit from Commons.

From Firecat Alley, the remaining link appears in the route as guidance. The
adviser withholds the next-transit command, action, and execution mode until
the entrance has live evidence. From a supplied theatre zone ID, the adviser
reports the zone match and requests a fresh quest progress observation.
Other verbs and areas keep their existing behavior. No connector or movement
routine was enabled.

All 91 focused native tests passed, including the saved Quinn replay and
both spellings on the street and inside. Formatting and analyzers passed.
Receipt `.local/iron-butterfly-work/fireglobe-quest-zone-entry.trx`.
Wizard101 was closed and no input was sent.

## An objective whose count has reached its total

The adviser now waits for a fresh objective when a recognized defeat,
collection, or defeat-and-collect count reaches its displayed total. It
keeps the known area match and withholds new movement, combat, and collection
recommendations, including transit from a different area. The full count
does not establish quest turn-in or credit another pickup.

The known Fire Elf objective at `1 of 3` still supplies transit and combat
advice. Four synthetic full-count cases failed before the fix, covering the
Fire Elf objective from two areas and the separate defeat and collect verbs.
All 96 focused native tests passed afterward. Scoped formatting and analyzers
passed. Receipts `.local/iron-butterfly-work/quest-count-complete-before.trx`
and `.local/iron-butterfly-work/quest-count-complete-verified.trx`.
Wizard101 was closed and no input was sent.
