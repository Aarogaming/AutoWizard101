# PROP-RESIDENT-RUNTIME-01 — the Maelstrom data service as the single source of truth

Status: proposed (2026-12-02). Author: Claude, at the owner's request. Not approved for build; grants no live authority.

## Owner request

> "Allow a multi-reader system. Set it up so Maelstrom is more of an active runtime, and the intersection of a capture, reading a raw stat, etc., is just a command against an already running program. It runs and collects data in the background until it's triggered to start player/user emulation."

> "Multi-client and open data access… the Maelstrom data service collects and registers/broadcasts all of the data it has available via like a MCP, API, IPC, or other. Data-on-demand, with one source of truth."

> "It should broadcast, whether it's to a local consumer, or maybe we want to have an external logging and monitoring set up in the future. Our system shouldn't care where the data is going, more so that it's making what it can gather."

## In one paragraph
A running Maelstrom owns every collector. Collectors publish only into the data service. The service keeps a catalog of what it can provide, broadcasts it and serves it on demand to any number of consumers, without knowing or caring where they are: IPC, an API, MCP, in-process calls or a sink added later, and every surface returns the same record. Acting in the game is one more request to the same running program, handled separately because it needs the single input owner.

## Where the code stands (HEAD `4ec444bd`)

| Fact | Evidence |
| --- | --- |
| A six-domain store with topic filters, revisions and a Rust data server exists. | `data_service.rs`, `data_server.rs` |
| `4ec444bd` added adapter snapshot ingestion with receipts and absent-provider `unknown` handling. Outside tests, nothing calls `ingest_adapter_snapshot` yet. | search of `crates/` |
| The loopback broadcast server is only started by tests. | `LoopbackBroadcastServer::bind` callers |
| The Rust MCP host does not read the data server. | no reference in `mcp_host.rs` |
| The Rust pipe host loads knowledge and publishes recorded observations into it. I found no pipe command that returns domain snapshots, and `evaluate-sensors` results are returned to the caller without being published. | `deck_pipe_server.rs` |
| It is fed by the platform runner and the FFI bridge. C# keeps its own `MaelstromDataHub`. So there is more than one store. | `platform_runner.rs`, `maelstrom-ffi`, `ProjectMaelstrom/.../Data/` |
| `operations\scheduler.lock` is exclusive for a scheduler's lifetime. On 2026-12-02 a running deck host made a read-only CLI observation fail with "file in use". | `operation_scheduler.rs`, `OperationScheduler.cs` |
| Pipe hosts serve one request at a time, and the Rust host has a single capture session that any client can replace or close. | `serve_named_pipe_loop`, `capture-open` / `capture-close`, `JobDeckHost.ServeAsync` |

Codex's [RUST-OCR-SUBSCRIBER-QUAL-01](../results/RUST-OCR-SUBSCRIBER-QUAL-01.md) (`361c89a9`) also reproduced two gaps this design must close: a duplicate or older observation is accepted and can overwrite current state, and loading a nonexistent workspace reports success and drops the loaded knowledge. The first is fixed per game process and window in `26dfb7d5`; session epochs and per-source slots are still design work. The second is open.

## Design

```
 collectors (one per source per game client)         clients (any number)
 window frames · sensors · OCR · UI tree             CLI · Studio · agents · scripts
 audio · memory/telemetry adapters · knowledge          │ IPC pipe · local API · MCP · in-process
 recordings (replay namespace) · scheduler receipts     │
            │ publish                                   │ catalog · get · sample · subscribe
            ▼                                           ▼
        ┌──────────────────── Maelstrom data service ────────────────────┐
        │  registry (catalog) · current state · bounded history          │
        └──────────────────────────────┬─────────────────────────────────┘
                                       │ read by the verifier and decision code too
                        act requests → scheduler → single input lease → game
```

### 1. One source of truth
Collectors write only to the service. Decision code, verifiers, Studio and external clients read only from it. A response to `evaluate-sensors` or any capture command is a view of a published record, never a private result. The C# hub becomes a client of the Rust service at cutover; no new C# features.

### 2. Registered and discoverable
Every collector registers its facts: key, type, unit, domain, target, how it is obtained, cost, refresh mode (continuous, on demand, static), required permission, and the builds it is reviewed for. `catalog` lists all of it with current availability, including *why* something is unavailable.

### 3. One record shape everywhere
`{ key, value | unknown(reason), target_session, source, sequence, captured_at, age, build_hash, confidence, namespace(live | replay) }`. Sources that disagree stay visible as separate observations plus a stated conflict. Ordering is scoped to provider, target and session epoch; older or duplicate arrivals change nothing and notify no one. A knowledge reload is validated in full before it replaces what is loaded. Absent never reads as `false` or `0`.

