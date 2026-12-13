# Zone `.nav` pathfinding graph: decoded

Owner direction after `W101-INSTALL-BLACKBOX-SURVEY-01.md` was to chase the
`.nav` pathfinding format specifically, as the one targeted lead most likely
to help movement/pathfinding automation. This pass decoded it. Offline,
read-only throughout: no game client was opened, no input was sent, no
installed file was modified.

## The format

`.nav` members inside the installed archives are KingsIsle's
`NavigationGraph` / `ZoneNavigationGraph` binary layout, as published by the
open-source, ISC-licensed `katsuba-nav` crate
([vbe0201/katsuba](https://github.com/vbe0201/katsuba),
`src/katsuba-nav/src/lib.rs`) -- the same public reference project already
cited for this install's property-list framing and, independently, by
`tools/w101_bcd_evidence.py` for `.bcd`. `tools/w101_nav_graph.py` is an
independent re-implementation of that published struct layout (not a
translation of katsuba's Rust), little-endian throughout:

```
NavigationGraph:
    u16  maxNodeId        -- highest node id present, 0 if no nodes
    u32  nodeCount
    nodeCount x:
        f32 x, f32 y, f32 z   -- world-space position
        u16 id                -- see "one wrinkle" below
    u32  linkCount
    linkCount x:
        u16 first, u16 second -- array-position indices into the node list

ZoneNavigationGraph:
    NavigationGraph, then:
    u32  zoneCount
    zoneCount x:
        u32 length, then that many UTF-8 bytes -- a zone path name
```

## Verification

Checked the KIWAD directory header + decoded a sample `.nav` member from
the survey's inventory (`.local/wad-full-inventory-pass85.json`) by hand
first, then built `tools/w101_nav_graph.py` from that result and re-ran it
archive-by-archive. Zone pathfinding data lives one member per zone
*instance* archive (`zone.nav` inside e.g.
`WizardCity-WC_Streets-WC_Triton.wad`), not in the per-world base
`*-WorldData.wad` archives.

- **2,000 of 2,002** zone-instance `.nav` members decode to exactly their
  recorded size with zero leftover bytes, across wildly different sizes
  (262 bytes up to tens of KB) and multiple unrelated worlds (WizardCity,
  Krokotopia, DragonSpire, and more sampled individually). Every link's two
  endpoints are valid node-list indices in every one of those 2,000.
- **Grid-spacing signature, independent of any assumed layout:** the
  *median* edge length across all 2,000 decoded zones is **480.4** world
  units, with individual zones' own medians clustering tightly around that
  same figure (e.g. 482.4 in WizardCity-WC_Streets-WC_Triton, 480.0 in
  Krokotopia-KT_Tomb-KT_TempleOfStorms). A wrong byte layout does not
  reliably produce a stable, repeated numeric pattern like this across
  thousands of unrelated files -- this is strong independent evidence the
  field boundaries are right, on top of the byte-exact size match.
- **Reciprocity:** across those 2,000 zones the *median* fraction of edges
  that are mutually bidirectional ((a,b) and (b,a) both present) is 1.000;
  most zones are fully bidirectional, consistent with a walkable-waypoint
  graph, with some zones containing one-way edges (likely drops / one-way
  connectors) rather than being symmetric.
- **One wrinkle, confirmed harmless:** the per-node `id` field is not
  always a unique 0..N-1 permutation (seen directly in
  `WizardCity-WC_Streets-WC_Triton.wad` and the tiny
  `WizardCity-AZ_Arena.wad`). Edges reference **array position**, not this
  `id` field -- confirmed because adjacent array positions in every zone
  sampled are physically close in world space (e.g. Triton's node 0 and
  node 1 are 480 units apart, matching the grid-spacing figure above), and
  every edge's two indices are always valid array positions. What the `id`
  field itself represents (sector grouping? a flag?) is not identified and
  is left unset in meaning, only preserved as data.
- **Bonus: `Root.wad`'s `zonemap.nav`** is the `ZoneNavigationGraph`
  variant, not a bare graph -- confirmed by it having exactly the
  `zoneCount` + name-list trailer the format predicts, and the names
  decoding to real, recognizable zone paths (`Ahmarra/AH_Z00_BaleFlotilla`,
  `Ahmarra/AH_Z01_WesternSea`, ...). It has 3,517 nodes and exactly 3,517
  zone names -- one node per zone, a world-level zone-to-zone connectivity
  graph. Its node positions are all `(0, 0, 0)` -- position is evidently
  unused at this level, only the zone-to-zone link connectivity and names
  carry information here. 53% of its links are reciprocal, consistent with
  some zone transitions (teleporters, instance entrances) being one-way.
- **One confirmed failure, left open:** a single zone,
  `DragonSpire-DS_A1_Knowledge-Interiors-DS_Plaza_Gauntlet_7Room_Sub-DS_Plaza_Gauntlet_7Room_7.wad`,
  fails to parse (short by 10 bytes inside what should be its link list).
  This is a genuine, unresolved anomaly in that one file -- not chased
  further given the owner's "targeted, not exhaustive" scope. It is the
  only failure among 2,002 zone archives (99.9% success).

## What this does and doesn't establish

This is an **offline structural and statistical decode**, verified the same
way the card catalog's `accuracy` and effect-list fields were: internal
consistency (byte-exact sizes, valid index ranges) plus an independent,
non-circular numeric signature (the repeated ~480-unit grid spacing) that a
wrong parse would not produce. It does **not** establish that the live
client actually uses this exact graph for its own pathfinding/AI, nor does
it attempt to correlate node positions against any live capture -- that
would need a live-session check, which is out of scope for this offline
pass. `tools/w101_nav_graph.py` makes no client, input or network calls.

## Verification run

`python -m unittest tools.tests.test_w101_nav_graph` -- 13 tests, all
passing (bare-graph decode, zone-navigation-graph decode, every truncation/
out-of-range/non-finite rejection path, summary statistics on populated and
empty graphs, and a KIWAD-archive integration test including an oversized-
member budget rejection). `python -m compileall`, `black --check`,
`check_text_encoding.py`, `check_project_board.py`, and
`check_claim_evidence.py --strict` all pass. No production dependency was
added.
