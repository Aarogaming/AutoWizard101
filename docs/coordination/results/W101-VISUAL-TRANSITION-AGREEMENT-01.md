# Visual evidence after a Wizard101 transition

The earlier Bastion wake receipt shows why a recent capture timestamp does
not establish that the visible scene changed. All six post-wake images
repeated the old Idle banner while the UI tree reported Settings. The last
read of that session showed a blank game area and the same Settings state.
The interactive Windows lookup during this pass confirmed the same process
and window were still present. No further live input was sent in this pass.

The Idle reader now keeps the state unknown when the UI tree reports awake
while the visual reader still identifies the Idle banner or game menu. It
also withholds an Idle claim when the visual reader identifies a menu while
the UI tree reports Idle. The test simulates both post-wake possibilities
from the recorded failure: a menu in the tree and an awake tree. Both
replay newer, identical visuals and send only the original simulated wake.

For Sorcery Stones, two reads of the same image digest no longer qualify as
independent evidence for the rising board, even if their timestamps and
reported grid origins differ. The positive replay still uses two distinct
source images and the post-swap gate still checks the owned receipt,
predicted clear, and score increase. Current-client play remains unqualified.

The warnings-as-errors build and scoped formatting and analyzer checks
passed. All 92 focused tests and 3,886 full native tests passed with archived
Sorcery Stones and battle replay enabled.
Receipts: `.local/w101-transition-agreement-focused.trx` and
`.local/w101-transition-agreement-full.trx`.

The final read-only probe still saw a Settings UI tree and produced the
same blank image digest as the prior probe, with a 155.5 ms capture age.
Cleanup was confirmed and zero inputs were sent. No upkeep was attempted.
Receipt: `.local/w101-transition-agreement-readonly-6d9fbc46/observe.json`.
