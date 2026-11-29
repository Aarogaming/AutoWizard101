# From Red Rosa to the Imported Tuna Crates

Luke's Harbor recording contains two stable tracked objectives. The old progression adapter correctly identified Red Rosa, then interpreted “Dump Imported Tuna Crates in Walruskberg Harbor” as an NPC conversation. It used the entire sentence as the target and substituted the current zone when the structured quest area was missing.

The Wizard101 adapter now publishes the named object and its area for `Dump` and `Use`. The progression card passes those fields to the existing Rust `InteractGather` strategy and the navigation planner. An explicit object counter that reaches its required total makes progression wait for the journal to change. A missing count stays absent from the parsed intent. The Rust progression model retains its existing one-step default for an uncounted objective.

| Archived observation | Samples | Updated projection |
| --- | ---: | --- |
| Talk To Red Rosa in Walruskberg Harbor | 5 | Navigate to Red Rosa for dialogue |
| Dump Imported Tuna Crates in Walruskberg Harbor | 18 | Navigate to Imported Tuna Crates for object interaction |
| No stable tracked objective | 206 | No quest target supplied |

The 229 samples come from one teaching run. All 18 crate samples changed classification. The five Red Rosa samples and 206 without a stable objective retained their results. The Rust comparison used neutral vitals and no detours to isolate the journal decision. The recorded tracker contained no crate counter. Counted completion, conflicting names, and a route starting in Bastion were exercised separately as regression cases. The recording does not establish a route to an individual crate, a successful interaction, or quest credit for dumping one.

## Evidence

The source is the `operations/*/ui-observations.jsonl` collection in `.local/harbor-bypass-20261127-021228` in the main recording archive. Two reproducible examples:

- The Red Rosa objective is stable at line 8 of `2153e9934e0a4dc6a89c673792bc7f6b/ui-observations.jsonl`. SHA-256 is `648250b14bfde6989114e7468eb89ce79010b06cd2135a96cd2c3cee0587eb5f`.
- The crate objective is stable at line 13 of `30280c7ef1484f1ab6018deb85b57564/ui-observations.jsonl`. SHA-256 is `f264efd914264537ba6d56834dfa03e311de83d304bf51cc46dc7895ca7ebbc2`.

This worktree's `.local/harbor-object-replay-20261128` holds the per-line `before.json` and `after.json`, the Rust decisions in `rust-replay.json`, and the native test results in `harbor.trx`. The regression test runs the recorded facts through the data service, the `progression.evaluate` capability and the navigation request builder.
