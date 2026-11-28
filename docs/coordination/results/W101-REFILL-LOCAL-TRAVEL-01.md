# Local Travel card at the Bastion Mini Game Sigil

The CLI and Job Deck now prepare a saved Travel card through the same factory. A card with `travelMode: walk` selects named navigation. World Gate cards keep their existing handler. The CLI previously tried to find a World Gate when given the Mini Game Sigil card.

When the named walker starts on the previously measured final approach to the sigil, it can resume that segment. Two settled, owner-bound Bastion readings must agree, and both must show a clear scene without an interaction prompt. The start must lie within 160 planar units of the segment endpoint, within the measured corridor, and within 13 units of its floor height. Other approaches still use their own route checks.

The supervised test started at (-19.29, -1749.56), finished at (13.18, -1745.21) and measured 32.8 planar units of movement. Six consecutive observations reported Mini Game Sigil. The walk's final Idle check exhausted its observation budget, so its receipt is Interrupted. A subsequent game-only capture showed the native Idle banner, and the next Fairgrounds session recognized the selector. Potion gains are verified separately.

The worktree receipts are under `.local/potion-visit-20261128-0819`. See `walk-final-leg.json`, the linked `bastion-return.json` and `at-prompt-2.json`. The focused suite in `final-approach.trx` passed 111 tests, including the observed starting position, an adjacent off-route point, the wrong floor height, and a distant point on the same line.