### 4. Data on demand
| Verb | Meaning |
| --- | --- |
| `catalog` | what exists, for which game client, and its availability |
| `get` | current record, optionally with `max_age` |
| `sample` | make the collector produce a fresh one; concurrent askers share it |
| `subscribe` | topic stream with a bounded queue per client; a slow client loses only its own updates, and is told how many |
| `since` | records after a sequence number, within a bounded history |

A `get` that cannot meet `max_age` triggers one sample or returns `unknown(stale)`. Collectors with no subscriber and no pending request stop.

### 5. Broadcast first; surfaces and sinks are thin adapters
The service publishes every record to its subscribers and has no notion of destination. Named pipe (primary IPC), a streaming API, MCP resources and tools, and in-process/FFI calls use the same five verbs. A sink (file log, external logging or monitoring, a dashboard) is just another subscriber: adding one changes no collector and no core code. Each sink has a bounded queue, reports what it dropped, and can fail or disconnect without slowing collection or other consumers. A parity test asserts identical records across surfaces.

### 6. Multiple game clients and multiple consumers
Every fact is keyed by a target session (process, start time, window, build). Several game windows can be observed at once; consumers pick targets explicitly and records never cross sessions. This extends `MultiWindowEncounterArbiter` identity rules to the data layer.

### 7. Open to read, single owner to act
Any local client may read without taking a lock. Clients cannot write observations: only registered collectors publish. Acting is an `act` request routed through the existing path (permission, target identity, countdown, input lease, verified postcondition, cleanup). One physical input owner regardless of how many game clients are observed. Pause and stop are handled ahead of queued work. The resting state is Observe, and collection continues while acting so verifiers and readers see the same records.

### 8. Where the limits sit
The core does not filter by destination. The limits are applied where data is made, and where control comes in:
- **At the collector:** chat, whisper, friend, login, account and guild data are never gathered (the `PRIVATE_BRANCH` filter in `w101_ui_tree.py`). What is never collected can never leak through a sink.
- **Outbound is not inbound:** a sink or network surface receives data only. It accepts no `act` request unless that is separately designed and approved.
- **Reach is a sink's setting:** local IPC is on by default. A surface or sink that listens on or sends to a network is switched on explicitly by the owner and authenticates its peer. None is built by this proposal.
- **The game's servers are the hard line:** nothing in Maelstrom sends packets to Wizard101's servers or alters what the client sends them, and nothing moves the wizard except native input and game-supported travel (walking paths, teleporting to a friend, social teleport). No coordinate teleport, flight or speed changes. Owner clarification, 2026-12-02: this is what the "sends no data to any server" condition in the W101 exception is about; it does not restrict where Maelstrom's own collected data is broadcast.

### 9. Hooks
Pixels, OCR and audio can collect continuously. Hook-backed collectors (UI tree, memory telemetry) are enabled explicitly, have one installer, keep their per-build review gates, and are restored and verified on stop, loading, target change, exit and crash recovery. Pose and combat context stay off on `12fe6958`.

## Build order and evidence gates (offline until phase 5)

| Phase | Change | Passes when |
| --- | --- | --- |
| 1 | Registry plus `catalog`/`get`/`since` on the Rust pipe; sensor and capture results published first, returned second | `evaluate-sensors` and a following `get` return the same record and sequence |
| 2 | Concurrent serving; shared reference-counted collectors; `sample`/`subscribe` | two clients read while a third stalls; one client's close leaves another's capture running; stale and duplicate observations are rejected |
| 3 | MCP and loopback surfaces; CLI observation forwards to a running instance | surface parity test; the "file in use" case returns data |
| 4 | `act` routed from any client; C# hub reads the Rust service | second act is queued or refused with the owner named; stop preempts; disconnect leaves cleanup verified |
| 5 | Codex live qualification, Observe first | several readers agree on one live record; zero inputs; hook restoration verified; idle CPU, memory and handles measured over a stated duration |

## Scope and overlap
Consumers move to the service one at a time, after agreeing with the current C# and Python providers on facts and identity across live, missing-provider and reconnect cases (Codex's handoff). Extends `PROP-M2M-BUS-01` (transport) and the categorized data service; uses released `PROP-DURABLE-SCHED-01`; network surfaces and external sinks follow `PROP-SEC-01`. No new production dependency is assumed; a local HTTP crate, if wanted, needs the 4-vector verdict.

## Owner decisions
Settled 2026-12-02: the service is destination-agnostic, so local and future external consumers use the same broadcast.

1. May a hook-backed collector stay installed continuously? Recommendation: not yet; open short shared windows on demand and revisit with phase 5 measurements.
