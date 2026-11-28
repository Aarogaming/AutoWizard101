# Dance runtime and offline verification — task 82

Coordinator checkpoint on 2026-11-19 on `maelstrom/rust-architecture-v1`, based on `da407e1` plus the scoped working tree repairs below.

## Test host and focused checks

The paired VSTest host log records `SocketException (10013)` in `TcpClient.CompleteConnectAsync` on the local loopback connection. The outer trace waited in `WaitForRequestHandlerConnection`. Retrying in a runner context with local IPC available passed 41 focused tests. If this signature recurs, check the paired `*.host.*.diag` before changing test code or increasing the wait.

Final check after the source repairs:

```powershell
$env:DOTNET_PROCESSOR_COUNT='2'
$env:VSTEST_CONNECTION_TIMEOUT='15'
dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~PetDance|FullyQualifiedName~CardPrototypeTests|FullyQualifiedName~RustDanceParityTests|FullyQualifiedName~W101DanceEntryContextTests' --results-directory .local/diagnostics --logger 'trx;LogFileName=dance-workshop-2ca12400.trx'
```

701 passed, zero failures or skips. Scoped whitespace and analyzer checks passed. Scheduler tests exercise the complete visit, rejection paths and cleanup with fixture observations. See [Card Workshop fit](CARD-WORKSHOP-FIT-81.md) for rendering evidence.

## Verified connections and repairs

- The native scheduler owns the visit and invokes the specialist in the same job. The production observer now measures capture age after the frame read and rejects missing, future or expired timestamps. It forwards the return to Pavilion cue after specialist completion. The visit graph independently requires the accepted no-feed Finish receipt before opening the Idle menu. The added coverage uses controlled frames and a mock specialist.
- A rebuilt C# host launched with a fresh disconnected root. The native CLI, Python deck client and Rust bridge all received schema-1 success for `capabilities`, `catalog`, `state` and `snapshot`. All three received the same catalog. The Python MCP capability tool returned the native catalog from the same host. The host exited 0 via its stop file. Receipts are under `.local/dance-bridge-bd26d0f8/`.
- Both C# and Rust passed the shared Dance replay corpus. `cargo test --offline --locked -j 1 -p maelstrom-fallback --test dance_parity --test native_bridge --test busy_pipe` passed 25 tests. Python `unittest discover -s tools/tests -p <pattern>` passed 86 tests over `test_maelstrom_mcp_server.py`, `test_compare_pet_dance_replay.py`, `test_detect_pet_dance_audio.py` and `test_analyze_pet_dance_audio.py`.

## Terminal capture cleanup

The menu observer can reopen after the specialist closes its own capture. The visit now closes that observer before reporting its terminal result. Cleanup also runs after cancellation and uses the existing three-second capture cleanup budget. A failed or timed-out close reaches the scheduler's `CleanupFailed` path and recovery hold. The focused command above with filter `FullyQualifiedName~PetDanceProductionRuntimeTests|FullyQualifiedName~PetDanceScheduledVisitTests` passed 47 tests, including regressions for awaiting close after cancellation and propagating a failed close. Scoped whitespace and analyzer checks passed. Receipt `.local/diagnostics/dance-terminal-cleanup-7ba8a0e2.trx`. These tests used an injected capture close.

## Before a live sigil visit

All three clients reported `w101.pet.dance` as preparation only. `JobDeckHost` creates its catalog without a Dance runtime factory. `PetDanceScheduledVisit.PrepareProduction` exists and its runtime recognizes the result modal after specialist completion. An admitted entry energy policy and a visible countdown with confirmed control ownership still need integration. The current gate accepts only Wizard City at 1282×760 game client geometry. The 720p Workshop check is a separate UI measurement. Rust has read-only host and sequence parity evidence. Native C# remains the execution owner.

Connect those gates offline before the one-visit trial at the Wizard City sigil. The trial needs a fresh result frame, a no-feed exit and independently verified native Idle. This checkpoint used a disconnected host and fixtures.

## Native deck, countdown and energy wiring

This follow-up wires the factory described above. The deck host registers
`w101.pet.dance` and requires a connected, explicitly opted-in session, a
fresh deck observation of that exact target, one run and one attempt, and a
positive card energy cap. Saved cards remain configuration. Session permission
and the shared scheduler lease are separate checks.

The W101 adapter assembles existing components. The shared control scope
owns foreground checks, takeover, the visible countdown and shutdown. The
visit graph decides what to propose and validates dispatch receipts. The
reviewed reader reports the exact prompt and menu energy values. The energy
policy compares those values with the configured cap and checks expiry again
at Play. The specialist consumes the same lease. A level click releases first,
then clears the hover so the next capture can confirm selection. The geometry
check separates the 1282×760 captured image from the client rectangle used by
the countdown and input.

The focused C# suite passed **767** tests with zero skips or failures. The
command in the prior section was run with filter
`FullyQualifiedName~PetDance|FullyQualifiedName~W101PetDanceCard|FullyQualifiedName~JobDeckHostTests|FullyQualifiedName~RustDanceParityTests|FullyQualifiedName~W101DanceEntryContextTests|FullyQualifiedName~CardPrototypeTests`.
Receipt `.local/diagnostics/dance-deck-d6de9d61.trx`. Scoped whitespace and
analyzer checks passed. The first integration run failed one fixture because
its card ID was not a GUID. The corrected fixture also supplies simulated
fresh facts to reach the disconnected session gate.

Rust `cargo test --offline --locked -j 1 -p maelstrom-fallback --test dance_parity --test autonomy_replay_tests`
passed four checks. The shared sequence replay agreed on cues, proposals and
rejections over **15 scenarios and 390 observations**. The tests cover the
sequence contract. The full visit, including countdown, energy, no-feed exit
and native Idle, remains a separate client qualification.

The active game was left alone. For the later trial, verify that the live
sigil title and displayed energy labels match the candidate reader and that
the capture geometry is supported. The current wiring targets an awake
Wizard City sigil or its matching instructions panel. This is a source-test
path using pinned references in the connected workspace. Packaging and
additional arenas or settings variants remain follow-ups.

## Disconnect during menu observation

The scheduled Dance runtime checks the existing inactivity-dialog vocabulary
before accepting visible Idle, entry, or postgame cues. On a match it stops the
visit, saves `dance-disconnected.png` with the operation report, and uses the
existing cleanup path. It sends no reconnect or Idle key from that state.

The synthetic disconnect-over-Idle regression failed before the change. The
repaired test retains a frame, and a scheduler rehearsal recorded one cleanup
and zero actions. The shared OCR test also replayed both saved Wizard101
disconnect frames. All 64 focused tests passed, along with scoped formatting
and analyzers. Receipts `.local/diagnostics/dance-disconnect-before.trx` and
`.local/diagnostics/dance-disconnect-verified.trx`. This qualifies the menu
reader in replay. A disconnect during active Dance gameplay remains untested.
