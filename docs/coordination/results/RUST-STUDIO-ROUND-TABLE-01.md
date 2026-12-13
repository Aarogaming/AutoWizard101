# RUST-STUDIO-ROUND-TABLE-01

Workstream: CORE-KNOWLEDGE. Owner: Codex QC. Status: needs integration review.

## Native first slice

The Rust Studio preview has a dockable Round Table pane alongside Operations.
Open the Round Table tab and select Connect / refresh. The preview bootstrap
supplies http://127.0.0.1:31492 by default; use
`--round-table-endpoint http://127.0.0.1:PORT` for another explicit loopback port.
No game attachment or browser is required. No service, game or model is started.

The pane reads existing discussion and older pages, displays self-reported author
labels and unverified evidence text, and distinguishes service intake state from
this pane's read-only capability. It cannot post, approve, claim work or dispatch
an action. No production dependency was added. Each project retains its own
environment, contribution process and authority.

## Resource and identity boundaries

The bootstrap owns worker creation and monotonic time. The library receives
those collaborators explicitly. Only one request is in flight, including while
a changed endpoint invalidates its response. Generation exhaustion fails closed.
Session rollover and inconsistent pagination cannot silently combine histories.
The discussion stays global; workspace changes never relabel its authorship.

The reader accepts only an explicit IPv4 loopback HTTP origin with a port from
1024 to 65535. No DNS/proxy/redirect or write method is used. Requests have a
three-second total clock budget, 8 KiB header validation, 2 MiB response body
limit and 64 entries per page. At most 1024 entries remain in the pane; source
history is never trimmed. Token fields are discarded during typed parsing;
parser diagnostics are fixed strings and raw response bytes are not logged.
Cached content is visibly marked after failed/pending reads with its source and
age. Entry and evidence contents render as plain text with no automatic links.

## Verification evidence

Complete command output is retained under the existing QC chat visualization
root, in round-table-verification (see the accompanying coordinator handoff).

- `cargo test -p maelstrom-ide --lib round_table::tests --offline --locked -j 2 -- --test-threads=1 --nocapture`: exit 0; 10 passed, 1 optional live test ignored.
- `cargo test -p maelstrom-ide --all-targets --offline --locked -j 2 -- --test-threads=1`: exit 0; 56 library tests passed, 1 optional live test ignored; 2 preview and 3 layout tests passed.
- Explicit ignored native adapter probe: exit 0; 345 unique retained entries read through the Rust adapter, no board contributions.
- Full-dependency strict Clippy: exit 101 in maelstrom-core with 26 diagnostics outside this change; this is not a passing whole-dependency lint result.

IDE-only strict Clippy (`--no-deps`) also exited 101: 11 library diagnostics
and 19 library-test diagnostics in existing modules and existing library code;
no diagnostic named the new Round Table module. This does not establish a clean
IDE lint result. The coordinator instructed retaining both lint failures and
not widening repairs or suppressing warnings.

Exact-scope gate output is retained with this handoff; a full-head gate has not
been run for this uncommitted change. No independent acceptance, installed application update or
live game qualification is claimed.

## Prerequisite preservation

Operations was separately checkpointed at
55a175d28b8139ac3e9949db67afe0e0b05a25a2 before this integration. Its explicit
configuration/executor repair and corrected pane tests are preserved. The
coordinator registered and transferred the exact paths before edits; unrelated
dirty source and staged deletions were excluded. No shared branch rebase occurred.

## Handoff and rollback

The coordinator checks source scope, retained command results and actual gate
outcomes before acceptance/release. Disable or revert only this pane's module,
bootstrap configuration and layout additions to roll back. Preserve Operations,
all board entries and the optional browser client. Native composing and backend
replacement remain separate tasks with their own recovery contracts.

What this evidence does not prove: installed UI rollout, visual acceptance on a
real desktop, autonomous actions, authenticated discussion authorship, a passing
whole-dependency Clippy run, or Aaroneous component graduation.
