# Card observation subscriptions

The deck host's `snapshot` command lists the union of the current cards' requested fields, unavailable fields, context groups and optional readers. Conditions, filters and explicit `DataRequests` contribute to that union. Quest and Battle also declare implicit inputs in `CardScanDemand`. For a quest, the current zone is `area`, the destination is `quest.area`, and the nearby prompt is `ui.interactionTitle`. A fresh defeat objective requests combat and resource previews. The connected session determines which readers can run.

Use the read-only deck-host command `tree-snapshot` to inspect the latest shared deck observation. Its reference identifies the operation and sample timestamp. Its nodes preserve the reader's parent indices, visibility flags and branch omissions. Indices are local to a sample. A null node array means the exact sample was unavailable. Use the observation timestamp when deciding freshness. Reading the snapshot does not initiate a capture.

Each archived tree represents the branches the installed reader observed. Private, invisible and context-specific branches can be omitted. Established facts continue to drive card eligibility. A raw node by itself does not confirm arrival, spell playability or quest completion.
