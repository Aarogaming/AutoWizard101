# Fireglobe Theatre installed archive evidence

November 20, 2026. Two English strings in the installed `Root.wad` corroborate
the imported quest template. `QuestTitle` entry `00001813` is **The Cure** and
`WizQst17359D` entry `00000009` is **The Fire Globe Theater**. These are the
keys used by `WC-FIRECAT-MAIN-006` and its starting waypoint goal. The older
Quinn receipt supplies the actual displayed objective, **Go To Fireglobe Theatre
in Firecat Alley**.

| Source | Installed evidence |
| --- | --- |
| Firecat Alley `gamedata.bin` | Exact entry name `TeleportSigil_ FireGlobeTheater` and associated theatre zone and interior-arrival names are present. |
| Firecat Alley `triggers.xml` and `volumes.xml` | `Enter_FireCatTheatre POI` is present as a string in both `BINd` members. No shape or transform was decoded from it. |
| Theatre `gamedata.bin` | Contains `Target (Street5 FireTheatre Entrance)`. |
| Theatre `triggers.xml` and `volumes.xml` | Contain the FireTheatre exit trigger and volume names. |
| Both `collision.bcd` members | All 593 street and 77 interior records decoded to the end of their members. The street records had no theatre-labelled shapes. The interior name match was a carpet mesh. |

The existing collectible placement decoder recognizes the sigil's encoded name
property, but the property is outside the record type that decoder supports.
The exterior sigil position stays unresolved, with zero coordinate bindings.
The separate theatre-to-street arrival position does not establish the entry
location or a walkable approach.

Receipt `.local/quest-fireglobe-installed-metadata-01.json` records the prior
route-receipt hash and the byte counts, hashes, and name offsets found in the
installed assets. The bounded read reused the existing WAD and BCD readers.
All four existing placement and localization tests passed. No installed file
was written and no game process or input was used.

## Named sigil position candidate

A narrow follow-up found four contiguous properties ending in the exact
`TeleportSigil_ FireGlobeTheater` name. The first uses the same 12-byte position
field as the reviewed collectible format. Both the Bastillas Bastion and
Wormguts sigils in this street archive use the same four-field layout. The
probe verified the prior `gamedata.bin` hash and pinned the `zone.nav` hash.

| Candidate | Position (X, Y, Z) | Closest graph vertex | 3D distance | Height difference |
| --- | --- | ---: | ---: | ---: |
| Fireglobe Theatre | −24833.850, −5996.473, 162.340 | 106 | 101.46 | 0.00 |
| Bastillas Bastion | −25440.930, 5665.159, 35.000 | 100 | 196.23 | 1.07 |
| Wormguts | −19440.211, 5623.239, 35.000 | 398 | 426.97 | −18.40 |

The Fireglobe candidate is 760.32 units from the historical return arrival.
Use this candidate to narrow the search for the exterior sigil. The enclosing
object record, active trigger volume, and the route from vertex 106 still
need their own evidence. The navigation atlas has zero new route bindings.

Two runs of `.local/quest-fireglobe-sigil-placement-probe.py` produced identical
JSON. The primary receipt is `.local/quest-fireglobe-sigil-placement-candidate.json`
with SHA-256 `689f748aff64ccf86776e6b59a790dc1ab4828db61b1f42c2dfbb0b7d49ae55a`.
All four existing placement tests passed. Wizard101 was closed. The probe read
two archive members and sent no game input.

## Approach from vertex 106

The approach probe decoded all 593 records in the pinned Firecat Alley
`collision.bcd`. At all 11 evenly spaced centerline samples, sidewalk mesh
577 was the only intersecting mesh surface. It was 0.99981–1.00005 units
above the line, with identical samples under both rotation interpretations.
This is sampled floor evidence for the 101.46-unit segment. Continuous
support for the wizard's full footprint remains unknown.

Three box bounds overlapped a diagnostic envelope around that line. The
envelope used 40 units of horizontal padding and extended 10 below and
150 above the line. Those margins are probe settings. With full parameter
extents, the broad-phase line intersections include Box 86 (proxy 124) at the
sigil end and Box 222 (proxy 256) near the graph vertex. With half parameter
extents, neither intersects the line. Box 97 (proxy 136) was nearby without
an intersection in either case. The results still need primitive convention
and role evidence, followed by a clearance check for the wizard's body.

