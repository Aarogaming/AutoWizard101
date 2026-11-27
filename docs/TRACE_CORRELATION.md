# Trace correlation format (2026-11-26)

One trace covers a whole routine: observe → perception → decision → dispatch → outcome → cleanup.
Each step is a span. The same `traceId` appears in C#, Rust and Python receipts; `spanId` /
`parentSpanId` reconstruct the chain. IDs are opaque correlation values, not secrets or authority.

## Format
- `traceId`: 32 lowercase hex characters (128-bit), generated once per routine run.
- `spanId`: 16 lowercase hex characters (64-bit), unique within a trace.
- `parentSpanId`: 16 lowercase hex or null for the root span.
- `operationId`: existing operation/job ID, kept separately.
- `source`: emitting component (`host`, `platform`, `tools`, `bridge`).
- `startedUtcTicks` / `startedEpochMs`: host clock at span creation; never mixed across clocks.

## Rules
1. A child span inherits `traceId` and sets `parentSpanId` to the creator's `spanId`.
2. Invalid/missing IDs fail closed: no receipt is fabricated with a guessed trace.
3. Trace IDs never grant capability; `WriteCapability` still gates every dispatch.
4. Persistence is append-only and bounded (doctrine journal / operation receipts / backend adapter).
5. No live client, network call or process read is needed to create or validate a trace.

Claims: `TRACE-CORRELATION-01`.

## Receipt adoption — DONE (2026-11-26)

`OperationRequest` carries optional `TraceId`/`SpanId`/`ParentSpanId` (omitted from JSON when
null); `AttachTrace` sets them from a `TraceContext`. The scheduler journal therefore records
the same IDs in admission and receipts — a run chain can now be reconstructed across C#/Rust/
Python receipts. 5/5 trace tests; 524 operation/journal/trace/doctrine tests green. No live calls.
