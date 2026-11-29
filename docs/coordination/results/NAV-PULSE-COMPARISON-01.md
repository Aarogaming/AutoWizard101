# One-pulse navigation comparison

Maelstrom CLI `navigation-probe` accepts `--key W-foreground` or `--key W-background` and `--pulse-ms 1..150` with the normal target identity and action opt-ins. Both require an awake wizard, the scheduler lease, a visible countdown and fresh scene checks. The background diagnostic requires another window in front and monitors keyboard takeover across windows. Normal navigation keeps its existing focus policy.

Each dispatched message is recorded in `pulse-messages.json` alongside the probe report. The timestamp and foreground handle are sampled before the synchronous window message. Acknowledgment measures message handling. Gameplay release requires independent motion observations.

The Bastion trials used 100 ms at 1280×720. Both messages were acknowledged in each trial. The foreground pair was 111.0 ms apart and the candidate planar displacement was 82.92 units. The background pair was 102.6 ms apart and displacement was 5931.12 units, including a separate elevation gain of 135.22. The background before/after samples spanned 15.07 seconds including the focus switch. The pose reader reports unqualified actor ownership. The trial cannot isolate when motion occurred or when the client stopped processing movement. Two earlier background admissions withheld input because W101 retained focus.

Evidence under `.local/pulse-comparison-01/`: fg.json, before-fg.json, after-fg.json, bg3.json, before-bg3.json, after-bg3.json, idle3.json, final.json. The last sample independently confirmed native Idle and unchanged post-trial coordinates in the same zone. Keep foreground walking as the default. Qualifying background navigation requires continuous pose samples surrounding key-down and key-up, plus a focus-switch-only control.