Two runs of `.local/quest-fireglobe-approach-probe.py` produced identical
receipts. The primary `.local/quest-fireglobe-approach-candidate.json` has
SHA-256 `92f0695dcf0b3a5853947be1f1e123dac014140d96cc420b55406743fad7d877`.
All 16 existing geometry and placement tests passed. Wizard101 was closed,
with zero inputs and zero new navigation bindings.

## Oriented box follow-up

The existing affine-box checker screened the three nearby boxes against
the same segment. It tested 72 combinations of extent scale, rotation
transpose, local X/Y swap, and body envelope. The envelopes were a line and
two diagnostic sizes, each 150 units high with radius 25 or 40. Neither body
size has been calibrated for a wizard.

| Proxy | Overlapping cases | Finding |
| --- | ---: | --- |
| 124, Box 86 | 1 of 24 | The oriented box misses the centerline in all cases. It overlaps the radius-40 envelope only with full parameters as half-extents, the original rotation, and no axis swap. |
| 136, Box 97 | 0 of 24 | Disjoint in every tested case. |
| 256, Box 222 | 12 of 24 | All full-parameter cases overlap, including the centerline. All cases using halved parameters are disjoint. |

The oriented check narrows the remaining centerline question to Box 222's
dimension convention. Collision roles, body size, continuous floor support,
and the trigger itself still require qualification before route binding.

Two runs of `.local/quest-fireglobe-oriented-box-probe.py` produced identical
receipts. The primary `.local/quest-fireglobe-oriented-box-candidate.json` has
SHA-256 `62a7fd2d89560238fc5790efec875bb3d07ae2b91af1563b03e2a2efe341a619`.
All 19 existing shape and BCD tests passed. No game access or input occurred.

## Only graph approach to vertex 106

The pinned Firecat Alley graph has 1,116 vertices and 6,948 directed links.
Vertex 106 has one incoming and one outgoing link, each with vertex 131. The
incoming edge is 481.68 units long. Using a different graph path upstream
still leaves this last edge to reach vertex 106.

Nine floor samples along the edge matched under both tested rotations. The
first two samples hit mesh 585 and the remainder hit sidewalk mesh 577. The
surface was up to 31.16 units above the interpolated graph line. Floor tracking
needs to follow the surface between vertices, including their mesh join.

The existing oriented-box check screened 427 boxes under 24 combinations.
With stored dimensions treated as half-extents and the original axes, Box 222
starts to overlap about 371.98 units along the centerline. The simulated radius-25
and radius-40 envelopes first overlap at 346.89 and 331.84 units. Halving the
dimensions in the same axes removed those overlaps. Swapping the local X and Y
dimensions produced additional candidates, including boxes whose expanded
bounds overlap at the start. No prefix of this edge clears every tested
interpretation.
Cylinder checks, full-footprint floor continuity, and the live trigger remain open.

Two runs of `.local/quest-fireglobe-incoming-edge-probe.py` produced identical
receipts. The primary `.local/quest-fireglobe-incoming-edge-candidate.json` has
SHA-256 `04f70d5d05874b4198908b0cdac8e914d53821a792609ff23911797985c1f2eb`.
All 23 focused shape, BCD, and placement tests passed. No route was enabled and
no live game input was sent.

## Continuous floor trace

The two candidate meshes share an exact edge across the approach. The angle
between the street and sidewalk faces is 0.41891 radians (24.0°). The existing
native `NavigationFloorSheet.Trace` ran on six nearby support candidates,
with maximum grade 0.6 and endpoint height tolerance 5. The trace preserved
the crest at the mesh join and followed the level sidewalk from there.

| Segment | Maximum crease | Accepted test radii |
| --- | --- | --- |
| Vertex 131 to vertex 106 | 0.35 radians | None |
| Vertex 131 to vertex 106 | 0.50 or 0.65 radians | 1, 10, 25, 40, 60 |
| Vertex 106 to the sigil candidate | 0.35, 0.50, or 0.65 radians | 1, 10, 25, 40, 60 |

These are conditional floor results for the cropped candidate meshes. The
radii and crease limits are diagnostic values. Collision roles, box and
cylinder clearance, and the entry trigger still need separate evidence.
No route or new motion profile was enabled.

