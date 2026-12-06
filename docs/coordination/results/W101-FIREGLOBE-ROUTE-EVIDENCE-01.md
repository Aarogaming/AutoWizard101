# Fireglobe Theatre route evidence

November 20, 2026. The saved Quinn objective is `Go To Fireglobe Theatre in
Firecat Alley`. The decoded master zone map yields this candidate sequence
from a supplied Commons start.

**Commons → Shopping District → Olde Town → Firecat Alley → Fireglobe Theatre**

The first three links agree with the earlier native static planner. The master
map also has direct edges in both directions between Firecat Alley
(`WizardCity/WC_Streets/WC_Firecat`) and the theatre interior
(`WizardCity/WC_Streets/Interiors/WC_Firecat_Theatre`). The five-zone route is
derived from the archive, with zero coordinate bindings.

The imported `WC-FIRECAT-MAIN-006` quest template names the theatre interior as
the starting waypoint goal and marks it as a zone-entry goal. The imported
Firecat Alley transfer record separately associates `TeleportSigil_ FireGlobeTheater`
with the same interior and a named interior arrival marker. The reverse
transfer supplies a position in Firecat Alley. That position describes where a
wizard arrives after leaving the theatre. The exterior entry trigger position,
its approach corridor, and the current quest state still need verification.

The receipt at `.local/quest-fireglobe-route-evidence-01.json` records hashes of
the five inputs, the decoded topology member hash, and the imported snapshot
commit `a0da1d1374f3911ca79e4a92b245473cb1505593`. Six existing zone-route tests
passed, and the receipt checks verified both directions against the retained
map. Wizard101 was closed. No game input or production binding occurred.
