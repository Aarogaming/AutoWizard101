# Bastion motion calibration

The named Mini Game Sigil card accepted Luke's verified settled pose outside prompt range. Forward movement from native Idle moved him about 154.7 planar units. Two consecutive reads saw the sigil prompt, and the final stationary read retained the prompt with native Idle true. The scheduler receipt is in `.local/motion-direct-departure-01/recovered.json`.

A separate backward pulse measured 162.6 units from Idle. Direct turns changed yaw. An earlier approach corrected a 24.8-degree heading error and advanced about 194 units. See `.local/motion-offheading-20261127-000633/return.json`. During direct-departure testing a pose read timed out after a confirmed turn. The route now refreshes a timed-out read when observer cleanup and hook restoration are confirmed. The recovery trial started from independently verified Idle.

The staged build passed 120 focused tests. This qualifies the short observed approach. Continuous multi-waypoint steering and low-latency pose sampling remain open.