Twenty-five of 30 trace cases passed. The two runs produced identical
`.local/quest-fireglobe-floor-trace.json` receipts, SHA-256
`a6ebc93a1405c0a22b612dd2f5e1356c4e1f121d82fc2df2c7c687cc42c96100`.
The prepared geometry and assembly hashes are in the receipt. All 32 compiled
navigation geometry tests passed in `.local/diagnostics/fireglobe-floor-geometry.trx`.
Wizard101 was closed and no input was sent.

## Cylinder clearance screen

The probe screened all 150 cylinder records along each of the two native
floor traces. It used a conservative enclosing box for each hypothetical
capsule, with diagnostic body radii 25 and 40 and body height 150. The initial
screen used the sum of the two stored cylinder parameters as the extent on
every axis, covering both possible parameter orders and all three local axes.

The sidewalk from vertex 106 to the sigil produced zero candidates. The
incoming edge from vertex 131 produced one candidate, Cylinder 18 (proxy 503).
It overlapped in 24 of 48 refined cases, all when the larger parameter
was used as the radius. Using the previously reviewed length-then-radius
order produced zero overlaps for either trace. The screen checks enclosing
boxes. Engine shape conventions and collision roles remain unverified.
The unresolved Box 222 and entry trigger still block route qualification.

Two runs produced identical `.local/quest-fireglobe-cylinder-candidate.json`
receipts, SHA-256 `a1fb28b3d561b2c3274dd8ca45df1b974a3e38e650c4d8dd00531e36f4911350`.
All 23 focused shape, BCD, and placement tests passed. No live access,
input, or new navigation binding occurred.

## Named Fireglobe point of interest

The street archive's `volumes.xml` and `triggers.xml` link the
`FireCatTheatre POI` volume to `Enter_FireCatTheatre POI` and the action
label `WizardPOI_00000010`. The installed English `WizardPOI.lang` maps
that label to **Fireglobe Theatre**. The neighboring Forlorn Tower record
uses the same field layout and links to `WizardPOI_00000009`.

The Fireglobe record carries the `Sphere` tag and a candidate center at
`(-24461.869, -5977.238, 30.120)`. The next size field decodes to `2234.165`.
The center is 395.25 units from the separate sigil placement candidate.
The POI supplies a named area cue. Entry to the theatre still needs evidence
from the sigil, the zone load and a fresh interior observation. The effective
volume size and runtime event behavior have yet to be verified.

Two read-only runs of `.local/quest-fireglobe-poi-probe.py` produced identical
receipts. The primary `.local/quest-fireglobe-poi-candidate.json` has SHA-256
`63b82fcd0ff7dddef6cef0458ed383fccdd6a0a88eaacede9a8fa5c99d6a6662`.
All 16 focused placement and geometry tests passed. Wizard101 was closed.
No input was sent and no route was enabled.

## Arrival markers in both zones

Each destination archive contains a complete named arrival-marker record
with a position and a candidate heading field. The interior marker named by
the inbound transfer is `Target (Street5 FireTheatre Entrance)`. The street
marker is `Target (FireTheatre Street5 Exit)`. The decoded street position
agrees with the historical return within 0.001 units, and its heading field
agrees within `8 × 10⁻⁹` radians at the precision of the retained values.

| Arrival zone | Position (X, Y, Z) | Candidate heading | Nearest vertex and 3D gap |
| --- | --- | ---: | --- |
| Theatre interior | 22.181, −2209.760, 2.005 | −3.129117 | 34, 248.98 units |
| Firecat Alley | −24084.961, −5996.099, 31.026 | −1.571828 | 131, 242.18 units |

The records supply candidate post-load landmarks. A live transition still
needs a fresh destination observation and a settled pose. The archive
markers supply no measured spawn variation or verified connector.

Two runs of `.local/quest-fireglobe-arrival-probe.py` produced identical
receipts. The primary `.local/quest-fireglobe-arrival-candidate.json` has
SHA-256 `d17a6d5cb3fcef85b252d5ae8c907a1feaf92000fae66f1eeec277ada9c50731`.
Both isolated records decoded and all six malformed or duplicate variants
were rejected. All 15 existing placement and route tests passed. Wizard101
was closed, with zero game inputs and zero new bindings.
