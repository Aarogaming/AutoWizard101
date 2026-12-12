# Agent Autostart & Bridge Plan (2026-12-11)

Owner decision: agents should use Maelstrom without per-run babysitting. Launch path: **per-user Startup-folder shortcut**, not Windows Task Scheduler. Task Scheduler remains forbidden by `AGENTS.md` and `docs/OPERATIONS_GUIDE.md:11`; this plan does not amend that rule.

This document records the build order. It is not evidence of a live install, a running host, capture, input, or agent access.

## Target topology

```
owner logon (WinSta0\Default)
  -> Startup-folder launcher (maelstrom-startup)
     -> maelstrom-runner --serve-pipe <data_root> --stop-file <stop> [--with-ll-hooks]
        -> RustJobDeckHost (single owner, lease, hard stop, cleanup receipts)

agent session (restricted)
  -> authenticated loopback MCP bridge (host-side)
     -> MaelstromMcpServer privilege ceiling (Observe default, Propose by task, Actuate owner-scoped)
        -> same RustJobDeckHost pipe calls, executed in the interactive session
```

## Why the bridge is required

`--serve-mcp` already exists (`runner_main.rs:517-536`) and defaults to Observe, but its live tools open the named pipe from the MCP process (`mcp_host.rs:1136,2195`). A restricted agent session gets Windows error 5 on that open; the receipts in `QUALIFICATION-MASTER-PLAN-20261211.md:427,482,538` and `W101-DANCE-ENTRY-ENERGY-A1.md:7` record the same boundary. Therefore the MCP endpoint must run **inside the interactive session** and be reached by agents through an authenticated loopback channel.

## Existing pieces to reuse, not duplicate

- `McpToolPrivilege` (`mcp_host.rs:40-88`): Observe / Propose / Actuate ceilings; `send_deck_pipe_command` is Actuate.
- `PROP-TRAY-SUPERVISOR-01` (`PROPOSED_CHANGES.md:1103-1107`): tray status, verified shadow-binary staging, `host-reload`; built offline.
- `remote_gateway.rs:1-13`: paired tokens, constant-time auth, privilege ceilings, loopback/private-LAN bind, local human takeover/hard-stop supremacy; built offline. External TLS listener is still deferred pending a 4-vector verdict.
- In-process `OperationScheduler` / `W101AccountScheduleRunner`: recurring work, no second scheduler.
- `host-reload` (`deck_pipe_server.rs:10137-10166`): build swaps without killing a live lease.

## Ordered phases

### Phase 1 — Startup launcher (this change)

Pure Rust helper in `tray_host.rs` plus `maelstrom-startup` binary. It renders and installs a `.cmd` in the current user's Startup folder that launches `maelstrom-runner --serve-pipe ...` in `WinSta0\Default`. No Task Scheduler, no COM, no new dependency, no live launch. Refuses to overwrite a differing existing script unless explicitly replaced. Tests cover rendering, path, verification and refusal.

Gate: `cargo test -p maelstrom-platform --test startup_launcher_tests`, rustfmt, staged gate.

### Phase 2 — Tray supervisor binary

A real Win32 tray process that owns the host process, shows `TrayStatus`, and accepts `host-reload` only under the existing lease/actuator refusal conditions. Reuses `TrayHostController` and `stage_verified_shadow_runner`. Owner-scoped live cutover.

### Phase 3 — Host-side agent bridge

Serve `MaelstromMcpServer` from the interactive host/tray process over authenticated loopback, mapping each agent identity to `McpToolPrivilege`. Default Observe; Actuate only under a per-run owner scope. Reuse `remote_gateway` token/privilege policy. No agent opens the host pipe directly. Any listener crate needs a recorded 4-vector verdict.

### Phase 4 — Qualification

Offline: privilege ceiling tests, token rejection, loopback bind rejection of `0.0.0.0`/public WAN, replay equivalence, `cargo xtask gate --head --full`.
Live (owner-scoped): logon autostart, restricted agent Observe receipt through the bridge, takeover/hard stop, cleanup verified, zero input in Observe.

## What is not authorized by this document

Installing the Startup script on the real user profile, launching a live host, attaching W101, dispatching input, installing a driver, adding a scheduled task, or granting an agent Actuate privilege. Each needs its own explicit scope and gate.
