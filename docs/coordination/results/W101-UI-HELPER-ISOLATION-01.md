# Separate the Wizard101 UI helper

The UI-tree worker loaded the standalone loading adapter as a helper.
Adding a combat observer changed the standalone worker hash and left the
UI-tree worker expecting the previous bytes. Native admission could pin
the new standalone worker while the Python UI-tree worker rejected it
at startup. This blocked evidence reads used by native Idle and routine
finalization.

The UI worker now imports `tools/w101_ui_common.py`. It contains the
request validation, target identity, source verification and clock code
from the previously pinned helper at `e8c7fc9`. The UI worker and native
host require the same helper digest. The scheduler records that digest
on each UI request and nested readers recheck it under the same owner.
Travel and navigation requests that use standalone loading also retain
the existing standalone worker pin. UI-only reads no longer depend on
that file.

This source change leaves the optional combat field reader at its
existing review pin. That file has a separate mismatch. Its field and
pose paths still require review before live use. The standalone combat
observation reported `PatternFailed` in Claude's recorded diagnosis.
That report does not qualify a combat observation or a live hook fix.

The Python UI-tree run passed 83 of 85 tests. The two errors are the
standalone optional combat decoder pin check and the pose loader that
depends on it. The new UI-helper test passed with a different standalone
worker file in place and rejected changes to the actual helper. Black
and Python syntax checks passed. No live game input was sent.

All 25 standalone adapter tests passed. The final native pass ran 4,018
tests with warnings treated as errors, including helper file replacement
and separate loading-worker pin coverage. Scoped whitespace and analyzer
checks passed. The full receipt is `.local/w101-ui-helper-isolation-final.trx`.
