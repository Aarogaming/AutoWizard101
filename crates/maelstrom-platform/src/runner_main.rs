//! `maelstrom-runner`: Native platform runtime runner and client autonomy daemon.
//!
//! # Safety & Operating Boundaries (`docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`)
//! 1. November 10 W101 Client Exception:
//!    - Process memory reads and user input dispatch are authorized strictly under the single scheduler/input owner lease.
//!    - Network manipulation (packet crafting/injection/interception) is EXCLUDED.
//!    - Installed on-disk game files remain strictly READ-ONLY.
//! 2. Inverted Safety & Focus Snap-and-Hold:
//!    - Enforces window focus lock; if focus stays lost past the grace window, halts and releases all keys.
//!    - Yields immediately upon sustained user takeover.

use std::env;
#[cfg(feature = "w101-builtin")]
use std::io::{self, BufRead, Write};
use std::path::Path;
#[cfg(feature = "w101-builtin")]
use std::sync::Arc;

use maelstrom_core::dispatch_supervisor::OperatingMode;
use maelstrom_core::normalized_interaction::{InteractionViewport, NormalizedInteractionScaler};
#[cfg(feature = "w101-builtin")]
use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
#[cfg(feature = "w101-builtin")]
use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};

#[cfg(feature = "w101-builtin")]
use maelstrom_platform::cli_session::CliSessionExecutor;

#[cfg(feature = "w101-builtin")]
use maelstrom_platform::deckbook_overlay::DeckbookOverlayCoordinator;
#[cfg(feature = "w101-builtin")]
use maelstrom_platform::focus_supervisor::{
    FocusSupervisor, FocusSupervisorConfig, InvertedSafetyPolicy,
};
#[cfg(feature = "w101-builtin")]
use maelstrom_platform::platform_runner::{
    MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig, PlatformRuntimeRunner,
};
#[cfg(feature = "w101-builtin")]
use maelstrom_platform::safe_input_actuator::{
    FailSafeInputActuator, MockRawBackend, SafeActuatorConfig,
};

#[cfg(all(windows, feature = "w101-builtin"))]
use maelstrom_platform::{WinScreenCapturer, WinWindowTracker};

/// Bootstrap wall clock for hosts that serve live `snapshot` replies.
fn unix_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(u64::MAX as u128) as u64)
}

fn print_help() {
    println!(
        r#"maelstrom-runner: Native Maelstrom Platform Runtime & Autonomy Daemon

USAGE:
    maelstrom-runner [OPTIONS]

OPTIONS:
    --title <TITLE>            Window title to track (default: WizardGraphicalClient).
    --mode <normal|safe>       Supervisory dispatch mode (default: normal).
    --ticks <COUNT>            Number of perception-decision cycles to run (default: 10 in dry-run).
    --tick-ms <MS>             Target frame-lock interval in milliseconds (default: 50ms).
    --dry-run                  Run offline using mock window tracking and simulated frame capture.
    --data-dir <DIR>           Required for a live run: holds the input owner's byte-0 lease.
    --repl                     Launch interactive CLI command/card REPL (supported offline and live).
    --combat-farm              Register and start the CombatFarmingLoop subsystem immediately.
    --focus-lock <BOOL>        Enable or disable active window focus snap-and-hold (default: true).
    --inverted-safety <BOOL>   Opt in to a backwards key pulse before halting on focus loss (default: false).
    --overlay <BOOL>           Enable secondary Wizard101 Deckbook HUD overlay (default: true).
    --track-hand <SAMPLES>     Offline: resolve hovered and selected cards across saved hand samples (JSON).
    --solve-causal <EDGES> --from <S> --to <G>
                               Offline: chain verified causal edges (JSON) from one state to a goal.
    --frame-digest <BGRA> --width <W> --height <H> [--against <BGRA>] [--tolerance <N>]
                               Offline: digest a saved raw frame, or compare two.
    --check-adapter <TOOL>     Report whether the UI-only Wizard101 policy admits a tool.
    --plan-zones "A>B,B>C"     Shortest directed zone path; needs --from <zone> --to <zone>.
    --frame-from-sensors '<json array>' [--tick N] [--wake-threshold N]  Fill the multi-radix frame from sensor readings.
    --marionette-matrix  Per-game attach verbs, their providing capability, and open gaps.
    --replay-trace <file.json>  Replay a recorded sensor trace through the frame, wake gate and failure diagnosis.
    --record-trace <session.json> [--out <trace.json>]  Convert a saved autonomy session into a replay trace (w101-builtin).
    --grid-diff <before.bgra> --after <after.bgra> --width W --height H [--roi x0,y0,x1,y1] [--threshold N]  Changed 64x64 luma cells between two saved frames.
    --diego-observe <PACK_DIR> <FRAME_PNG>... [--threshold <0.8..0.999>]
                               Offline: Dueling Diego example-based observer and scene tracker (Rust port of tools/diego_vision.py).
    --diego-pack <REPLAY_JSON> [--output <DIR>]
                               Offline: build schema-2 Dueling Diego recorded pack from saved replay (Rust port of tools/diego_game_pack.py).
    --diego-check-report <REPORT_JSON>
                               Offline: validate a Diego observer report JSON (<=256 KiB; counterpart to check_diego_report.py).
    --diego-report (--pack <PACK_DIR> --frame <FRAME_PNG> | --demo) --output <REPORT_JSON>
                               Offline: produce and atomically publish a single-frame Diego report (replaces tools/diego_report.py).
    --diego-tutorial-pack [--frames <DIR>] [--output <DIR>] [--annotations <JSON>]
                               Offline: build a reference Diego example pack from reviewed 648x400 crops (replaces tools/build_diego_tutorial_pack.py).
    --legacy-assets <anchors|rois|goals|wizwiki|import-wizwiki|placements|routines> ...
                               Offline: query retained ProjectMaelstrom UI anchors, HUD ROIs, W101GoalCards, WizWiki boss cheats (and KnowledgeDb import), W101FindPlacements, or RoutineGraphs.
    --plan-preview '{{"current":..,"goal":..,"actions":[..]}}'  GOAP plan preview (not executed).
    --resolve-control <label> --controls '[[label,[l,t,r,b]],...]' --size WxH  Click point for an observed control (candidate only).
    --transcribe-menu <bgra-file> --width W --height H --count N --model M  Read menu labels via a local loopback model.
    --cue-energy <wav> --hz F  Goertzel energy of one frequency in a saved 16-bit mono WAV.
    --audio-cues <wav> --cue id:target_hz:offband_hz:min_power:min_snr  Best cue match (repeatable).
    --flow-synthetic WxH [--shift PX] [--threshold PX]  Motion class on generated frames.
    --kinetic-replay N [--capacity C]  Replay N synthetic frames through a private bounded ring.
    --hdc-compare SEED_A,SEED_B  Bind two seeded hypervectors; reports fast path vs scalar.
    --packet-roundtrip slug,mode,meter,hash  Archive and validate a sidecar packet in memory.
    --loopback-line <text>  Carry one line through a private in-process local socket.
    --mint-trace <op> --source <s> --at-ms <ms>  Root and child trace IDs.
    --replay-clock "100:load;200:play" --pause-ms N --play-ms N  Gameplay pause clock replay.
    --challenge aphrodite|shane-vampire --arg <v>  Encounter challenge predicate (w101-builtin).
    --platform-tool <name> --input '<json>'  Offline pure tools: join-location, prompt-match, world-influences, route-validate, direction-heading, waypoint-feedback, keybind-import, qos-evaluate, session-event, telemetry-source.
    --fuse-hand <SNAPSHOT> --frame <BGRA> --width <W> --height <H> --slots <RECTS>
                               Offline: set a saved host snapshot beside a saved frame; reports conflicts.
    --pet-dance <SAMPLES> --expected <3..7>
                               Offline: replay saved pet-dance samples; proposals are evidence only.
    --status                   Display platform capabilities and W101 client exception authorization status.
    --preflight <EXE>          Read-only PE/hash pre-screen; fails closed on patch mismatch. Optional --expect-hash <SHA256>.
    --prepare-live-qualification [--root <DIR>]
                               Offline preflight checklist for live W101 qualification (replaces prepare_live_qualification.py; exit 0=ready, 2=missing artifacts).
    --snapshot-file <PATH>     Ingest a saved C# host snapshot read-only (no pipe/hook/input). Optional --host-root <DIR>.
    --build-knowledge-db <OUT> Compile research/game_knowledge_schema.sql into <OUT> via rusqlite. Optional --schema <SQL>.
    --query-knowledge-db <DB> <entities|claims|search> [--kind <K>] [--uncertainty <U>] [--entity-id <ID>] [--text <Q>] [--limit <N>]
                               Read-only KnowledgeDb query (Rust counterpart to tools/game_knowledge_query.py; exit 2 on error).
    --verify-fixture-manifest <MANIFEST>
                               Read-only offline fixture manifest integrity check (exit 0=pass, 1=fail).
    --game-pack <create|replay|evaluate|compare|compare-runs|check-gates> ...
                               Pure-Rust offline data-only game-pack engine (counterpart to create_game_pack.py, replay_session.py, evaluate_game_pack.py, compare_pack_versions.py, check_core_pack_contract_gates.py).
    --loop-timing [DIR] [--limit N] [--json]
                               Offline: per-stage latency from saved play reports, newest first
                               (default DIR: %LOCALAPPDATA%/Maelstrom/operations).
    --pack-authoring-flow <new|check|guide> ...
                               Offline pack authoring flow: create a draft, run G1-G3 gates, or print the flow map (counterpart to pack_authoring_flow.py).
    --measure-reaction-latency [--pack <DIR> --session <JSON>] [--runs <N>] [--receipt <JSONL>] [--target <TITLE>]
                               Offline reaction-latency cycle timer over evaluate_game_pack or empty smoke stages (replaces measure_reaction_latency.py).
    --macro <compile|inspect> ...
                               Pure-Rust offline macro graph compiler & inspector (counterpart to tools/macro_pipeline.py; requires w101-builtin).
    --probe-lease <DIR>        Acquire and release an OS byte-0 game-input.lock lease in <DIR> to verify exclusivity.
    --probe-user-lease         Acquire and release the per-user input lease; fails while another owner holds it.
                               Optional --hold-ms <N> (max 30000) keeps it before releasing.
    --serve-mcp [--privilege observe|propose|actuate] [--games-dir DIR] [--replay-db PATH] [--workspace SLUG]...
                               Run the native Rust JSON-RPC 2.0 MCP server over stdio (default privilege: observe).
    --serve-pipe-once <DIR>    Listen for one 4-byte LE JobDeckWire request for <DIR> on the deterministic named pipe.
    --serve-pipe <DIR>         Run persistent RustJobDeckHost named-pipe server for <DIR>. Optional --stop-file <PATH>, --games-dir <DIR>, --replay-db <PATH>, --with-ll-hooks.
    --run-host <DIR>           Run bounded RustJobDeckHost tick loop for <DIR>. Optional --ticks <N>, --tick-ms <MS>, --games-dir <DIR>, --slug <WORKSPACE>, --hwnd <HWND>, --with-ll-hooks.
    --install-user <DIR>       Stage Pure-Rust per-user install (current executable + manifest) into <DIR>.
    --verify-install <DIR>     Verify per-user install manifest and SHA-256 digests in <DIR>.
    --uninstall-user <DIR>     Verify and remove per-user installed payload from <DIR> (preserves data/).
    --leaf-dry-run <GAMES_DIR> <SLUG> <ACTION>  Simulate one GlassBox leaf intent via MockRawBackend (zero OS input).
    --autofill-skeleton --trace <PATH> [--knowledge <PATH>] [--knowledge-db <PATH>] [--min-occurrences <N>] --output <PATH>
                               Generate Candidate-only skeleton patch JSON from a demo trace (never edits manifest).
    --onboard --slug <ID> [--hwnd <H>] [--process <NAME>] [--mode Observe|Play] [--profile dry_run|guarded_impl|promotion_wave] [--record <PATH>] [--games-dir <DIR>] [--data-dir <DIR>]
                               Execute self-contained AttachPacket onboarding chain with cleanup verification.
    --qualify-pack [--slug <ID|all>] [--live-observe --hwnd <H>] [--process <NAME>] [--games-dir <DIR>] [--data-dir <DIR>] [--out <DIR>]
                               Observe-mode qualification receipt per workspace (offline by default; --live-observe needs --hwnd).
    --replay-recording --manifest <PATH> --recording-dir <DIR> [--mode pixels_only|ui_tree_only|telemetry_only|fused_all] [--ablate-all] [--decision-time-ms <MS>] [--data-dir <DIR>] [--out <PATH>]
                               Verify hash-pinned PROP-RECORDING-ENV-01 manifest, publish synchronized replay ticks (may_dispatch=false), and emit receipt.
    --diagnose-pipes [--data-dir <DIR>]
                               Read-only Windows named-pipe listener discovery and canonical JobDeckWire endpoint check.
    --mpck <inspect|verify|diff|replay|admit|pack|convert-si> ...
                               Report-first Maelstrom Pack Cartridge (.mpck) inspector, verifier, compiler & .si v3 converter.
    --scorecard <REPORT_JSON> [--baseline <BASELINE_JSON>]
                               Evaluate a replay-scorecard-v1 JSON report in pure Rust (exit 0=Pass, 2=Hold/Regressed).
    --build-diff --old <OLD_C> --new <NEW_C> --new-hash <HASH> --reviewed-hash <HASH> [--ledger-out <LEDGER_JSON>] [--out <REPORT_JSON>]
                               Offline decompile structural diff and hypothesis ledger generator (exit 0=safe_to_review, 2=blocked).
    --layout-candidate --layout <REVIEWED_JSON> --dump <WIZTYPE_JSON> --candidate-hash <HASH> [--apply-selection <SELECTION_JSON> --out-layout <OUT_JSON>] [--out <PROPOSAL_JSON>]
                               Offline candidate layout patch generator & digest-bound ReviewSelection applier (exit 0=stable/applied, 2=needs_recheck).
    --help                     Print this help message.

EXAMPLES:
    maelstrom-runner --dry-run --ticks 25
    maelstrom-runner --title WizardGraphicalClient --mode normal --ticks 50 --data-dir <DIR>
"#
    );
}

fn print_status() {
    println!("=== Maelstrom Platform Status & Qualification ===");
    println!("Architecture: Rust Native Autonomy Core (crates/maelstrom-*)");
    println!("Authorization: W101 Client-Side Exception (2026-11-10)");
    println!("Invariants:");
    println!("  - Passive Memory Reads: AUTHORIZED");
    println!("  - Single-Lease Input Dispatch: AUTHORIZED (FailSafeInputActuator)");
    println!("  - Packet Injection/Interception: EXCLUDED / STRICTLY PROHIBITED");
    println!("  - On-Disk Game File Modification: EXCLUDED / READ-ONLY");
    println!("  - Window Focus Lock & Inverted Safety: ENABLED");
    println!("  - Secondary Deckbook Overlay: ENABLED (WS_EX_NOACTIVATE Layered HUD)");
    #[cfg(windows)]
    {
        let caps = maelstrom_platform::client_memory::OsPerceptionCapabilities::current();
        println!(
            "Host Backend: Native Win32 (GDI={}, SendInputScanCode={}, OsLease={}, ReadProcessMemory={}, WinRT_WGC={}, WinRT_OCR={}, WASAPI_Loopback={})",
            caps.gdi_capture,
            caps.send_input_scancode,
            caps.os_input_lease,
            caps.read_process_memory,
            caps.winrt_wgc_wired,
            caps.winrt_ocr_wired,
            caps.wasapi_process_loopback_wired
        );
    }
    #[cfg(not(windows))]
    println!("Host Backend: Non-Windows (Offline Mock / Replay Harness)");
}

fn main() {
    if let Err(err) = run() {
        eprintln!("Error: {}", err);
        std::process::exit(1);
    }
}

/// Standard movement and modifier VK codes verified on host teardown (`W/A/S/D`, arrows,
/// `Space`, `Shift`, `Ctrl`, `Alt`, `X`), matching `WinInputActuator::release_all_keys`.
const HOST_CLEANUP_VKS: &[u32] = &[
    0x57, 0x41, 0x53, 0x44, // W, A, S, D
    0x25, 0x26, 0x27, 0x28, // Left, Up, Right, Down
    0x20, 0x10, 0x11, 0x12, // Space, Shift, Ctrl, Alt
    0x58, // X (interact)
];

/// Recursively collects regular non-symlink files inside `dir` under relative prefix `rel_prefix`.
fn collect_pack_files_recursive(
    dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<(std::path::PathBuf, String)>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read pack dir '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("cannot read dir entry in '{}': {e}", dir.display()))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat '{}': {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_prefix}/{name}");
        if meta.is_dir() {
            collect_pack_files_recursive(&path, &rel, out)?;
        } else if meta.is_file() {
            out.push((path, rel));
        }
    }
    Ok(())
}

/// All files under each valid `games/<slug>/` workspace (requiring `manifest.json`) that
/// `--install-user` stages: manifests, calibration ROIs, catalogs, decks, cards, and sidecars.
fn game_manifest_sources(games_root: &Path) -> Result<Vec<(std::path::PathBuf, String)>, String> {
    let fail = |e: std::io::Error| {
        format!(
            "cannot read game manifests under '{}' (run from the repository root): {e}",
            games_root.display()
        )
    };
    let mut found = Vec::new();
    let mut workspace_count = 0usize;
    for entry in std::fs::read_dir(games_root).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let ws_dir = entry.path();
        if ws_dir.join("manifest.json").is_file() {
            workspace_count += 1;
            let slug = entry.file_name().to_string_lossy().to_string();
            collect_pack_files_recursive(&ws_dir, &format!("games/{slug}"), &mut found)?;
        }
    }
    if workspace_count == 0 {
        return Err(format!(
            "no */manifest.json under '{}' (run from the repository root)",
            games_root.display()
        ));
    }
    found.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(found)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(());
    }

    // `--compile-bedrock-codex --hwnd <attached game window> [--workspace games/minecraft]`
    // (or `--data-root <install data folder>`): finds the install from the window's own
    // executable, reads the vanilla behaviour packs read-only, writes entities.json and hangs
    // the same facts on lexicon.json. The resident host runs the same step as `compile-codex`.
    if args.iter().any(|a| a == "--compile-bedrock-codex") {
        let get_flag = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let hwnd = match get_flag("--hwnd") {
            Some(h) => Some(
                h.parse::<u64>()
                    .map_err(|_| format!("--hwnd {h}: not a number"))?,
            ),
            None => None,
        };
        let data_root = get_flag("--data-root").map(std::path::PathBuf::from);
        let ws = get_flag("--workspace").unwrap_or_else(|| "games/minecraft".into());
        let summary = maelstrom_platform::bedrock_codex::compile_into_workspace(
            hwnd,
            data_root.as_deref(),
            std::path::Path::new(&ws),
        )?;
        println!("{summary}");
        return Ok(());
    }

    if args.iter().any(|a| a == "--status") {
        print_status();
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--preflight") {
        let path = args
            .get(position + 1)
            .ok_or("Missing argument for --preflight")?;
        let file = Path::new(path);
        let scan = maelstrom_platform::client_preflight::scan_file(file)?;
        let expected = args
            .iter()
            .position(|a| a == "--expect-hash")
            .and_then(|index| args.get(index + 1));
        let hash = if let Some(want) = expected {
            let bytes = std::fs::read(file)?;
            Some((
                want.to_string(),
                maelstrom_platform::client_preflight::sha256_hex(&bytes),
            ))
        } else {
            None
        };
        let hash_ok = hash
            .as_ref()
            .map_or(true, |(want, actual)| actual.eq_ignore_ascii_case(want));
        println!(
            "preflight: ok={} reason={} root_matches={} scratch_matches={} hash_ok={} hash={}",
            scan.ok,
            scan.reason,
            scan.root_matches,
            scan.scratch_matches,
            hash_ok,
            hash.as_ref()
                .map(|(_, value)| value.as_str())
                .unwrap_or("<not checked>")
        );
        if !scan.ok || !hash_ok {
            return Err("client preflight failed; no live step is authorized".into());
        }
        return Ok(());
    }

    let registry = || maelstrom_platform::data_server::MaelstromDataServer::default();
    if let Some(report) =
        maelstrom_platform::offline_menu_tools::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_vision_tools::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_diego_tools::run(&args, registry().categorized.modules())
    {
        match report {
            Ok(val) => {
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        }
    }
    if let Some(report) =
        maelstrom_platform::legacy_asset_catalog::run(&args, registry().categorized.modules())
    {
        match report {
            Ok(val) => {
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        }
    }
    if let Some(report) =
        maelstrom_platform::marionette::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::frame_inspect::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::replay_harness::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    #[cfg(feature = "w101-builtin")]
    if let Some(report) =
        maelstrom_platform::trace_recorder::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::navigation_inspect::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_platform_tools::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_core_tools::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_reflex_tools::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }
    if let Some(report) =
        maelstrom_platform::offline_inspect::run(&args, registry().categorized.modules())
    {
        println!("{}", serde_json::to_string_pretty(&report?)?);
        return Ok(());
    }

    if args.iter().any(|a| a == "--serve-mcp") {
        let cfg = match maelstrom_platform::mcp_host::parse_serve_mcp_args(&args) {
            Ok(cfg) => cfg,
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        };
        let games_dir = cfg.games_dir.or_else(|| {
            let d = std::path::PathBuf::from("games");
            d.is_dir().then_some(d)
        });
        let server = maelstrom_platform::mcp_host::MaelstromMcpServer::with_privilege_ceiling(
            cfg.workspaces,
            games_dir,
            cfg.replay_db,
            cfg.privilege,
        );
        server.serve_process_stdio()?;
        return Ok(());
    }

    if args.iter().any(|a| a == "--list-mcp-tools") {
        let server = maelstrom_platform::mcp_host::MaelstromMcpServer::new(vec![]);
        let names: Vec<_> = server
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&names).unwrap_or_else(|_| "[]".to_string())
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--autofill-skeleton") {
        let get_flag = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let Some(trace_path) = get_flag("--trace") else {
            eprintln!("ERROR: --autofill-skeleton requires --trace <PATH>");
            std::process::exit(2);
        };
        let Some(out_path) = get_flag("--output") else {
            eprintln!("ERROR: --autofill-skeleton requires --output <PATH>");
            std::process::exit(2);
        };
        let min_occ: usize = match get_flag("--min-occurrences") {
            Some(s) => match s.parse::<usize>() {
                Ok(n) if n >= 1 => n,
                _ => {
                    eprintln!("ERROR: --min-occurrences must be >= 1");
                    std::process::exit(2);
                }
            },
            None => 2,
        };
        let trace_json = match std::fs::read_to_string(&trace_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("ERROR: unreadable trace: {e}");
                std::process::exit(2);
            }
        };
        let knowledge_json = match get_flag("--knowledge") {
            Some(kp) => match std::fs::read_to_string(&kp) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("ERROR: unreadable knowledge snapshot: {e}");
                    std::process::exit(2);
                }
            },
            None => None,
        };
        let db_index = match get_flag("--knowledge-db") {
            Some(dbp) => {
                let root_v: serde_json::Value =
                    serde_json::from_str(&trace_json).unwrap_or(serde_json::Value::Null);
                let gid = root_v.get("gameId").and_then(|v| v.as_str()).unwrap_or("");
                let rev = root_v
                    .get("packRevision")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match maelstrom_platform::knowledge_db::build_knowledge_revision_index(
                    Path::new(&dbp),
                    gid,
                    rev,
                ) {
                    Ok(idx) => Some(idx),
                    Err(e) => {
                        eprintln!("ERROR: {e}");
                        std::process::exit(2);
                    }
                }
            }
            None => None,
        };

        let patch = match maelstrom_core::skeleton_autofill::build_autofill_patch_from_json(
            &trace_json,
            knowledge_json.as_deref(),
            db_index.as_ref(),
            min_occ,
        ) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("ERROR: {e}");
                std::process::exit(2);
            }
        };
        let out_file = Path::new(&out_path);
        if let Some(parent) = out_file.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!("ERROR: {e}");
                    std::process::exit(2);
                }
            }
        }
        let formatted = serde_json::to_string_pretty(&patch).unwrap_or_else(|_| "{}".to_string());
        if let Err(e) = std::fs::write(out_file, format!("{formatted}\n")) {
            eprintln!("ERROR: {e}");
            std::process::exit(2);
        }
        println!(
            "{}",
            serde_json::json!({
                "ok": true,
                "gameId": patch.game_id,
                "bindings": patch.candidates.bindings.len(),
                "sensors": patch.candidates.sensors.len(),
                "decks": patch.candidates.decks.len(),
                "knowledgeEntities": patch.knowledge.entities.len(),
                "unboundEntities": patch.knowledge.unbound.len(),
            })
        );
        return Ok(());
    }

    if args.iter().any(|a| a == "--onboard") {
        let get_flag = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let Some(slug) = get_flag("--slug") else {
            eprintln!("ERROR: --onboard requires --slug <ID>");
            std::process::exit(2);
        };
        let hwnd = match get_flag("--hwnd") {
            Some(s) => match s.parse::<u64>() {
                Ok(h) if h > 0 => Some(h),
                _ => {
                    eprintln!("ERROR: --hwnd must be a positive integer");
                    std::process::exit(2);
                }
            },
            None => None,
        };
        let mode_str = get_flag("--mode").unwrap_or_else(|| "Observe".to_string());
        let profile_str = get_flag("--profile").unwrap_or_else(|| "dry_run".to_string());
        if let Err(e) = maelstrom_core::onboard_packet::OnboardPermissionMode::parse_str(&mode_str)
        {
            eprintln!("ERROR: {e}");
            std::process::exit(2);
        }
        if let Err(e) = maelstrom_core::onboard_packet::OnboardRunProfile::parse_str(&profile_str) {
            eprintln!("ERROR: {e}");
            std::process::exit(2);
        }
        let games_dir = get_flag("--games-dir")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let d = std::path::PathBuf::from("games");
                d.is_dir().then_some(d)
            });
        let data_dir = get_flag("--data-dir")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("maelstrom-onboard-session"));

        let mut host = maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(
            &data_dir, games_dir, None, 0,
        )?;
        let start_req = serde_json::json!({
            "command": "onboard-start",
            "slug": slug,
            "hwnd": hwnd,
            "process_name": get_flag("--process"),
            "mode": mode_str,
            "profile": profile_str,
            "record_path": get_flag("--record"),
        })
        .to_string();
        let start_resp = host.handle_command(&start_req, 1);
        let stop_resp = host.handle_command(r#"{"command":"onboard-stop"}"#, 2);
        println!("{stop_resp}");
        if start_resp.contains(r#""ok":false"#) || stop_resp.contains(r#""ok":false"#) {
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--qualify-pack") {
        let get_flag = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let slug_arg = get_flag("--slug").unwrap_or_else(|| "all".to_string());
        let live_observe = args.iter().any(|a| a == "--live-observe");
        let hwnd = match get_flag("--hwnd") {
            Some(s) => match s.parse::<u64>() {
                Ok(h) if h > 0 => Some(h),
                _ => {
                    eprintln!("ERROR: --hwnd must be a positive integer");
                    std::process::exit(2);
                }
            },
            None => None,
        };
        let proc_name = get_flag("--process");
        let games_dir = get_flag("--games-dir")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let d = std::path::PathBuf::from("games");
                d.is_dir().then_some(d)
            });
        let data_dir = get_flag("--data-dir")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("maelstrom-qualify-session"));
        let out_dir = get_flag("--out").map(std::path::PathBuf::from);

        let slugs: Vec<String> = if slug_arg == "all" {
            let Some(ref gd) = games_dir else {
                eprintln!("ERROR: --games-dir or local ./games directory required for --slug all");
                std::process::exit(2);
            };
            maelstrom_platform::deck_pipe_server::discover_local_workspaces(gd)
        } else {
            vec![slug_arg]
        };

        let mut host = maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(
            &data_dir, games_dir, None, 0,
        )?;
        let mut results = Vec::new();
        let mut all_ok = true;
        for slug in &slugs {
            let raw = host.qualify_pack(
                slug,
                live_observe,
                hwnd,
                proc_name.as_deref(),
                out_dir.as_deref(),
                0,
            );
            let parsed: serde_json::Value = serde_json::from_str(&raw)
                .unwrap_or_else(|_| serde_json::json!({ "ok": false, "raw": raw }));
            if !parsed.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
                all_ok = false;
            }
            results.push(parsed);
        }
        let summary = serde_json::json!({
            "ok": all_ok,
            "live_observe": live_observe,
            "workspaces": results,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).unwrap_or_else(|_| summary.to_string())
        );
        if !all_ok {
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--replay-recording") {
        let get_flag = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let Some(manifest_str) = get_flag("--manifest") else {
            eprintln!("ERROR: --replay-recording requires --manifest <PATH>");
            std::process::exit(2);
        };
        let Some(recording_dir_str) = get_flag("--recording-dir") else {
            eprintln!("ERROR: --replay-recording requires --recording-dir <DIR>");
            std::process::exit(2);
        };
        let mode = get_flag("--mode").unwrap_or_else(|| "fused_all".to_string());
        let ablate_all = args.iter().any(|a| a == "--ablate-all");
        let decision_time_ms = match get_flag("--decision-time-ms") {
            Some(s) => match s.parse::<u64>() {
                Ok(t) => Some(t),
                Err(_) => {
                    eprintln!("ERROR: --decision-time-ms must be an unsigned integer");
                    std::process::exit(2);
                }
            },
            None => None,
        };
        let data_dir = get_flag("--data-dir")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("maelstrom-replay-recording-session"));
        let out_path = get_flag("--out").map(std::path::PathBuf::from);

        let receipt = run_replay_recording_harness(
            Path::new(&manifest_str),
            Path::new(&recording_dir_str),
            &data_dir,
            &mode,
            ablate_all,
            decision_time_ms,
            out_path.as_deref(),
        )?;
        println!(
            "{}",
            serde_json::to_string_pretty(&receipt).unwrap_or_else(|_| receipt.to_string())
        );
        if !receipt.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            std::process::exit(1);
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--diagnose-pipes") {
        let data_dir = args
            .iter()
            .position(|a| a == "--data-dir")
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from);
        let active = maelstrom_platform::deck_pipe_server::discover_active_maelstrom_pipes();
        let endpoint = data_dir
            .as_deref()
            .map(maelstrom_platform::deck_pipe_server::diagnose_pipe_endpoint);
        let out = serde_json::json!({
            "ok": true,
            "active_maelstrom_pipes": active,
            "endpoint": endpoint,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--probe-lease") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing directory for --probe-lease")?,
        );
        let mut lease = maelstrom_platform::input_lease::OsGameInputLease::acquire(
            "maelstrom-runner-probe",
            dir,
        )?;
        let armed = lease.read_byte_zero()?;
        lease.release()?;
        println!(
            "lease_probe: ok=true dir={} armed_byte0={:?}",
            dir.display(),
            armed
        );
        return Ok(());
    }

    #[cfg(windows)]
    if args.iter().any(|a| a == "--probe-user-lease") {
        let dir = maelstrom_platform::user_input_lease::user_lease_dir(
            &maelstrom_platform::user_input_lease::known_local_app_data()?,
        );
        // Holding it briefly lets the other runtime be checked for refusal. Capped so a typo
        // cannot block the app for long.
        let hold_ms = match args.iter().position(|a| a == "--hold-ms") {
            Some(i) => args
                .get(i + 1)
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|ms| *ms <= 30_000)
                .ok_or("--hold-ms needs 0..=30000")?,
            None => 0,
        };
        let lease = maelstrom_platform::input_lease::OsGameInputLease::acquire(
            "maelstrom-runner-probe",
            &dir,
        )?;
        println!("user_lease_probe: ok=true dir={}", dir.display());
        std::thread::sleep(std::time::Duration::from_millis(hold_ms));
        lease.release()?;
        return Ok(());
    }

    #[cfg(windows)]
    if let Some(position) = args.iter().position(|a| a == "--serve-pipe-once") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing data root directory for --serve-pipe-once")?,
        );
        let pipe = maelstrom_platform::deck_pipe_server::pipe_name_for_root(dir);
        let started = std::time::Instant::now();
        let local_app_data = maelstrom_platform::user_input_lease::known_local_app_data()?;
        let mut host =
            maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(dir, None, None, 0)?
                .with_local_app_data(local_app_data)
                .with_monotonic_clock(move || {
                    started.elapsed().as_millis().min(u64::MAX as u128) as u64
                })
                .with_wall_clock(unix_epoch_ms)
                .with_monotonic_clock_us(move || {
                    started.elapsed().as_micros().min(u64::MAX as u128) as u64
                });
        println!("deck_pipe_server: listening on {pipe}");
        maelstrom_platform::deck_pipe_server::serve_single_named_pipe_request(&pipe, |req| {
            host.handle_command(req, 0)
        })?;
        return Ok(());
    }

    #[cfg(windows)]
    if let Some(position) = args.iter().position(|a| a == "--serve-pipe") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing data root directory for --serve-pipe")?,
        );
        let stop_file = args
            .iter()
            .position(|a| a == "--stop-file")
            .and_then(|index| args.get(index + 1))
            .map(Path::new);
        let games_dir = args
            .iter()
            .position(|a| a == "--games-dir")
            .and_then(|index| args.get(index + 1))
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let default_games = std::path::PathBuf::from("games");
                default_games.is_dir().then_some(default_games)
            });
        // Replay index for evidence chains, shadow-record persistence and replay queries; without
        // it those commands answer "replay_db_path not bound" (as --serve-mcp already allows).
        let replay_db = args
            .iter()
            .position(|a| a == "--replay-db")
            .and_then(|index| args.get(index + 1))
            .map(std::path::PathBuf::from);
        let with_ll_hooks = args.iter().any(|a| a == "--with-ll-hooks");
        let broadcast_port = parse_optional_broadcast_port(&args)?;
        let pipe = maelstrom_platform::deck_pipe_server::pipe_name_for_root(dir);
        let started = std::time::Instant::now();
        let local_app_data = maelstrom_platform::user_input_lease::known_local_app_data()?;
        let mut host = maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(
            dir, games_dir, replay_db, 0,
        )?
        .with_local_app_data(local_app_data)
        .with_monotonic_clock(move || started.elapsed().as_millis().min(u64::MAX as u128) as u64)
        .with_wall_clock(unix_epoch_ms)
        .with_monotonic_clock_us(move || {
            started.elapsed().as_micros().min(u64::MAX as u128) as u64
        });
        let _ll_guard = if with_ll_hooks {
            Some(host.attach_ll_hooks()?)
        } else {
            None
        };
        let _broadcast_guard = if let Some(port) = broadcast_port {
            let rx = host.subscribe_data_topics(maelstrom_core::data_service::DataTopicMask::ALL);
            let server =
                maelstrom_platform::data_server::LoopbackBroadcastServer::bind_topic_stream(
                    rx,
                    &format!("127.0.0.1:{port}"),
                    std::thread::spawn,
                )
                .map_err(|e| format!("bind loopback broadcast on 127.0.0.1:{port}: {e}"))?;
            println!(
                "loopback_broadcast: read-only server listening on {}",
                server.local_addr()
            );
            Some(server)
        } else {
            None
        };
        println!("deck_pipe_server: persistent host listening on {pipe}");
        let serve_res = maelstrom_platform::deck_pipe_server::serve_resident_named_pipe_loop(
            &pipe,
            stop_file,
            &mut host,
            |worker| {
                std::thread::spawn(worker);
            },
        );
        host.emergency_release_live_inputs();
        let cleanup_res = host.verify_os_cleanup(HOST_CLEANUP_VKS);
        serve_res?;
        cleanup_res.map_err(|e| format!("cleanup verification failed: {e:?}"))?;
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--run-host") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing data root directory for --run-host")?,
        );
        let ticks = args
            .iter()
            .position(|a| a == "--ticks")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(10);
        let tick_ms = args
            .iter()
            .position(|a| a == "--tick-ms")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(50);
        let games_dir = args
            .iter()
            .position(|a| a == "--games-dir")
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let d = std::path::PathBuf::from("games");
                d.is_dir().then_some(d)
            });
        let with_ll_hooks = args.iter().any(|a| a == "--with-ll-hooks");
        let broadcast_port = parse_optional_broadcast_port(&args)?;
        let slug = args
            .iter()
            .position(|a| a == "--slug")
            .and_then(|i| args.get(i + 1))
            .cloned();
        let target_hwnd = args
            .iter()
            .position(|a| a == "--hwnd")
            .and_then(|i| args.get(i + 1))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let started = std::time::Instant::now();
        let mut host =
            maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(dir, games_dir, None, 0)?
                .with_monotonic_clock(move || {
                    started.elapsed().as_millis().min(u64::MAX as u128) as u64
                })
                .with_wall_clock(unix_epoch_ms)
                .with_monotonic_clock_us(move || {
                    started.elapsed().as_micros().min(u64::MAX as u128) as u64
                });
        #[cfg(windows)]
        {
            let local_app_data = maelstrom_platform::user_input_lease::known_local_app_data()?;
            host = host.with_local_app_data(local_app_data);
        }
        if let Some(ws) = slug.as_deref() {
            let sel = host.handle_command(
                &serde_json::json!({ "command": "adapter-select", "slug": ws }).to_string(),
                0,
            );
            println!("host_init[adapter-select]: {sel}");
        }
        if target_hwnd != 0 {
            let conn = host.handle_command(
                &serde_json::json!({ "command": "connect", "hwnd": target_hwnd }).to_string(),
                0,
            );
            println!("host_init[connect]: {conn}");
            let cap = host.handle_command(
                &serde_json::json!({ "command": "capture-open", "hwnd": target_hwnd }).to_string(),
                0,
            );
            println!("host_init[capture-open]: {cap}");
        }
        #[cfg(windows)]
        let _ll_guard = if with_ll_hooks {
            Some(host.attach_ll_hooks()?)
        } else {
            None
        };
        #[cfg(not(windows))]
        let _ = with_ll_hooks;
        let _broadcast_guard = if let Some(port) = broadcast_port {
            let rx = host.subscribe_data_topics(maelstrom_core::data_service::DataTopicMask::ALL);
            let server =
                maelstrom_platform::data_server::LoopbackBroadcastServer::bind_topic_stream(
                    rx,
                    &format!("127.0.0.1:{port}"),
                    std::thread::spawn,
                )
                .map_err(|e| format!("bind loopback broadcast on 127.0.0.1:{port}: {e}"))?;
            println!(
                "loopback_broadcast: read-only server listening on {}",
                server.local_addr()
            );
            Some(server)
        } else {
            None
        };
        // Windows reserves F12 for debuggers, so registration can fail; say so rather than
        // letting the operator count on a stop key that is not there.
        let f12_guard =
            maelstrom_platform::focus_supervisor::HardStopHotkeyGuard::register(1, 0, 0x7B)
                .map_err(|why| eprintln!("hard_stop_hotkey: F12 unavailable: {why}"))
                .ok();
        let rois = std::collections::BTreeMap::new();
        for i in 0..ticks {
            let now_ms = (i + 1) * tick_ms;
            if f12_guard.as_ref().is_some_and(|g| g.poll_triggered()) {
                let _ = host.handle_command(r#"{"command":"stop"}"#, now_ms);
                println!("host_tick[{i}]: hard-stop hotkey triggered");
                break;
            }
            let out = host.run_bounded_tick(&rois, None, now_ms);
            println!("host_tick[{i}]: {out}");
            if out.contains(r#""halted":true"#) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(tick_ms));
        }
        host.emergency_release_live_inputs();
        host.verify_os_cleanup(HOST_CLEANUP_VKS)
            .map_err(|e| format!("cleanup verification failed: {e:?}"))?;
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--install-user") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing target directory for --install-user")?,
        );
        let self_exe = std::env::current_exe().map_err(|e| format!("resolve current_exe: {e}"))?;
        let mut owned_sources: Vec<(std::path::PathBuf, String)> =
            vec![(self_exe.clone(), "bin/maelstrom-runner.exe".to_string())];
        if let Some(exe_dir) = self_exe.parent() {
            let preview_exe = exe_dir.join("maelstrom-rust-preview.exe");
            if preview_exe.is_file() {
                owned_sources.push((preview_exe, "bin/maelstrom-rust-preview.exe".to_string()));
            }
        }
        owned_sources.extend(game_manifest_sources(Path::new("games"))?);
        let refs: Vec<(&Path, &str)> = owned_sources
            .iter()
            .map(|(p, rel)| (p.as_path(), rel.as_str()))
            .collect();
        let manifest = maelstrom_platform::rust_installer::stage_per_user_install(
            &refs,
            dir,
            env!("CARGO_PKG_VERSION"),
        )?;
        println!(
            "rust_installer: staged {} file(s) in {} (version={})",
            manifest.files.len(),
            dir.display(),
            manifest.version
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--verify-install") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing target directory for --verify-install")?,
        );
        let manifest = maelstrom_platform::rust_installer::verify_per_user_install(dir)?;
        println!(
            "rust_installer: verified {} file(s) in {} (version={})",
            manifest.files.len(),
            dir.display(),
            manifest.version
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--uninstall-user") {
        let dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing target directory for --uninstall-user")?,
        );
        let removed = maelstrom_platform::rust_installer::uninstall_per_user_install(dir)?;
        println!(
            "rust_installer: removed {} file(s) from {}",
            removed.len(),
            dir.display()
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--leaf-dry-run") {
        let games_dir = Path::new(
            args.get(position + 1)
                .ok_or("Missing <GAMES_DIR> for --leaf-dry-run")?,
        );
        let slug = args
            .get(position + 2)
            .ok_or("Missing <SLUG> for --leaf-dry-run")?;
        let action_id = args
            .get(position + 3)
            .ok_or("Missing <ACTION> for --leaf-dry-run")?;
        let raw = std::fs::read_to_string(games_dir.join(slug).join("manifest.json"))
            .map_err(|e| format!("read manifest for '{slug}': {e}"))?;
        let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(&raw)
            .map_err(|e| format!("parse manifest: {e:?}"))?;
        let mock =
            std::sync::Arc::new(maelstrom_platform::safe_input_actuator::MockRawBackend::default());
        let actuator =
            maelstrom_platform::safe_input_actuator::FailSafeInputActuator::new_with_backend(
                mock,
                maelstrom_platform::safe_input_actuator::SafeActuatorConfig::default(),
            );
        let lease =
            maelstrom_core::capability_token::InputLeaseToken::acquire(1, "leaf-dry-run", 0, 5_000);
        let ll = maelstrom_platform::ll_input_hooks::LlHookSharedState::new(0);
        let receipt = maelstrom_platform::leaf_executor::execute_leaf_intent(
            &manifest,
            maelstrom_platform::leaf_executor::LeafIntent::ManifestAction { action_id },
            1,
            &lease,
            &ll,
            &actuator,
            true,
            1,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&receipt)
                .unwrap_or_else(|e| format!(r#"{{"error":"{e}"}}"#))
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--build-knowledge-db") {
        let out_path = Path::new(
            args.get(position + 1)
                .ok_or("Missing output path for --build-knowledge-db")?,
        );
        let schema_path = args
            .iter()
            .position(|a| a == "--schema")
            .and_then(|index| args.get(index + 1))
            .map(Path::new)
            .unwrap_or_else(|| Path::new("research/game_knowledge_schema.sql"));
        let summary = maelstrom_platform::knowledge_db::build_knowledge_db(out_path, schema_path)?;
        println!(
            "knowledge_db: output={} tables={} schema_version={} integrity={}",
            summary.output,
            summary.tables.len(),
            summary.schema_version,
            summary.integrity
        );
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--query-knowledge-db") {
        use maelstrom_platform::knowledge_db::{parse_knowledge_query_args, query_knowledge_db};
        // Words before the command would be silently ignored, so there may be none.
        let parsed = if position == 0 {
            parse_knowledge_query_args(&args[1..])
        } else {
            Err(String::from(
                "--query-knowledge-db must be the first argument",
            ))
        };
        match parsed.and_then(|(bundle, request)| query_knowledge_db(&bundle, &request)) {
            Ok(resp) => {
                println!("{}", serde_json::to_string_pretty(&resp)?);
                return Ok(());
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        }
    }

    if args.iter().any(|a| a == "--prepare-live-qualification") {
        use maelstrom_platform::client_preflight::{
            parse_prepare_live_qual_args, prepare_live_qualification_report,
        };
        let root = match parse_prepare_live_qual_args(&args) {
            Ok(r) => r,
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        };
        let report = prepare_live_qualification_report(&root);
        println!("{}", serde_json::to_string_pretty(&report)?);
        if report
            .get("readyForLiveQualification")
            .and_then(|v| v.as_bool())
            != Some(true)
        {
            std::process::exit(2);
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--verify-fixture-manifest") {
        use maelstrom_platform::fixture_integrity::{
            sole_manifest_argument, verify_fixture_manifest,
        };
        match sole_manifest_argument(&args).and_then(verify_fixture_manifest) {
            Ok(report) => {
                let encoded =
                    serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
                println!("{encoded}");
                if !report.passed {
                    std::process::exit(1);
                }
                return Ok(());
            }
            Err(err) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "passed": false,
                        "errors": [err],
                    }))
                    .unwrap_or_else(|_| {
                        r#"{"passed":false,"errors":["manifest error"]}"#.to_string()
                    })
                );
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--loop-timing") {
        use maelstrom_platform::loop_timing::{
            collect_timing, format_timing_table, operations_root, parse_loop_timing_args,
        };
        // ALLOWED_AMBIENT: the per-user data folder is chosen here, at the entry point.
        let default_root =
            operations_root(env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from));
        match parse_loop_timing_args(&args, &default_root)
            .and_then(|cfg| Ok((collect_timing(&cfg)?, cfg.json)))
        {
            Ok((rows, true)) => println!("{}", serde_json::to_string_pretty(&rows)?),
            Ok((rows, false)) => print!("{}", format_timing_table(&rows)),
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--game-pack") {
        use maelstrom_platform::offline_game_pack::{
            check_core_pack_contract_gates, compare_pack_versions, evaluate_game_pack,
            format_session_replay_summary, new_pack, operator_path, parse_game_pack_args,
            save_pack, write_evaluation_report_checked, GamePackCliCommand,
        };
        let cmd = match parse_game_pack_args(&args) {
            Ok(cmd) => cmd,
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        };
        match cmd {
            GamePackCliCommand::Create {
                pack_id,
                title,
                game_id,
                library,
            } => match new_pack(&pack_id, &title, &game_id)
                .and_then(|pack| save_pack(&pack, &library, None))
            {
                Ok(path) => {
                    println!("Created draft pack: {}", operator_path(&path));
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(2);
                }
            },
            GamePackCliCommand::Replay {
                manifest,
                pack,
                proposals,
            } => match format_session_replay_summary(&manifest, pack.as_deref(), proposals) {
                Ok(output) => {
                    print!("{output}");
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(2);
                }
            },
            GamePackCliCommand::Evaluate {
                pack,
                session,
                report,
                expected,
            } => {
                let eval_result = evaluate_game_pack(&pack, &session, expected.as_deref())
                    .and_then(|rep| {
                        write_evaluation_report_checked(
                            &pack,
                            &session,
                            expected.as_deref(),
                            &report,
                            &rep,
                        )?;
                        Ok(rep)
                    });
                match eval_result {
                    Ok(rep) => {
                        let pack_id = rep["pack"]["id"].as_str().unwrap_or("");
                        let pack_ver = rep["pack"]["version"].as_str().unwrap_or("");
                        let obs = rep["observations"].as_u64().unwrap_or(0);
                        let unmatched = rep["unmatched_observations"].as_u64().unwrap_or(0);
                        let total_props: u64 = rep["proposals_by_skill"]
                            .as_object()
                            .map(|m| m.values().filter_map(|v| v.as_u64()).sum())
                            .unwrap_or(0);
                        println!("Offline replay evidence saved: {}", report.display());
                        println!(
                            "Pack {pack_id}@{pack_ver}; observations={obs}; proposals={total_props}; unmatched={unmatched}"
                        );
                        println!(
                            "dispatches=0 verified_outcomes=0 qualification=draft_replay_evidence_only"
                        );
                        let passed = rep
                            .get("expectations")
                            .and_then(|e| e.get("passed"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        if !passed {
                            std::process::exit(1);
                        }
                        return Ok(());
                    }
                    Err(err) => {
                        eprintln!("ERROR: {err}");
                        std::process::exit(2);
                    }
                }
            }
            GamePackCliCommand::Compare {
                first,
                second,
                session,
            } => match compare_pack_versions(&first, &second, &session) {
                Ok(rep) => {
                    println!("{}", serde_json::to_string_pretty(&rep)?);
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(2);
                }
            },
            GamePackCliCommand::CompareRuns { first, second } => {
                match maelstrom_platform::offline_game_pack::compare_dodge_runs(&first, &second) {
                    Ok(rep) => {
                        println!("{}", serde_json::to_string_pretty(&rep)?);
                        return Ok(());
                    }
                    Err(err) => {
                        eprintln!("ERROR: {err}");
                        std::process::exit(2);
                    }
                }
            }
            GamePackCliCommand::CheckGates { pack_dir, expect } => {
                let report = check_core_pack_contract_gates(&pack_dir, expect.as_deref());
                print!("{}", report.format_table());
                if !report.passed() {
                    std::process::exit(1);
                }
                return Ok(());
            }
        }
    }

    if args.iter().any(|a| a == "--pack-authoring-flow") {
        use maelstrom_platform::offline_game_pack::{
            authoring_check_footer, check_core_pack_contract_gates, format_authoring_guide,
            new_pack, operator_path, parse_pack_authoring_flow_args, save_pack,
            PackAuthoringFlowCommand,
        };
        match parse_pack_authoring_flow_args(&args) {
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
            Ok(PackAuthoringFlowCommand::Guide) => {
                print!("{}", format_authoring_guide());
                return Ok(());
            }
            Ok(PackAuthoringFlowCommand::New {
                pack_id,
                title,
                game_id,
                library,
            }) => match new_pack(&pack_id, &title, &game_id)
                .and_then(|pack| save_pack(&pack, &library, None))
            {
                Ok(path) => {
                    let path = operator_path(&path);
                    println!("Draft saved: {path}");
                    println!(
                        "Next: add actions/skills in the Workshop (data only), attach a recorded session,"
                    );
                    println!("then run: maelstrom-runner --pack-authoring-flow check \"{path}\"");
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(2);
                }
            },
            Ok(PackAuthoringFlowCommand::Check { pack_dir, expect }) => {
                let report = check_core_pack_contract_gates(&pack_dir, expect.as_deref());
                print!("{}", report.format_table());
                print!("{}", authoring_check_footer(report.passed()));
                if !report.passed() {
                    std::process::exit(1);
                }
                return Ok(());
            }
        }
    }

    if args.iter().any(|a| a == "--measure-reaction-latency") {
        use maelstrom_platform::offline_game_pack::{
            measure_reaction_latency, parse_reaction_latency_args,
        };
        // ALLOWED_AMBIENT: monotonic stopwatch and default filename timestamp chosen at CLI bootstrap.
        let origin = std::time::Instant::now();
        // ALLOWED_AMBIENT: default filename timestamp chosen at CLI bootstrap.
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
        let mut clock_s = || origin.elapsed().as_secs_f64();
        match parse_reaction_latency_args(&args)
            .and_then(|cfg| measure_reaction_latency(&cfg, &stamp, &mut clock_s))
        {
            Ok((summary, warning)) => {
                if let Some(w) = warning {
                    eprintln!("{w}");
                }
                println!("{}", serde_json::to_string_pretty(&summary)?);
                return Ok(());
            }
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(2);
            }
        }
    }

    if args.iter().any(|a| a == "--macro") {
        #[cfg(feature = "w101-builtin")]
        {
            use maelstrom_platform::macro_cli::{
                parse_macro_cli_args, run_macro_compile, run_macro_inspect, MacroCliCommand,
            };
            let result = parse_macro_cli_args(&args).and_then(|cmd| match cmd {
                MacroCliCommand::Compile {
                    inputs,
                    telemetry,
                    out,
                    epsilon,
                } => run_macro_compile(&inputs, &telemetry, &out, epsilon),
                MacroCliCommand::Inspect { macro_path } => run_macro_inspect(&macro_path),
            });
            match result {
                Ok(output) => {
                    print!("{output}");
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(2);
                }
            }
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            eprintln!("ERROR: --macro requires the w101-builtin feature");
            std::process::exit(2);
        }
    }

    if let Some(position) = args.iter().position(|a| a == "--mpck") {
        let sub = args
            .get(position + 1)
            .ok_or(
                "Missing subcommand for --mpck (inspect|verify|diff|replay|admit|pack|convert-si)",
            )?
            .as_str();
        let default_caps = vec![
            String::from("skeleton_read"),
            String::from("fact_publish"),
            String::from("propose_only"),
        ];
        match sub {
            "inspect" => {
                let p = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <path> for --mpck inspect")?,
                );
                let rep = maelstrom_platform::mpck_tools::mpck_inspect_file(p)?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "verify" => {
                let p = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <path> for --mpck verify")?,
                );
                let rep = maelstrom_platform::mpck_tools::mpck_verify_file(p, &default_caps)?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "diff" => {
                let a = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <left> for --mpck diff")?,
                );
                let b = Path::new(
                    args.get(position + 3)
                        .ok_or("Missing <right> for --mpck diff")?,
                );
                let rep = maelstrom_platform::mpck_tools::mpck_diff_files(a, b)?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "replay" => {
                let p = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <path> for --mpck replay")?,
                );
                let rep = maelstrom_platform::mpck_tools::mpck_replay_gate_file(
                    p,
                    &default_caps,
                    None,
                    None,
                )?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "admit" => {
                let inp = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <in> for --mpck admit")?,
                );
                let outp = Path::new(
                    args.get(position + 3)
                        .ok_or("Missing <out> for --mpck admit")?,
                );
                let reviewer = args
                    .iter()
                    .position(|a| a == "--reviewer")
                    .and_then(|idx| args.get(idx + 1))
                    .map(String::as_str)
                    .unwrap_or("coordinator");
                let review_sha = args
                    .iter()
                    .position(|a| a == "--review")
                    .and_then(|idx| args.get(idx + 1))
                    .ok_or("Missing --review <64-hex-sha256> for --mpck admit")?;
                let rep = maelstrom_platform::mpck_tools::mpck_admit_file(
                    inp,
                    outp,
                    reviewer,
                    review_sha,
                    "2026-12-01T00:00:00Z",
                    "CLI explicit human admission",
                    &default_caps,
                )?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "pack" => {
                let games_dir = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <games_dir> for --mpck pack")?,
                );
                let slug = args
                    .get(position + 3)
                    .ok_or("Missing <slug> for --mpck pack")?;
                let outp = Path::new(
                    args.get(position + 4)
                        .ok_or("Missing <out.mpck> for --mpck pack")?,
                );
                let spec = maelstrom_platform::mpck_tools::WorkspaceMpckCompileSpec {
                    pack_id: format!("{slug}-cartridge"),
                    ..Default::default()
                };
                let rep = maelstrom_platform::mpck_tools::compile_workspace_to_mpck_file(
                    games_dir, slug, &spec, outp,
                )?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            "convert-si" => {
                let si_p = Path::new(
                    args.get(position + 2)
                        .ok_or("Missing <in.si> for --mpck convert-si")?,
                );
                let outp = Path::new(
                    args.get(position + 3)
                        .ok_or("Missing <out.mpck> for --mpck convert-si")?,
                );
                let slug = args
                    .iter()
                    .position(|a| a == "--game")
                    .and_then(|idx| args.get(idx + 1))
                    .map(String::as_str)
                    .unwrap_or("dodge");
                let pol = maelstrom_core::mpck_si_bridge::SiConversionPolicy {
                    pack_id: format!("{slug}-si-v3"),
                    game_id: slug.to_string(),
                    pack_revision: String::from("0.1.0-si-conv"),
                    archetype: String::from("3d-action"),
                    external_weights_rel_path: format!("sidecars/{slug}.si_b1"),
                    weights_license_spdx: String::from("Apache-2.0"),
                    requested_capabilities: vec![String::from("skeleton_read")],
                    host_granted_capabilities: default_caps,
                    keep_out_semantics: vec![String::from("volume_change")],
                    created_at_utc: String::from("2026-12-01T00:00:00Z"),
                };
                let rep = maelstrom_platform::mpck_tools::mpck_convert_si_file(si_p, outp, &pol)?;
                println!("{}", serde_json::to_string_pretty(&rep)?);
            }
            other => return Err(format!("Unknown --mpck subcommand '{other}'").into()),
        }
        return Ok(());
    }

    if let Some(position) = args.iter().position(|a| a == "--scorecard") {
        let report_path = Path::new(
            args.get(position + 1)
                .ok_or("Missing <REPORT_JSON> argument for --scorecard")?,
        );
        let raw = std::fs::read_to_string(report_path)?;
        let res = maelstrom_core::replay_scorecard::score_replay_report_json(
            &raw,
            maelstrom_core::replay_scorecard::ReplayScorecardThresholds::default(),
        )
        .map_err(std::io::Error::other)?;
        if let Some(b_pos) = args.iter().position(|a| a == "--baseline") {
            let base_path = Path::new(
                args.get(b_pos + 1)
                    .ok_or("Missing <BASELINE_JSON> argument for --baseline")?,
            );
            let base_raw = std::fs::read_to_string(base_path)?;
            let base_res = maelstrom_core::replay_scorecard::score_replay_report_json(
                &base_raw,
                maelstrom_core::replay_scorecard::ReplayScorecardThresholds::default(),
            )
            .map_err(std::io::Error::other)?;
            let cmp = maelstrom_core::replay_scorecard::compare_scorecard_reports(&base_res, &res);
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "candidate": res,
                    "comparison": cmp,
                }))?
            );
            if res.status != maelstrom_core::replay_scorecard::ReplayGateStatus::Pass
                || cmp.regressed
            {
                std::process::exit(2);
            }
        } else {
            println!("{}", serde_json::to_string_pretty(&res)?);
            if res.status != maelstrom_core::replay_scorecard::ReplayGateStatus::Pass {
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--build-diff") {
        let get_arg = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let old_path = get_arg("--old").ok_or("Missing --old <OLD_C> for --build-diff")?;
        let new_path = get_arg("--new").ok_or("Missing --new <NEW_C> for --build-diff")?;
        let new_hash = get_arg("--new-hash").ok_or("Missing --new-hash <HASH> for --build-diff")?;
        let reviewed_hash =
            get_arg("--reviewed-hash").ok_or("Missing --reviewed-hash <HASH> for --build-diff")?;
        let ledger_out = get_arg("--ledger-out");
        let report_out = get_arg("--out");
        let receipt = run_build_diff_command(
            Path::new(&old_path),
            Path::new(&new_path),
            &new_hash,
            &reviewed_hash,
            ledger_out.as_deref().map(Path::new),
            report_out.as_deref().map(Path::new),
        )
        .map_err(std::io::Error::other)?;
        println!("{}", serde_json::to_string_pretty(&receipt)?);
        if !receipt["ok"].as_bool().unwrap_or(false) {
            std::process::exit(2);
        }
        return Ok(());
    }

    // Passive record discovery: find records matching a pack signature
    // (record-signatures.json) in the client's heap, keep the ones whose value moves while
    // the owner plays, and trace each back to a static pointer path in the executable.
    // PROCESS_VM_READ only; no hooks, writes or input. The result is a Candidate binding.
    if args.iter().any(|a| a == "--discover-record") {
        #[cfg(windows)]
        {
            use maelstrom_platform::client_probe::ClientProcessProbe;
            use maelstrom_platform::memory_scan as ms;
            let get_arg = |flag: &str| -> Option<String> {
                args.iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                    .cloned()
            };
            let num = |flag: &str, default: u64| -> Result<u64, String> {
                get_arg(flag).map_or(Ok(default), |v| {
                    v.parse().map_err(|e| format!("{flag}: {e}"))
                })
            };
            let slug = get_arg("--slug").ok_or("Missing --slug for --discover-record")?;
            let record = get_arg("--record").ok_or("Missing --record <name>")?;
            let hwnd = num("--hwnd", 0)?;
            let samples = num("--samples", 20)?.clamp(2, 200);
            let interval = num("--interval-ms", 500)?.clamp(50, 5000);
            let levels = num("--levels", 3)?.clamp(1, 4) as usize;
            let games =
                std::path::PathBuf::from(get_arg("--games-dir").unwrap_or_else(|| "games".into()));
            let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(
                games.join(&slug).join("record-signatures.json"),
            )?)?;
            let sig: ms::RecordSignature = serde_json::from_value(doc["records"][&record].clone())
                .map_err(|e| format!("record '{record}': {e}"))?;
            sig.validate()?;
            let sample = maelstrom_platform::client_probe::WindowsClientProcessProbe
                .sample_hwnd(hwnd)
                .ok_or("no readable process owns that window")?;
            let scanner = ms::ProcessScanner::open(sample.process_id)?;
            let module = scanner
                .main_module()
                .ok_or("main module range unavailable")?;
            // Paths from earlier runs (--prior <report.json>, repeatable) that still land on a
            // record matching the signature now. One run cannot tell a stable path from one
            // through a reused object; a path that survives a zone change or restart can.
            let hex = |v: &serde_json::Value| {
                v.as_str()
                    .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
            };
            let mut prior_alive = Vec::new();
            let mut prior_total = 0usize;
            for (i, flag) in args.iter().enumerate() {
                if flag != "--prior" {
                    continue;
                }
                let path = args.get(i + 1).ok_or("--prior needs a report path")?;
                let prior: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(path)?)?;
                for p in prior["paths"].as_array().into_iter().flatten() {
                    prior_total += 1;
                    let (Some(rva), Some(offsets)) = (
                        hex(&p["rva"]),
                        p["offsets"]
                            .as_array()
                            .map(|o| o.iter().filter_map(hex).collect::<Vec<u64>>()),
                    ) else {
                        continue;
                    };
                    let path = ms::PointerPath {
                        rva,
                        offsets,
                        target: 0,
                    };
                    let Some(lands) = scanner.follow(module.0, &path) else {
                        continue;
                    };
                    let mut rec = vec![0u8; sig.span() as usize];
                    if scanner.read_into(lands, &mut rec) && sig.matches(&rec) {
                        prior_alive.push(serde_json::json!({
                            "binding_offsets": p["binding_offsets"].clone(),
                            "lands": format!("0x{lands:X}"),
                            "value": scanner.read_triple(lands + sig.value_at),
                        }));
                    }
                }
            }
            if prior_total > 0 {
                eprintln!(
                    "discover: {} of {prior_total} prior paths still land on a matching record",
                    prior_alive.len()
                );
            }
            let started = std::time::Instant::now();
            let found = scanner.find_records(&sig, 4096);
            eprintln!(
                "discover: {} records match '{record}' ({} ms); sampling {samples} x {interval} ms, keep moving",
                found.len(),
                started.elapsed().as_millis()
            );
            // Waits for motion instead of a fixed window: the owner walks whenever they like.
            // Sampling runs up to --wait-s (default 180 s); once any record has travelled more
            // than 5 units it keeps going for 20 more samples, then stops. A heartbeat every
            // 10 s says how long is left.
            let wait_s = num("--wait-s", 180)?.clamp(10, 900);
            let max_samples = (wait_s * 1000 / interval).max(samples);
            let dist = |a: [f32; 3], b: [f32; 3]| {
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
            };
            eprintln!(
                "discover: watching for movement for up to {wait_s} s - walk whenever you like"
            );
            let mut tracks: Vec<Vec<Option<[f32; 3]>>> = vec![Vec::new(); found.len()];
            let mut travel = vec![0f32; found.len()];
            let mut motion_at: Option<u64> = None;
            let sampling_started = std::time::Instant::now();
            for i in 0..max_samples {
                if i > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(interval));
                }
                for ((t, d), &addr) in tracks.iter_mut().zip(travel.iter_mut()).zip(&found) {
                    let now = scanner.read_triple(addr + sig.value_at);
                    if let (Some(Some(prev)), Some(cur)) = (t.last(), now) {
                        *d += dist(*prev, cur);
                    }
                    t.push(now);
                }
                if motion_at.is_none() && travel.iter().any(|d| *d > 5.0) {
                    motion_at = Some(i);
                    eprintln!(
                        "discover: movement seen at {:.1} s - keep walking ~10 s more",
                        sampling_started.elapsed().as_secs_f32()
                    );
                }
                if motion_at.is_some_and(|m| i >= m + 20) {
                    break;
                }
                if i > 0 && i % (10_000 / interval).max(1) == 0 && motion_at.is_none() {
                    eprintln!(
                        "discover: no movement yet, {} s left",
                        wait_s.saturating_sub(sampling_started.elapsed().as_secs())
                    );
                }
            }
            eprintln!(
                "discover: stopped sampling after {:.1} s; you can stop walking",
                sampling_started.elapsed().as_secs_f32()
            );
            let summary: Vec<serde_json::Value> = found
                .iter()
                .zip(&tracks)
                .map(|(&addr, t)| {
                    let ok: Vec<[f32; 3]> = t.iter().flatten().copied().collect();
                    let travel: f32 = ok.windows(2).map(|w| dist(w[0], w[1])).sum();
                    serde_json::json!({
                        "addr": format!("0x{addr:X}"),
                        "readable": ok.len(),
                        "first": ok.first(),
                        "last": ok.last(),
                        "travel": travel,
                    })
                })
                .collect();
            let moving: Vec<u64> = found
                .iter()
                .zip(&tracks)
                .filter(|(_, t)| {
                    t.iter().all(Option::is_some) && {
                        let ok: Vec<[f32; 3]> = t.iter().flatten().copied().collect();
                        ok.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>() > 1.0
                    }
                })
                .map(|(&a, _)| a)
                .take(64)
                .collect();
            eprintln!(
                "discover: done sampling, you can stop; {} moved; tracing pointer paths",
                moving.len()
            );
            let mut level_hits = Vec::new();
            let mut paths_out = Vec::new();
            if !moving.is_empty() {
                let mut sorted = moving.clone();
                sorted.sort_unstable();
                let mut lv: Vec<Vec<ms::PointerHit>> = Vec::new();
                let mut targets = sorted.clone();
                for _ in 0..levels {
                    let hits = scanner.pointers_to(&targets, ms::MAX_FIELD_OFFSET);
                    level_hits.push(hits.len());
                    targets = hits.iter().map(|h| h.at).collect();
                    lv.push(hits);
                    if targets.is_empty() {
                        break;
                    }
                }
                for path in ms::assemble_paths(&lv, module, 1024) {
                    let Some(lands) = scanner.follow(module.0, &path) else {
                        continue;
                    };
                    if sorted.binary_search(&lands).is_err() {
                        continue;
                    }
                    // memory-bindings.json form: [rva, displacements..., last + value_at].
                    let mut chain = vec![format!("0x{:08X}", path.rva)];
                    let n = path.offsets.len();
                    for (i, o) in path.offsets.iter().enumerate() {
                        let o = if i + 1 == n { o + sig.value_at } else { *o };
                        chain.push(format!("0x{o:X}"));
                    }
                    paths_out.push(serde_json::json!({
                        "rva": format!("0x{:X}", path.rva),
                        "offsets": path.offsets.iter().map(|o| format!("0x{o:X}")).collect::<Vec<_>>(),
                        "lands": format!("0x{lands:X}"),
                        "binding_offsets": chain,
                    }));
                }
            }
            let report = serde_json::json!({
                "ok": !paths_out.is_empty(),
                "pid": sample.process_id,
                "image_sha256": sample.image_hash,
                "module_base": format!("0x{:X}", module.0),
                "record": record,
                "records_found": found.len(),
                "moving": moving.iter().map(|a| format!("0x{a:X}")).collect::<Vec<_>>(),
                "level_hits": level_hits,
                "paths": paths_out,
                "prior_paths_checked": prior_total,
                "prior_paths_alive": prior_alive,
                "records": summary,
            });
            println!("{}", serde_json::to_string_pretty(&report)?);
            return Ok(());
        }
        #[cfg(not(windows))]
        return Err("--discover-record reads a live Windows client".into());
    }

    // Memory carry-over on the running client: sample the pack's memory bindings read-only
    // (PROCESS_VM_READ only; no hooks, writes or input) on a screen-trusted build and judge them
    // against memory-carry.json, writing a memory_read admission on a carry.
    if args.iter().any(|a| a == "--memory-carry") {
        #[cfg(windows)]
        {
            use maelstrom_platform::client_probe::ClientProcessProbe;
            let get_arg = |flag: &str| -> Option<String> {
                args.iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                    .cloned()
            };
            let slug = get_arg("--slug").ok_or("Missing --slug for --memory-carry")?;
            let hwnd: u64 = get_arg("--hwnd")
                .ok_or("Missing --hwnd for --memory-carry")?
                .parse()
                .map_err(|e| format!("--hwnd: {e}"))?;
            let games =
                std::path::PathBuf::from(get_arg("--games-dir").unwrap_or_else(|| "games".into()));
            let data = get_arg("--data-dir").map(std::path::PathBuf::from);
            let ws = games.join(&slug);
            let manifest = maelstrom_core::adapter_manifest::AdapterManifest::from_json(
                &std::fs::read_to_string(ws.join("manifest.json"))?,
            )
            .map_err(|e| format!("{e:?}"))?;
            let pin = manifest.game_build_fingerprint.unwrap_or_default();
            let sample = maelstrom_platform::client_probe::WindowsClientProcessProbe
                .sample_hwnd(hwnd)
                .ok_or("no readable process owns that window")?;
            let scanner = maelstrom_platform::memory_scan::ProcessScanner::open(sample.process_id)?;
            let (base, size) = scanner
                .main_module()
                .ok_or("main module range unavailable")?;
            let mut reader =
                maelstrom_platform::client_memory::Win32ReadOnlyMemoryReader::open_pid(
                    sample.process_id,
                )?;
            let started = std::time::Instant::now();
            let observed = sample.image_hash.clone();
            let report = maelstrom_platform::memory_carry_host::carry_memory(
                &ws,
                data.as_deref(),
                &observed,
                &pin,
                size,
                |profile| {
                    // Every binding names its module; the main executable is the only one mapped.
                    let modules = profile
                        .bindings
                        .values()
                        .map(|b| {
                            (
                                b.module.clone(),
                                maelstrom_core::memory_plane::ModuleRegion {
                                    base_addr: base,
                                    image_size: size,
                                },
                            )
                        })
                        .collect();
                    let ctx = maelstrom_core::memory_plane::MemoryEvaluationContext {
                        observed_image_sha256: observed.clone(),
                        modules,
                        require_verified_status: false,
                        timestamp_ns: started.elapsed().as_nanos().min(u64::MAX as u128) as u64 + 1,
                        epoch_generation: 1,
                    };
                    maelstrom_core::memory_plane::evaluate_memory_profile(
                        profile,
                        &ctx,
                        &mut reader,
                    )
                },
                |ms| std::thread::sleep(std::time::Duration::from_millis(u64::from(ms))),
            )
            .map_err(std::io::Error::other)?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            if report["ok"] != true {
                std::process::exit(2);
            }
            return Ok(());
        }
        #[cfg(not(windows))]
        return Err("--memory-carry reads a live Windows client".into());
    }

    // Screen carry-over for a changed executable: judge one saved frame against the pack's
    // screen-carry.json, writing a screen-only admission on a carry (`--record` instead prints a
    // new policy from a reference-build frame). Reads files only; no window, input or memory.
    if args.iter().any(|a| a == "--screen-carry") {
        let get_arg = |flag: &str| -> Option<String> {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let slug = get_arg("--slug").ok_or("Missing --slug for --screen-carry")?;
        let games =
            std::path::PathBuf::from(get_arg("--games-dir").unwrap_or_else(|| "games".into()));
        let sha = get_arg("--observed").ok_or("Missing --observed <SHA256> for --screen-carry")?;
        let frame = std::path::PathBuf::from(get_arg("--frame").ok_or("Missing --frame <BGRA>")?);
        let dim = |f: &str| -> Result<u32, String> {
            get_arg(f)
                .ok_or(format!("Missing {f}"))?
                .parse()
                .map_err(|e| format!("{f}: {e}"))
        };
        let (w, h) = (dim("--width")?, dim("--height")?);
        let ws = games.join(&slug);
        if let Some(rois) = get_arg("--record") {
            let rois: Vec<String> = rois.split(',').map(str::to_string).collect();
            // --frames <list>: one "path width height" per line, averaged; else the one --frame.
            let mut frames = vec![maelstrom_platform::screen_carry_host::ReferenceFrame {
                path: frame.clone(),
                width: w,
                height: h,
            }];
            if let Some(list) = get_arg("--frames") {
                for line in std::fs::read_to_string(&list)?
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                {
                    let mut parts = line.rsplitn(3, char::is_whitespace);
                    let (hh, ww, p) = (parts.next(), parts.next(), parts.next());
                    let (Some(hh), Some(ww), Some(p)) = (hh, ww, p) else {
                        return Err(format!("--frames line needs path width height: {line}").into());
                    };
                    frames.push(maelstrom_platform::screen_carry_host::ReferenceFrame {
                        path: p.trim().into(),
                        width: ww.parse().map_err(|e| format!("{line}: {e}"))?,
                        height: hh.parse().map_err(|e| format!("{line}: {e}"))?,
                    });
                }
            }
            let min_match = get_arg("--min-match")
                .map(|m| m.parse::<f32>())
                .transpose()
                .map_err(|e| format!("--min-match: {e}"))?
                .unwrap_or(0.5);
            let policy = maelstrom_platform::screen_carry_host::record_policy(
                &ws, &sha, &frames, &rois, min_match,
            )
            .map_err(std::io::Error::other)?;
            println!("{}", serde_json::to_string_pretty(&policy)?);
            return Ok(());
        }
        let data = get_arg("--data-dir").map(std::path::PathBuf::from);
        let report = maelstrom_platform::screen_carry_host::carry_frame(
            &ws,
            data.as_deref(),
            &sha,
            &frame,
            w,
            h,
        )
        .map_err(std::io::Error::other)?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        if report["ok"] != true {
            std::process::exit(2);
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--layout-candidate") {
        #[cfg(feature = "w101-builtin")]
        {
            let get_arg = |flag: &str| -> Option<String> {
                args.iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                    .cloned()
            };
            let layout_path = get_arg("--layout")
                .ok_or("Missing --layout <REVIEWED_JSON> for --layout-candidate")?;
            let dump_path =
                get_arg("--dump").ok_or("Missing --dump <WIZTYPE_JSON> for --layout-candidate")?;
            let candidate_hash = get_arg("--candidate-hash")
                .ok_or("Missing --candidate-hash <HASH> for --layout-candidate")?;
            let selection_path = get_arg("--apply-selection");
            let out_layout_path = get_arg("--out-layout");
            let proposal_out = get_arg("--out");
            let (receipt, exit_code) = run_layout_candidate_command(
                Path::new(&layout_path),
                Path::new(&dump_path),
                &candidate_hash,
                selection_path.as_deref().map(Path::new),
                out_layout_path.as_deref().map(Path::new),
                proposal_out.as_deref().map(Path::new),
            )
            .map_err(std::io::Error::other)?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
            if exit_code != 0 {
                std::process::exit(exit_code);
            }
            return Ok(());
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            return Err("layout-candidate requires the w101-builtin feature".into());
        }
    }

    if let Some(position) = args.iter().position(|a| a == "--snapshot-file") {
        #[cfg(feature = "w101-builtin")]
        {
            let snapshot = Path::new(
                args.get(position + 1)
                    .ok_or("Missing argument for --snapshot-file")?,
            );
            let host_root = args
                .iter()
                .position(|a| a == "--host-root")
                .and_then(|index| args.get(index + 1))
                .map(Path::new)
                .unwrap_or_else(|| snapshot.parent().unwrap_or_else(|| Path::new(".")));
            let telemetry =
                maelstrom_platform::host_telemetry::from_snapshot_file(host_root, snapshot)?;
            println!("host telemetry: {telemetry:?}");
            return Ok(());
        }
        #[cfg(not(feature = "w101-builtin"))]
        {
            let _ = position;
            return Err("--snapshot-file requires `--features w101-builtin`".into());
        }
    }

    #[cfg(not(feature = "w101-builtin"))]
    {
        let _ = (
            args,
            OperatingMode::Normal,
            InteractionViewport::new(1, 1),
            NormalizedInteractionScaler::new(InteractionViewport::new(1, 1)),
        );
        Err("Legacy built-in W101 runner flags require `--features w101-builtin`; use --serve-pipe, --serve-mcp, --onboard, or --mpck in pure game-neutral mode.".into())
    }
    #[cfg(feature = "w101-builtin")]
    run_legacy_w101_cli(args)
}

#[cfg(feature = "w101-builtin")]
fn run_legacy_w101_cli(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let mut target_title = "WizardGraphicalClient".to_string();
    let mut mode = OperatingMode::Normal;
    let mut dry_run = false;
    let mut repl_mode = false;
    let mut combat_farm = false;
    let mut ticks: Option<usize> = None;
    let mut tick_ms: u64 = 50;
    let mut focus_lock = true;
    let mut inverted_safety = false;
    let mut overlay_enabled = true;
    let mut data_dir: Option<std::path::PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--title" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --title".into());
                }
                target_title = args[i].clone();
            }
            "--mode" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --mode".into());
                }
                mode = match args[i].to_lowercase().as_str() {
                    "safe" => OperatingMode::Safe,
                    _ => OperatingMode::Normal,
                };
            }
            "--ticks" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --ticks".into());
                }
                ticks = Some(args[i].parse()?);
            }
            "--tick-ms" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --tick-ms".into());
                }
                tick_ms = args[i].parse::<u64>()?.max(1);
            }
            "--dry-run" => {
                dry_run = true;
            }
            "--data-dir" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --data-dir".into());
                }
                data_dir = Some(std::path::PathBuf::from(&args[i]));
            }
            "--repl" => {
                repl_mode = true;
            }
            "--combat-farm" => {
                combat_farm = true;
            }
            "--focus-lock" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --focus-lock".into());
                }
                focus_lock = args[i].parse().unwrap_or(true);
            }
            "--inverted-safety" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --inverted-safety".into());
                }
                inverted_safety = args[i].parse().unwrap_or(false);
            }
            "--overlay" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing argument for --overlay".into());
                }
                overlay_enabled = args[i].parse().unwrap_or(true);
            }
            unknown => {
                return Err(format!("Unknown option: {}", unknown).into());
            }
        }
        i += 1;
    }

    let max_ticks = ticks.unwrap_or(if dry_run { 10 } else { 100 });

    println!(
        "[MaelstromRunner] Starting platform runner (title='{}', mode={:?}, dry_run={}, combat_farm={}, max_ticks={})",
        target_title, mode, dry_run, combat_farm, max_ticks
    );

    let runner_cfg = PlatformRunnerConfig {
        target_title: target_title.clone(),
        auto_attach: true,
        fallback_dimensions: (1280, 720),
    };

    let focus_config = FocusSupervisorConfig {
        focus_lock_enabled: focus_lock,
        snap_grace_ms: 500.0,
        user_takeover_threshold_ms: 400.0,
        inverted_safety: if inverted_safety {
            InvertedSafetyPolicy::HazardEvasiveRetreat {
                retreat_key_code: 0x53, // 'S' key
                retreat_duration_ms: 300.0,
            }
        } else {
            InvertedSafetyPolicy::ImmediateSafeStop
        },
        session_budget_ms: None,
        runaway_cycle_threshold: 15,
    };

    let evaluator = CombatTurnEvaluator::new(MagicSchool::Fire, 1.25);
    let scaler = NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720));

    if dry_run {
        let window_tracker = Arc::new(MockWindowTracker::new());
        let capturer = Arc::new(MockScreenCapturer::new());
        let actuator = Arc::new(FailSafeInputActuator::new_with_backend(
            Arc::new(MockRawBackend::new()),
            SafeActuatorConfig::default(),
        ));

        // Pre-register synthetic window for dry-run
        window_tracker.register_window(&target_title, 0x1001, (0, 0, 1280, 720));
        window_tracker.set_foreground(Some(0x1001));
        capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);

        let focus_sup = FocusSupervisor::new(0x1001, focus_config, 0.0);
        let mut runner = PlatformRuntimeRunner::new(
            runner_cfg,
            window_tracker.clone(),
            capturer.clone(),
            actuator.clone(),
            AutonomousEngineConfig::default(),
            evaluator,
            scaler,
            mode,
            0x20261124,
        )
        .with_focus_supervisor(focus_sup, window_tracker.clone());

        if overlay_enabled {
            let overlay = DeckbookOverlayCoordinator::with_default_folio(0x1001);
            runner = runner.with_deckbook_overlay(overlay);
        }

        if !repl_mode {
            runner.start(0.0);
        }
        run_runner_session(
            &mut runner,
            repl_mode,
            combat_farm,
            max_ticks,
            tick_ms,
            true,
            None,
        )?;
        println!(
            "[MaelstromRunner] Dry-run complete. Actuator clean: {}",
            actuator.is_clean()
        );
        return Ok(());
    }

    #[cfg(windows)]
    {
        // A live run is an input owner: it takes the data-directory lease the resident host locks
        // and the per-user lease the C# app locks, so neither can drive the client alongside
        // it. Declared first, so both are released after the runner.
        let lease_dir = data_dir.ok_or(
            "Live runs require --data-dir <DIR> (the resident host's lease directory); use --dry-run for offline runs.",
        )?;
        let _input_lease = maelstrom_platform::user_input_lease::UserInputLease::acquire(
            "maelstrom-runner",
            &maelstrom_platform::user_input_lease::known_local_app_data()?,
            &lease_dir,
        )?;
        // E-005e: install global WH_KEYBOARD_LL / WH_MOUSE_LL hooks so physical Escape and user
        // takeover are captured between ticks and during the pre-start countdown. Fail closed if
        // hook installation fails.
        let ll_hook_state =
            maelstrom_platform::ll_input_hooks::LlHookSharedState::new(RUNNER_LL_EXEMPT_TAG);
        let _ll_hook_guard = maelstrom_platform::ll_input_hooks::LlHookThreadGuard::start_shared(
            ll_hook_state.clone(),
        )
        .map_err(|e| format!("Failed to install live runner low-level safety hooks: {e}"))?;

        let window_tracker = Arc::new(WinWindowTracker);
        let capturer = Arc::new(WinScreenCapturer);
        let actuator = Arc::new(FailSafeInputActuator::new_native(
            SafeActuatorConfig::default(),
        ));

        let mut runner = PlatformRuntimeRunner::new(
            runner_cfg,
            window_tracker.clone(),
            capturer,
            actuator.clone(),
            AutonomousEngineConfig::default(),
            evaluator,
            scaler,
            mode,
            0x20261124,
        );

        match runner.attach() {
            Ok(hwnd) => {
                println!("[MaelstromRunner] Attached to HWND 0x{:X}", hwnd);
                let focus_sup = FocusSupervisor::new(hwnd, focus_config, 0.0);
                runner = runner.with_focus_supervisor(focus_sup, window_tracker);
                if overlay_enabled {
                    let overlay = DeckbookOverlayCoordinator::with_default_folio(hwnd);
                    match maelstrom_platform::overlay_window::DeckbookOverlayManager::new_native(
                        overlay,
                    ) {
                        Ok(mgr) => {
                            runner = runner.with_overlay_manager(mgr);
                            println!(
                                "[MaelstromRunner] Attached native Win32 layered overlay window"
                            );
                        }
                        Err(e) => {
                            println!("[MaelstromRunner] Fallback to mock overlay window: {}", e);
                            runner = runner.with_deckbook_overlay(
                                DeckbookOverlayCoordinator::with_default_folio(hwnd),
                            );
                        }
                    }
                }
            }
            Err(e) => {
                println!(
                    "[MaelstromRunner] Notice: Target window '{}' not yet active: {}",
                    target_title, e
                );
            }
        }

        // E-005e: visible 3-second pre-start countdown before any live run begins dispatching.
        let mut countdown_probe =
            maelstrom_platform::focus_supervisor::OsHumanActivityProbe::new(8);
        let _ = countdown_probe.poll(); // prime cursor baseline
        match run_pre_start_countdown(
            LIVE_PRE_START_COUNTDOWN_MS,
            LIVE_COUNTDOWN_POLL_MS,
            Some(&ll_hook_state),
            || countdown_probe.poll(),
            std::thread::sleep,
        ) {
            PreStartCountdownOutcome::Completed => {}
            PreStartCountdownOutcome::AbortedHardStop => {
                println!(
                    "[MaelstromRunner] Escape hard-stop during pre-start countdown; aborting with zero inputs dispatched."
                );
                runner.detach();
                return Ok(());
            }
            PreStartCountdownOutcome::AbortedUserTakeover => {
                println!(
                    "[MaelstromRunner] User takeover during pre-start countdown; aborting with zero inputs dispatched."
                );
                runner.detach();
                return Ok(());
            }
        }

        if runner.is_attached() && !repl_mode {
            runner.start(0.0);
        }

        run_runner_session(
            &mut runner,
            repl_mode,
            combat_farm,
            max_ticks,
            tick_ms,
            false,
            Some(&ll_hook_state),
        )?;
        runner.detach();
        println!("[MaelstromRunner] Execution finished.");
        Ok(())
    }

    #[cfg(not(windows))]
    {
        println!("[MaelstromRunner] Non-Windows OS detected. Live desktop attachment requires Windows. Use --dry-run.");
        Ok(())
    }
}

/// Visible pre-start countdown before live standalone runner actuation begins (`AGENTS.md` & E-005e),
/// matching `DispatchSupervisor`'s 3-second pre-resume countdown.
#[cfg(feature = "w101-builtin")]
const LIVE_PRE_START_COUNTDOWN_MS: u64 = 3_000;

/// Poll slice during the pre-start countdown so Escape / takeover aborts within 100 ms.
#[cfg(feature = "w101-builtin")]
const LIVE_COUNTDOWN_POLL_MS: u64 = 100;

/// Maelstrom self-exemption `dwExtraInfo` tag (`"MAEL"`) shared with low-level Win32 hooks.
#[cfg(feature = "w101-builtin")]
const RUNNER_LL_EXEMPT_TAG: usize = maelstrom_platform::ll_input_hooks::MAELSTROM_LL_EXEMPT_TAG;

/// Result of the visible pre-start countdown before live actuation.
#[cfg(feature = "w101-builtin")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreStartCountdownOutcome {
    Completed,
    AbortedHardStop,
    AbortedUserTakeover,
}

/// Runs a visible pre-start countdown (`countdown_ms`) before live actuation begins (E-005e).
/// Checks LL hook latches and the caller's input probe every `poll_ms` slice so physical Escape
/// or human takeover aborts before tick 1 with zero inputs dispatched.
#[cfg(feature = "w101-builtin")]
fn run_pre_start_countdown<F, S>(
    countdown_ms: u64,
    poll_ms: u64,
    ll_hooks: Option<&std::sync::Arc<maelstrom_platform::ll_input_hooks::LlHookSharedState>>,
    mut poll_input: F,
    mut sleep_fn: S,
) -> PreStartCountdownOutcome
where
    F: FnMut() -> (bool, bool),
    S: FnMut(std::time::Duration),
{
    use std::sync::atomic::Ordering;

    let step = poll_ms.max(1);
    let mut elapsed: u64 = 0;
    let mut last_announced_sec: Option<u64> = None;
    loop {
        if let Some(ll) = ll_hooks {
            if ll.hard_stop.load(Ordering::Acquire) {
                return PreStartCountdownOutcome::AbortedHardStop;
            }
            if ll.human_takeover.load(Ordering::Acquire) {
                return PreStartCountdownOutcome::AbortedUserTakeover;
            }
        }
        let (mouse_moved, esc_pressed) = poll_input();
        if esc_pressed {
            return PreStartCountdownOutcome::AbortedHardStop;
        }
        if mouse_moved {
            return PreStartCountdownOutcome::AbortedUserTakeover;
        }
        if elapsed >= countdown_ms {
            return PreStartCountdownOutcome::Completed;
        }
        let remaining_sec = (countdown_ms - elapsed).div_ceil(1_000);
        if last_announced_sec != Some(remaining_sec) {
            println!(
                "[MaelstromRunner] Live run starting in {remaining_sec}s (press Escape or move mouse to cancel)..."
            );
            last_announced_sec = Some(remaining_sec);
        }
        let wait = (countdown_ms - elapsed).min(step);
        sleep_fn(std::time::Duration::from_millis(wait));
        elapsed = elapsed.saturating_add(wait);
    }
}

/// Derives the caller-side verification precondition for `PlatformRuntimeRunner::tick`
/// (E-005b: never pass a hardcoded `true` literal). Inside `tick`, screen capture and
/// recovery constraints further gate `effective_verified` for `FocusSupervisor` and
/// `AutonomousGameEngine`, allowing the runaway watchdog to trigger on repeated failures.
/// Mouse activity is deliberately not part of it: `tick` takes it separately to pause and
/// detect takeover, and counting it here would let the watchdog end a session on mouse movement.
#[cfg(feature = "w101-builtin")]
fn derive_runner_tick_verified(runner: &PlatformRuntimeRunner) -> bool {
    runner.is_attached() && runner.truth_constraints_clear()
}

#[cfg(feature = "w101-builtin")]
fn stop_on_hard_stop(
    runner: &mut PlatformRuntimeRunner,
    ll_hooks: Option<&std::sync::Arc<maelstrom_platform::ll_input_hooks::LlHookSharedState>>,
    now_ms: f64,
) -> bool {
    let latched =
        ll_hooks.is_some_and(|ll| ll.hard_stop.load(std::sync::atomic::Ordering::Acquire));
    if latched {
        println!(
            "[MaelstromRunner] Low-level Escape hard-stop latched; stopping runner and releasing inputs."
        );
        runner.stop(now_ms);
    }
    latched
}

#[cfg(feature = "w101-builtin")]
fn run_runner_session(
    runner: &mut PlatformRuntimeRunner,
    repl_mode: bool,
    combat_farm: bool,
    max_ticks: usize,
    tick_ms: u64,
    verbose_dry_run: bool,
    ll_hooks: Option<&std::sync::Arc<maelstrom_platform::ll_input_hooks::LlHookSharedState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::atomic::Ordering;

    if combat_farm {
        runner.start_combat_farming(None);
        println!("[MaelstromRunner] CombatFarmingLoop registered and started.");
    }

    if repl_mode {
        run_interactive_repl(runner, ll_hooks)?;
        runner.detach();
        return Ok(());
    }

    let start_instant = std::time::Instant::now();
    let frame_period = std::time::Duration::from_millis(tick_ms.max(1));
    let mut activity_probe = maelstrom_platform::focus_supervisor::OsHumanActivityProbe::new(8);

    for tick in 1..=max_ticks {
        let now_ms = if verbose_dry_run {
            (tick as f64) * (tick_ms.max(1) as f64)
        } else {
            start_instant.elapsed().as_secs_f64() * 1000.0
        };
        if stop_on_hard_stop(runner, ll_hooks, now_ms) {
            break;
        }
        let ll_mouse_moved = match (ll_hooks, runner.engine().supervisor().mode()) {
            (Some(ll), OperatingMode::Safe) => {
                if ll.human_takeover.load(Ordering::Acquire) {
                    println!(
                        "[MaelstromRunner] Low-level human takeover latched in SAFE mode; pausing runner and releasing inputs."
                    );
                    runner.pause(now_ms);
                    break;
                }
                false
            }
            (Some(ll), OperatingMode::Normal) => {
                if ll.explicit_takeover.load(Ordering::Acquire) {
                    println!(
                        "[MaelstromRunner] Low-level keyboard/click takeover latched; pausing runner and releasing inputs."
                    );
                    runner.pause(now_ms);
                    break;
                }
                // AGENTS.md NORMAL mode: mouse motion pauses dispatch via DispatchSupervisor and
                // auto-resumes after >= 3s quiet + >= 3s countdown unless sustained takeover trips
                // FocusSupervisor::UserTakeover.
                ll.mouse_activity.swap(false, Ordering::AcqRel)
            }
            (None, _) => false,
        };
        let frame_start = std::time::Instant::now();
        let (probe_mouse_moved, esc_pressed) = if verbose_dry_run {
            (false, false)
        } else {
            activity_probe.poll()
        };
        if esc_pressed {
            println!(
                "[MaelstromRunner] Escape key detected; stopping runner and releasing inputs."
            );
            runner.stop(now_ms);
            break;
        }
        let mouse_moved = probe_mouse_moved || ll_mouse_moved;
        let tick_verified = derive_runner_tick_verified(runner);
        let report = runner.tick(
            now_ms,
            None,
            &[],
            None,
            None,
            None,
            None,
            mouse_moved,
            tick_verified,
        );
        if report.focus_state == Some(maelstrom_platform::focus_supervisor::FocusState::SafeHalt) {
            println!(
                "[MaelstromRunner] FocusSupervisor entered SafeHalt at cycle {} (capture_ok={}, verified={}); stopping session.",
                report.cycle_number, report.capture_ok, report.verified
            );
            break;
        }

        let should_log = tick == 1
            || tick == max_ticks
            || (verbose_dry_run && tick % 5 == 0)
            || (!verbose_dry_run && tick % 10 == 0);
        if should_log {
            if verbose_dry_run {
                let diag_str = report
                    .dialogue_state
                    .as_ref()
                    .map_or(String::new(), |d| format!(" dialogue={:?}", d));
                let combat_str = report
                    .combat_phase
                    .as_ref()
                    .map_or(String::new(), |p| format!(" combat_phase={:?}", p));
                println!(
                    "  [Cycle {:03}] time={:.0}ms state={:?} supervisor={:?} focused={} focus_state={:?} overlay_dock={} overlay_render={} clean={}{}{}",
                    report.cycle_number,
                    report.timestamp_ms,
                    report.engine_state,
                    report.supervisor_state,
                    report.is_focused,
                    report.focus_state,
                    report.overlay_dock_visible,
                    report.overlay_surface_rendered,
                    report.is_clean,
                    diag_str,
                    combat_str,
                );
            } else {
                println!(
                    "  [Cycle {:03}] hwnd={:?} focused={} state={:?} supervisor={:?} clean={}",
                    report.cycle_number,
                    report.hwnd,
                    report.is_focused,
                    report.engine_state,
                    report.supervisor_state,
                    report.is_clean
                );
            }
        }

        if !verbose_dry_run && tick < max_ticks {
            let elapsed = frame_start.elapsed();
            let adaptive_period = std::time::Duration::from_millis(
                runner
                    .recommended_tick_ms()
                    .min(frame_period.as_millis().max(1) as u64),
            );
            if elapsed < adaptive_period {
                std::thread::sleep(adaptive_period - elapsed);
            }
        }
    }

    let bc = runner.last_broadcast();
    let timer_snap = runner.w101_timer_snapshot(bc.timestamp_ms);
    println!(
        "[DataService] seq={} build={} timers(energy_regen={:.3}/min, home_ready={}, commons_ready={}) triggers={} wal_frames={}",
        bc.sequence,
        bc.available_data.build_hash,
        timer_snap.energy_regen_per_min,
        timer_snap.home_teleport_ready,
        timer_snap.commons_teleport_ready,
        runner.triggered_outputs().len(),
        runner.flight_recorder().len()
    );
    runner.detach();
    Ok(())
}

#[cfg(feature = "w101-builtin")]
fn run_interactive_repl(
    runner: &mut PlatformRuntimeRunner,
    ll_hooks: Option<&std::sync::Arc<maelstrom_platform::ll_input_hooks::LlHookSharedState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut session = CliSessionExecutor::new();
    let stdin = io::stdin();
    let mut now_ms = 100.0;
    println!("[MaelstromREPL] Interactive CLI active. Type 'help' for commands, 'stop' to exit.");

    loop {
        print!("maelstrom> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        // Typing at the prompt is itself human input, so only the Escape hard-stop applies here.
        if stop_on_hard_stop(runner, ll_hooks, now_ms) {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match session.execute_line(runner, trimmed, now_ms) {
            Ok(rep) => {
                println!("{}", rep.output_text);
                if rep.should_exit {
                    break;
                }
            }
            Err(e) => eprintln!("Error: {}", e),
        }
        now_ms += 100.0;
    }
    Ok(())
}

/// Runs the fail-closed `PROP-RECORDING-ENV-01` recorded encounter replay harness through
/// `RustJobDeckHost` (`recording-env-import` -> `recording-env-publish` -> `cleanup-verify`).
/// Verifies asset path safety, real disk SHA-256 digests, `may_dispatch == false` lock on every
/// published frame, single-provider ablation matrix when `ablate_all` is set, and zero held leases.
fn run_replay_recording_harness(
    manifest_path: &Path,
    recording_dir: &Path,
    data_dir: &Path,
    mode: &str,
    ablate_all: bool,
    decision_time_ms: Option<u64>,
    out_path: Option<&Path>,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    use maelstrom_core::recording_env::RecordingManifest;

    let raw_manifest = match std::fs::read_to_string(manifest_path) {
        Ok(s) => s,
        Err(e) => {
            return Ok(serde_json::json!({
                "ok": false,
                "error": format!("read manifest '{}': {e}", manifest_path.display()),
            }));
        }
    };
    let manifest: RecordingManifest = match serde_json::from_str(&raw_manifest) {
        Ok(m) => m,
        Err(e) => {
            return Ok(serde_json::json!({
                "ok": false,
                "error": format!("parse manifest '{}': {e}", manifest_path.display()),
            }));
        }
    };
    if manifest.frames.is_empty() {
        return Ok(serde_json::json!({
            "ok": false,
            "error": "manifest contains zero frames",
        }));
    }
    for asset in &manifest.assets {
        // Shared check: also rejects rooted "/x" paths, which are not `is_absolute` on Windows.
        if !maelstrom_core::recording_env::is_safe_relative_asset_path(&asset.relative_path) {
            return Ok(serde_json::json!({
                "ok": false,
                "error": format!("unsafe asset relative_path '{}'", asset.relative_path),
            }));
        }
    }

    let _ = std::fs::create_dir_all(data_dir);
    let mut host =
        maelstrom_platform::deck_pipe_server::RustJobDeckHost::open(data_dir, None, None, 0)?;

    let import_req = serde_json::json!({
        "command": "recording-env-import",
        "manifest_path": manifest_path.to_string_lossy(),
        "recording_dir": recording_dir.to_string_lossy(),
    });
    let import_raw = host.handle_command(&import_req.to_string(), 1);
    let import_val: serde_json::Value =
        serde_json::from_str(&import_raw).unwrap_or_else(|_| serde_json::json!({ "ok": false }));
    let import_ok = import_val
        .get("ok")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        && import_val
            .get("physical_dispatch_allowed")
            .and_then(|v| v.as_bool())
            == Some(false);
    if !import_ok {
        return Ok(serde_json::json!({
            "ok": false,
            "stage": "recording-env-import",
            "import": import_val,
        }));
    }

    let target_times: Vec<u64> = match decision_time_ms {
        Some(t) => vec![t],
        None => manifest
            .frames
            .iter()
            .map(|f| f.clock.virtual_time_ms)
            .collect(),
    };
    let modes: Vec<&str> = if ablate_all {
        vec!["pixels_only", "ui_tree_only", "telemetry_only", "fused_all"]
    } else {
        vec![mode]
    };

    let mut ablation_results = Vec::new();
    let mut dispatch_guard_intact = true;
    let mut primary_mode_complete = false;
    let mut tick_seq = 2u64;

    for m in &modes {
        let mut ticks = Vec::new();
        let mut resolved = 0usize;
        for &t in &target_times {
            let pub_req = serde_json::json!({
                "command": "recording-env-publish",
                "decision_time_ms": t,
                "mode": m,
            });
            let pub_raw = host.handle_command(&pub_req.to_string(), tick_seq);
            tick_seq = tick_seq.saturating_add(1);
            let pub_val: serde_json::Value = serde_json::from_str(&pub_raw)
                .unwrap_or_else(|_| serde_json::json!({ "ok": false }));
            let tick_ok = pub_val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
            if tick_ok {
                resolved += 1;
                if pub_val.get("may_dispatch").and_then(|v| v.as_bool()) != Some(false) {
                    dispatch_guard_intact = false;
                }
            }
            ticks.push(pub_val);
        }
        let mode_complete = resolved == target_times.len() && !target_times.is_empty();
        if (!ablate_all && *m == mode) || (ablate_all && *m == "fused_all") {
            primary_mode_complete = mode_complete;
        }
        ablation_results.push(serde_json::json!({
            "mode": m,
            "resolved_frames": resolved,
            "total_frames": target_times.len(),
            "complete": mode_complete,
            "ticks": ticks,
        }));
    }

    let cleanup_raw = host.handle_command(r#"{"command":"cleanup-verify"}"#, tick_seq);
    let cleanup_val: serde_json::Value =
        serde_json::from_str(&cleanup_raw).unwrap_or_else(|_| serde_json::json!({ "ok": false }));
    let cleanup_ok = cleanup_val
        .get("ok")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        && cleanup_val.get("lease_held").and_then(|v| v.as_bool()) == Some(false);

    let overall_ok = import_ok && primary_mode_complete && dispatch_guard_intact && cleanup_ok;
    let receipt = serde_json::json!({
        "ok": overall_ok,
        "session_id": manifest.session_id,
        "game_id": manifest.game_id,
        "ablate_all": ablate_all,
        "dispatch_guard_intact": dispatch_guard_intact,
        "import": import_val,
        "modes": ablation_results,
        "cleanup": cleanup_val,
    });
    if let Some(out) = out_path {
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(
            out,
            serde_json::to_string_pretty(&receipt).unwrap_or_else(|_| receipt.to_string()),
        )?;
    }
    Ok(receipt)
}

/// Where a path lands on disk, so that `a/x`, `a/b/../x` and (on Windows) `A/X` compare equal.
/// A file that does not exist yet is placed under its resolved parent.
fn path_identity(path: &Path) -> Result<String, String> {
    let absolute =
        std::path::absolute(path).map_err(|e| format!("resolve path '{}': {e}", path.display()))?;
    let resolved = std::fs::canonicalize(&absolute).unwrap_or_else(|_| {
        match (absolute.parent(), absolute.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map_or_else(|_| absolute.clone(), |parent| parent.join(name)),
            _ => absolute.clone(),
        }
    });
    let text = resolved.to_string_lossy().into_owned();
    Ok(if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    })
}

/// Fails before anything is written if an output would land on an input or on another output.
/// Hard links are not detected.
fn refuse_colliding_outputs(
    inputs: &[(&str, &Path)],
    outputs: &[(&str, Option<&Path>)],
) -> Result<(), String> {
    let mut taken: Vec<(&str, String)> = Vec::new();
    for (flag, path) in inputs {
        taken.push((flag, path_identity(path)?));
    }
    for (flag, path) in outputs {
        let Some(path) = path else { continue };
        let identity = path_identity(path)?;
        if let Some((other, _)) = taken.iter().find(|(_, seen)| *seen == identity) {
            return Err(format!(
                "{flag} must differ from {other}; never overwrite an input or another output: '{}'",
                path.display()
            ));
        }
        taken.push((flag, identity));
    }
    Ok(())
}

/// Offline CLI handler for `--build-diff`: loads old/new decompile exports with CRLF→LF
/// normalization, generates an [`maelstrom_platform::build_diff::UpdateHashReport`], and
/// optionally appends findings into a [`maelstrom_core::hypothesis_ledger::HypothesisLedger`]
/// without ever writing any build allowlist or reading live process memory.
fn run_build_diff_command(
    old_path: &Path,
    new_path: &Path,
    new_hash: &str,
    reviewed_hash: &str,
    ledger_out: Option<&Path>,
    report_out: Option<&Path>,
) -> Result<serde_json::Value, String> {
    use maelstrom_core::hypothesis_ledger::{DiffFindingInput, HypothesisLedger};
    use maelstrom_platform::build_diff::{build_update_hash_report_from_files, diff_build_files};

    if new_hash.trim().is_empty() || reviewed_hash.trim().is_empty() {
        return Err("new_hash and reviewed_hash must not be empty".to_string());
    }
    refuse_colliding_outputs(
        &[("--old", old_path), ("--new", new_path)],
        &[("--ledger-out", ledger_out), ("--out", report_out)],
    )?;

    let report = build_update_hash_report_from_files(
        new_hash.trim(),
        reviewed_hash.trim(),
        old_path,
        new_path,
    )?;

    let mut ledger_entries: Option<usize> = None;
    let mut ledger_blockers: Option<usize> = None;
    if let Some(ledger_path) = ledger_out {
        let mut ledger = if ledger_path.is_file() {
            let raw = std::fs::read_to_string(ledger_path)
                .map_err(|e| format!("read ledger '{}': {e}", ledger_path.display()))?;
            HypothesisLedger::from_json(&raw)
                .map_err(|e| format!("parse ledger '{}': {e}", ledger_path.display()))?
        } else {
            HypothesisLedger::new()
        };
        let findings = diff_build_files(old_path, new_path)?;
        let inputs: Vec<DiffFindingInput> =
            findings.iter().map(|f| f.to_hypothesis_input()).collect();
        let _ = ledger
            .add_findings(new_hash.trim(), &inputs)
            .map_err(|e| format!("update hypothesis ledger: {e}"))?;
        if let Some(parent) = ledger_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir '{}': {e}", parent.display()))?;
            }
        }
        let encoded = ledger
            .to_json()
            .map_err(|e| format!("serialize hypothesis ledger: {e}"))?;
        std::fs::write(ledger_path, encoded)
            .map_err(|e| format!("write ledger '{}': {e}", ledger_path.display()))?;
        ledger_entries = Some(ledger.len());
        ledger_blockers = Some(ledger.promotion_blockers(new_hash.trim()).len());
    }

    let receipt = serde_json::json!({
        "ok": report.safe_to_review,
        "report": report,
        "ledger_entries": ledger_entries,
        "ledger_promotion_blockers": ledger_blockers,
        "ledger_path": ledger_out.map(|p| p.display().to_string()),
    });

    if let Some(out_path) = report_out {
        if let Some(parent) = out_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir '{}': {e}", parent.display()))?;
            }
        }
        std::fs::write(
            out_path,
            serde_json::to_string_pretty(&receipt).unwrap_or_else(|_| receipt.to_string()),
        )
        .map_err(|e| format!("write report '{}': {e}", out_path.display()))?;
    }

    Ok(receipt)
}

/// Offline CLI handler for `--layout-candidate`: generates a digest-bound candidate layout
/// proposal from a reviewed layout JSON and an offline `wiztype` dump, explicitly consumes
/// [`maelstrom_core::conformal_drift::CardRecheckVerdict`] into a structured card-trust action,
/// and optionally applies a human-signed [`maelstrom_core::virtual_patch::ReviewSelection`] to
/// a separate `--out-layout` path (never mutating the reviewed input file in place).
#[cfg(feature = "w101-builtin")]
fn run_layout_candidate_command(
    layout_path: &Path,
    dump_path: &Path,
    candidate_hash: &str,
    selection_path: Option<&Path>,
    out_layout_path: Option<&Path>,
    proposal_out: Option<&Path>,
) -> Result<(serde_json::Value, i32), String> {
    use maelstrom_core::conformal_drift::CardRecheckVerdict;
    use maelstrom_core::virtual_patch::ReviewSelection;
    use maelstrom_w101::layout_candidate::{apply_approved_layout_patch, propose_layout_candidate};

    let mut inputs = vec![("--layout", layout_path), ("--dump", dump_path)];
    if let Some(selection) = selection_path {
        inputs.push(("--apply-selection", selection));
    }
    refuse_colliding_outputs(
        &inputs,
        &[("--out-layout", out_layout_path), ("--out", proposal_out)],
    )?;

    let reviewed_raw = std::fs::read_to_string(layout_path)
        .map_err(|e| format!("read layout '{}': {e}", layout_path.display()))?;
    let dump_raw = std::fs::read_to_string(dump_path)
        .map_err(|e| format!("read wiztype dump '{}': {e}", dump_path.display()))?;
    // `CandidatePatchSet` enforces a relative workspace path (rejecting rooted OS paths).
    let file_name = layout_path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| {
            !s.is_empty() && !s.contains('/') && !s.contains('\\') && *s != "." && *s != ".."
        })
        .ok_or_else(|| format!("invalid layout file name '{}'", layout_path.display()))?;
    let layout_path_str = format!("games/w101/{file_name}");

    let proposal =
        propose_layout_candidate(&layout_path_str, candidate_hash, &reviewed_raw, &dump_raw)?;

    // Explicitly consume CardRecheckVerdict so callers and pipelines cannot ignore drift.
    let (card_trust_action, requires_card_recheck) = match proposal.recheck_verdict {
        CardRecheckVerdict::Stable => ("keep_verified", false),
        CardRecheckVerdict::WarnDrift => ("warn_drift_require_review", true),
        CardRecheckVerdict::DowngradeToNeedsRecheck => ("downgrade_cards_to_needs_recheck", true),
    };

    let mut applied = false;
    let mut written_layout_path: Option<String> = None;
    if let Some(sel_path) = selection_path {
        let out_path = out_layout_path.ok_or_else(|| {
            "--out-layout <OUT_JSON> is required when --apply-selection is provided".to_string()
        })?;
        let sel_raw = std::fs::read_to_string(sel_path)
            .map_err(|e| format!("read selection '{}': {e}", sel_path.display()))?;
        let selection: ReviewSelection = serde_json::from_str(&sel_raw)
            .map_err(|e| format!("parse ReviewSelection '{}': {e}", sel_path.display()))?;
        let updated_opt = apply_approved_layout_patch(&proposal, &reviewed_raw, &selection)
            .map_err(|e| format!("apply_approved_layout_patch refused: {e:?}"))?;
        if let Some(updated) = updated_opt {
            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create dir '{}': {e}", parent.display()))?;
                }
            }
            std::fs::write(out_path, updated)
                .map_err(|e| format!("write updated layout '{}': {e}", out_path.display()))?;
            applied = true;
            written_layout_path = Some(out_path.display().to_string());
        }
    }

    let exit_code = if !requires_card_recheck || applied {
        0
    } else {
        2
    };
    let receipt = serde_json::json!({
        "ok": exit_code == 0,
        "recheck_verdict": proposal.recheck_verdict,
        "card_trust_action": card_trust_action,
        "requires_card_recheck": requires_card_recheck,
        "applied": applied,
        "written_layout_path": written_layout_path,
        "proposal": proposal,
    });

    if let Some(p_path) = proposal_out {
        if let Some(parent) = p_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create dir '{}': {e}", parent.display()))?;
            }
        }
        std::fs::write(
            p_path,
            serde_json::to_string_pretty(&receipt).unwrap_or_else(|_| receipt.to_string()),
        )
        .map_err(|e| format!("write proposal '{}': {e}", p_path.display()))?;
    }

    Ok((receipt, exit_code))
}

/// Parses the opt-in `--broadcast-port <PORT>` flag (`0..=65535`, loopback-only `127.0.0.1:<PORT>`).
/// Returns `Ok(None)` when omitted (disabled by default per `PROP-SEC-01`) and fails closed on
/// missing, duplicate, or invalid port arguments (`E-017b`).
fn parse_optional_broadcast_port(args: &[String]) -> Result<Option<u16>, String> {
    let mut found: Option<u16> = None;
    for (idx, arg) in args.iter().enumerate() {
        if arg == "--broadcast-port" {
            if found.is_some() {
                return Err("duplicate --broadcast-port flag".into());
            }
            let raw = args
                .get(idx + 1)
                .ok_or_else(|| "missing port value for --broadcast-port".to_string())?;
            let port = raw
                .parse::<u16>()
                .map_err(|_| format!("invalid --broadcast-port '{raw}'; expected 0..=65535"))?;
            found = Some(port);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_print_status_does_not_panic() {
        print_status();
    }

    #[test]
    fn test_print_help_does_not_panic() {
        print_help();
    }

    #[test]
    fn test_pure_rust_scorecard_passes_repo_baseline_fixture() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates")
            .parent()
            .expect("repo root");
        let fixture = repo_root
            .join("tools")
            .join("fixtures")
            .join("replay_scorecard_baseline.json");
        let raw = std::fs::read_to_string(&fixture).expect("read baseline fixture");
        let res = maelstrom_core::replay_scorecard::score_replay_report_json(
            &raw,
            maelstrom_core::replay_scorecard::ReplayScorecardThresholds::default(),
        )
        .expect("score baseline fixture");
        assert_eq!(
            res.status,
            maelstrom_core::replay_scorecard::ReplayGateStatus::Pass
        );
        assert!(res.observed_cases >= 20);
    }

    #[test]
    fn replay_recording_harness_verifies_hashes_publishes_and_runs_ablation_matrix() {
        use maelstrom_core::recording_env::{
            ClockAlignment, NeutralRecordedObservation, ObservationBinding, RecordedAssetKind,
            RecordedAssetRef, RecordedFrameRecord, RecordingManifest, ReplayModalityMask,
            ReplayNamespace, ViewportMetadata,
        };
        use std::collections::BTreeMap;

        let dir =
            std::env::temp_dir().join(format!("maelstrom-runner-rec-pos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let asset_bytes = br#"{"duel":"runner-test","round":1}"#;
        std::fs::write(dir.join("tel0.json"), asset_bytes).expect("write asset");
        let digest = maelstrom_core::virtual_patch::sha256_hex(asset_bytes);

        let ns = ReplayNamespace::new("runner-rec-01").expect("ns");
        let binding = ObservationBinding {
            target_session_id: "runner-rec-01".to_string(),
            target_window_id: "hwnd-11".to_string(),
            encounter_id: "enc-11".to_string(),
            actor_id: "wiz-1".to_string(),
            round: Some(1),
            revision: 1,
            card_instance_id: None,
        };
        let clock = ClockAlignment {
            source_clock_ms: 1000,
            virtual_time_ms: 1000,
            uncertainty_ms: 1,
            gap_ms: 0,
        };
        let obs = NeutralRecordedObservation {
            replay_namespace: ns,
            binding: binding.clone(),
            clock,
            modalities: ReplayModalityMask {
                pixels: false,
                ui_tree: false,
                telemetry: true,
            },
            in_combat: Some(true),
            entities: Vec::new(),
            party_vitals: Vec::new(),
            ordered_interrupts: Vec::new(),
            mitigation_expiries: Vec::new(),
            legal_action_candidates: Vec::new(),
            ui_tree_nodes: Vec::new(),
            events: Vec::new(),
            field_provenance: BTreeMap::new(),
            raw_unknown_fields: BTreeMap::new(),
        };
        let manifest = RecordingManifest {
            schema_version: 1,
            session_id: "runner-rec-01".to_string(),
            target_window_id: "hwnd-11".to_string(),
            game_id: "wizard101".to_string(),
            viewport: ViewportMetadata {
                width: 1280,
                height: 720,
                dpi: 96,
                build_id: "w101-runner".to_string(),
                schema_version: 1,
            },
            assets: vec![RecordedAssetRef {
                asset_id: "tel0".to_string(),
                relative_path: "tel0.json".to_string(),
                sha256: digest,
                kind: RecordedAssetKind::TelemetrySnapshot,
                byte_len: asset_bytes.len() as u64,
            }],
            frames: vec![RecordedFrameRecord {
                frame_id: "f0".to_string(),
                clock,
                binding,
                asset_ids: vec!["tel0".to_string()],
                pixel_observation: None,
                ui_tree_observation: None,
                telemetry_observation: Some(obs),
                raw_unknown_fields: BTreeMap::new(),
                scorer_truth: None,
            }],
        };
        let manifest_path = dir.join("manifest.json");
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).expect("json"),
        )
        .expect("write manifest");
        let receipt_path = dir.join("receipt.json");

        let receipt = run_replay_recording_harness(
            &manifest_path,
            &dir,
            &dir.join("host-data"),
            "fused_all",
            true,
            None,
            Some(&receipt_path),
        )
        .expect("harness");
        assert_eq!(receipt["ok"], true, "{receipt}");
        assert_eq!(receipt["dispatch_guard_intact"], true);
        assert!(receipt_path.is_file());
        let modes = receipt["modes"].as_array().expect("modes array");
        assert_eq!(modes.len(), 4);
        assert_eq!(modes[0]["mode"], "pixels_only");
        assert_eq!(modes[0]["resolved_frames"], 0);
        assert_eq!(modes[2]["mode"], "telemetry_only");
        assert_eq!(modes[2]["resolved_frames"], 1);
        assert_eq!(modes[3]["mode"], "fused_all");
        assert_eq!(modes[3]["resolved_frames"], 1);

        // Negative: tamper asset on disk -> fails closed.
        std::fs::write(dir.join("tel0.json"), b"corrupted").expect("corrupt");
        let bad = run_replay_recording_harness(
            &manifest_path,
            &dir,
            &dir.join("host-data-bad"),
            "fused_all",
            false,
            None,
            None,
        )
        .expect("bad harness");
        assert_eq!(bad["ok"], false, "{bad}");

        // Negative: a rooted asset path is refused before the host opens.
        let mut rooted: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).expect("manifest"))
                .expect("manifest json");
        rooted["assets"][0]["relative_path"] = serde_json::json!("/tel0.json");
        let rooted_path = dir.join("rooted.json");
        std::fs::write(&rooted_path, rooted.to_string()).expect("write rooted");
        let escaped = run_replay_recording_harness(
            &rooted_path,
            &dir,
            &dir.join("host-data-rooted"),
            "fused_all",
            false,
            None,
            None,
        )
        .expect("rooted harness");
        assert_eq!(escaped["ok"], false, "{escaped}");
        assert!(escaped["error"]
            .as_str()
            .is_some_and(|e| e.contains("unsafe asset relative_path")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_diff_command_generates_report_and_hypothesis_ledger() {
        let dir = std::env::temp_dir().join(format!(
            "maelstrom_runner_build_diff_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let old_c = dir.join("old.c");
        let new_c = dir.join("new.c");
        let ledger_path = dir.join("ledger.json");
        let report_path = dir.join("report.json");
        std::fs::write(
            &old_c,
            "// --- Duel::Tick @ 140010000\r\nint x = *(int*)(a + 0x48);\r\n// --- Combat::Cast @ 140020000\r\nreturn 1;\r\n",
        )
        .expect("old");
        std::fs::write(
            &new_c,
            "// --- Duel::Tick @ 140090000\r\nint x = *(int*)(a + 0x50);\r\n// --- Combat::Cast @ 140095000\r\nreturn 1;\r\n",
        )
        .expect("new");

        let receipt = run_build_diff_command(
            &old_c,
            &new_c,
            "newbuild1234",
            "oldbuild5678",
            Some(&ledger_path),
            Some(&report_path),
        )
        .expect("build diff command");
        assert_eq!(receipt["ok"], true, "{receipt}");
        assert_eq!(receipt["ledger_entries"], 1);
        assert_eq!(receipt["ledger_promotion_blockers"], 1);
        assert!(ledger_path.is_file());
        assert!(report_path.is_file());

        // Neither output may replace a decompile being compared, or the other output.
        let before = std::fs::read(&old_c).expect("old");
        for (ledger, out) in [
            (None, Some(old_c.as_path())),
            (Some(new_c.as_path()), None),
            (Some(report_path.as_path()), Some(report_path.as_path())),
        ] {
            let why =
                run_build_diff_command(&old_c, &new_c, "newbuild1234", "old5678", ledger, out)
                    .expect_err("colliding output");
            assert!(why.contains("never overwrite"), "{why}");
            assert_eq!(std::fs::read(&old_c).expect("kept"), before);
        }

        // Fail-closed on empty decompile files.
        let empty_c = dir.join("empty.c");
        std::fs::write(&empty_c, "").expect("empty");
        let empty_receipt = run_build_diff_command(
            &empty_c,
            &empty_c,
            "newbuild1234",
            "oldbuild5678",
            None,
            None,
        )
        .expect("empty diff");
        assert_eq!(empty_receipt["ok"], false, "{empty_receipt}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn test_layout_candidate_command_consumes_recheck_verdict_and_gates_apply() {
        use maelstrom_core::virtual_patch::{ReviewDecision, ReviewDisposition, ReviewSelection};
        use maelstrom_w101::layout_candidate::{
            render_canonical_layout_json, ReviewedFieldOffset, ReviewedLayoutDocument,
        };
        use std::collections::BTreeMap;

        let dir = std::env::temp_dir().join(format!(
            "maelstrom_runner_layout_cand_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");

        let mut fields = BTreeMap::new();
        fields.insert(
            "Duel::round_number".to_string(),
            ReviewedFieldOffset {
                offset: 0x48,
                size: Some(4),
                type_name: Some("int".to_string()),
            },
        );
        let reviewed_doc = ReviewedLayoutDocument {
            build_hash: "12fe6958".to_string(),
            fields,
        };
        let layout_path = dir.join("reviewed_layout.json");
        std::fs::write(&layout_path, render_canonical_layout_json(&reviewed_doc))
            .expect("write layout");

        let dump_path = dir.join("wiztype_dump.json");
        std::fs::write(
            &dump_path,
            r#"{"classes":{"Duel":{"properties":{"round_number":{"offset":80,"type":"int"}}}}}"#,
        )
        .expect("write dump");

        // 1. Without selection: emits DowngradeToNeedsRecheck and non-zero exit code 2.
        let (receipt, code) =
            run_layout_candidate_command(&layout_path, &dump_path, "aabbccdd", None, None, None)
                .expect("proposal");
        assert_eq!(code, 2);
        assert_eq!(
            receipt["card_trust_action"],
            "downgrade_cards_to_needs_recheck"
        );
        assert_eq!(receipt["requires_card_recheck"], true);
        assert_eq!(receipt["applied"], false);

        // 2. With full approval selection (both field hunk and build_hash hunk): applies to separate output.
        let patch_set_val = &receipt["proposal"]["patch_set"];
        let hunks = patch_set_val["hunks"].as_array().expect("hunks");
        assert_eq!(hunks.len(), 2);
        let mut selection = ReviewSelection::new();
        for (idx, h) in hunks.iter().enumerate() {
            selection.record(ReviewDecision {
                patch_index: idx,
                expected_hunk_digest: h["hunk_digest"].as_str().expect("digest").to_string(),
                disposition: ReviewDisposition::Approved,
                reviewer_note: Some("offline test approval".to_string()),
            });
        }
        let sel_path = dir.join("selection.json");
        std::fs::write(
            &sel_path,
            serde_json::to_string_pretty(&selection).expect("sel json"),
        )
        .expect("write selection");

        // Refuses in-place overwrite of reviewed layout.
        assert!(run_layout_candidate_command(
            &layout_path,
            &dump_path,
            "aabbccdd",
            Some(&sel_path),
            Some(&layout_path),
            None,
        )
        .is_err());

        // Another spelling of the input, or the proposal output, may not overwrite it either.
        let reviewed_before = std::fs::read(&layout_path).expect("reviewed");
        let name = layout_path.file_name().expect("name");
        let respelled = dir.join("sub").join("..").join(name);
        std::fs::create_dir_all(dir.join("sub")).expect("sub");
        let shared = dir.join("shared.json");
        for (out, proposal) in [
            (respelled.as_path(), None),
            (shared.as_path(), Some(layout_path.as_path())),
            (shared.as_path(), Some(sel_path.as_path())),
            (shared.as_path(), Some(shared.as_path())),
        ] {
            let why = run_layout_candidate_command(
                &layout_path,
                &dump_path,
                "aabbccdd",
                Some(&sel_path),
                Some(out),
                proposal,
            )
            .expect_err("colliding output");
            assert!(why.contains("never overwrite"), "{why}");
            assert_eq!(std::fs::read(&layout_path).expect("kept"), reviewed_before);
            assert!(!shared.exists());
        }

        // Succeeds writing to a distinct output file.
        let out_layout = dir.join("candidate_layout.json");
        let (applied_receipt, applied_code) = run_layout_candidate_command(
            &layout_path,
            &dump_path,
            "aabbccdd",
            Some(&sel_path),
            Some(&out_layout),
            None,
        )
        .expect("applied");
        assert_eq!(applied_code, 0);
        assert_eq!(applied_receipt["applied"], true);
        let updated_raw = std::fs::read_to_string(&out_layout).expect("read updated");
        let parsed_updated =
            maelstrom_w101::layout_candidate::parse_reviewed_layout_json(&updated_raw)
                .expect("parse updated layout");
        assert_eq!(parsed_updated.build_hash, "aabbccdd");
        assert_eq!(parsed_updated.fields["Duel::round_number"].offset, 80);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_refuses_to_stage_without_game_manifests() {
        let root = std::env::temp_dir().join(format!("maelstrom-games-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(super::game_manifest_sources(&root).is_err(), "missing dir");
        std::fs::create_dir_all(root.join("empty")).expect("dirs");
        assert!(super::game_manifest_sources(&root).is_err(), "no manifests");
        std::fs::write(root.join("empty").join("manifest.json"), "{}").expect("write");
        let found = super::game_manifest_sources(&root).expect("one manifest");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, "games/empty/manifest.json");

        std::fs::create_dir_all(root.join("empty").join("sidecars")).expect("sidecars");
        std::fs::write(root.join("empty").join("hud-calib.json"), "{}").expect("hud");
        std::fs::write(
            root.join("empty").join("sidecars").join("test.wat"),
            "(module)",
        )
        .expect("wat");
        let full = super::game_manifest_sources(&root).expect("full pack assets");
        let rels: Vec<&str> = full.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(
            rels,
            vec![
                "games/empty/hud-calib.json",
                "games/empty/manifest.json",
                "games/empty/sidecars/test.wat",
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(all(windows, feature = "w101-builtin"))]
    #[test]
    fn live_runner_refuses_without_the_input_lease() {
        // A title no window has, so a regression here could not drive a real client.
        let title = vec![
            "--title".to_string(),
            "maelstrom-test-no-such-window".to_string(),
        ];
        let err = super::run_legacy_w101_cli(title.clone()).expect_err("no lease directory");
        assert!(err.to_string().contains("--data-dir"), "{err}");

        let dir =
            std::env::temp_dir().join(format!("maelstrom-runner-lease-{}", std::process::id()));
        let held = maelstrom_platform::input_lease::OsGameInputLease::acquire("other-owner", &dir)
            .expect("first owner");
        let mut args = title;
        args.extend(["--data-dir".to_string(), dir.display().to_string()]);
        let err = super::run_legacy_w101_cli(args).expect_err("lease already held");
        assert!(!err.to_string().contains("Unknown option"), "{err}");
        held.release().expect("release");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn test_run_runner_session_does_not_hardcode_verified_and_halts_on_capture_watchdog() {
        use maelstrom_core::dispatch_supervisor::OperatingMode;
        use maelstrom_core::normalized_interaction::{
            InteractionViewport, NormalizedInteractionScaler,
        };
        use maelstrom_platform::focus_supervisor::{
            FocusState, FocusSupervisor, FocusSupervisorConfig, InvertedSafetyPolicy,
        };
        use maelstrom_platform::platform_runner::{
            MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig, PlatformRuntimeRunner,
        };
        use maelstrom_platform::safe_input_actuator::{
            FailSafeInputActuator, MockRawBackend, SafeActuatorConfig,
        };
        use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
        use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};
        use std::sync::Arc;

        let tracker = Arc::new(MockWindowTracker::new());
        tracker.register_window("WizardGraphicalClient", 0x9200, (0, 0, 1280, 720));
        tracker.set_foreground(Some(0x9200));

        let capturer = Arc::new(MockScreenCapturer::new());
        capturer.set_fail_capture(true);

        let actuator = Arc::new(FailSafeInputActuator::new_with_backend(
            Arc::new(MockRawBackend::new()),
            SafeActuatorConfig::default(),
        ));
        let focus_sup = FocusSupervisor::new(
            0x9200,
            FocusSupervisorConfig {
                focus_lock_enabled: true,
                snap_grace_ms: 500.0,
                user_takeover_threshold_ms: 2_000.0,
                inverted_safety: InvertedSafetyPolicy::ImmediateSafeStop,
                session_budget_ms: None,
                runaway_cycle_threshold: 3,
            },
            0.0,
        );
        let mut runner = PlatformRuntimeRunner::new(
            PlatformRunnerConfig::default(),
            tracker.clone(),
            capturer,
            actuator,
            AutonomousEngineConfig::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
            OperatingMode::Normal,
            42,
        )
        .with_focus_supervisor(focus_sup, tracker);

        // Unattached runner fails closed on caller-side verification helper.
        assert!(!super::derive_runner_tick_verified(&runner));
        runner.attach().expect("attach");
        assert!(super::derive_runner_tick_verified(&runner));

        runner.start(0.0);
        super::run_runner_session(&mut runner, false, false, 10, 10, true, None).expect("session");
        assert_eq!(
            runner.focus_supervisor().expect("focus sup").state(),
            FocusState::SafeHalt
        );
        assert_eq!(runner.cycle_count(), 3);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn test_pre_start_countdown_completes_and_aborts_on_hard_stop_or_takeover() {
        use maelstrom_platform::ll_input_hooks::{LlHookSharedState, VK_ESCAPE};

        // 1. Uninterrupted 3s countdown completes cleanly (self-exempt events do not cancel).
        let exempt_ll = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        exempt_ll.record_keyboard(VK_ESCAPE, super::RUNNER_LL_EXEMPT_TAG);
        exempt_ll.record_mouse(super::RUNNER_LL_EXEMPT_TAG);
        let mut sleeps = 0u64;
        let outcome = super::run_pre_start_countdown(
            super::LIVE_PRE_START_COUNTDOWN_MS,
            super::LIVE_COUNTDOWN_POLL_MS,
            Some(&exempt_ll),
            || (false, false),
            |_| sleeps += 1,
        );
        assert_eq!(outcome, super::PreStartCountdownOutcome::Completed);
        assert_eq!(sleeps, 30);

        // 2. Physical Escape mid-countdown aborts immediately before completion.
        let esc_ll = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        let mut esc_sleeps = 0u64;
        let esc_out = super::run_pre_start_countdown(
            super::LIVE_PRE_START_COUNTDOWN_MS,
            super::LIVE_COUNTDOWN_POLL_MS,
            Some(&esc_ll),
            || (false, false),
            |_| {
                esc_sleeps += 1;
                if esc_sleeps == 2 {
                    esc_ll.record_keyboard(VK_ESCAPE, 0);
                }
            },
        );
        assert_eq!(esc_out, super::PreStartCountdownOutcome::AbortedHardStop);
        assert_eq!(esc_sleeps, 2);

        // 3. Human mouse takeover mid-countdown aborts immediately before completion.
        let mouse_ll = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        let mut mouse_sleeps = 0u64;
        let mouse_out = super::run_pre_start_countdown(
            super::LIVE_PRE_START_COUNTDOWN_MS,
            super::LIVE_COUNTDOWN_POLL_MS,
            Some(&mouse_ll),
            || (false, false),
            |_| {
                mouse_sleeps += 1;
                if mouse_sleeps == 3 {
                    mouse_ll.record_mouse(0);
                }
            },
        );
        assert_eq!(
            mouse_out,
            super::PreStartCountdownOutcome::AbortedUserTakeover
        );
        assert_eq!(mouse_sleeps, 3);
    }

    #[cfg(feature = "w101-builtin")]
    #[test]
    fn test_run_runner_session_honors_ll_hook_hard_stop_and_takeover_latches() {
        use maelstrom_core::dispatch_supervisor::{DispatchState, OperatingMode};
        use maelstrom_core::normalized_interaction::{
            InteractionViewport, NormalizedInteractionScaler,
        };
        use maelstrom_platform::ll_input_hooks::{LlHookSharedState, VK_ESCAPE};
        use maelstrom_platform::platform_runner::{
            MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig, PlatformRuntimeRunner,
        };
        use maelstrom_platform::safe_input_actuator::{
            FailSafeInputActuator, MockRawBackend, SafeActuatorConfig,
        };
        use maelstrom_w101::autonomous_game_engine::AutonomousEngineConfig;
        use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};
        use std::sync::Arc;

        let build_runner = |mode: OperatingMode| {
            let tracker = Arc::new(MockWindowTracker::new());
            tracker.register_window("WizardGraphicalClient", 0x9300, (0, 0, 1280, 720));
            tracker.set_foreground(Some(0x9300));
            let capturer = Arc::new(MockScreenCapturer::new());
            capturer.set_scene_frame(1280, 720, false, false, 1.0, 1.0);
            let actuator = Arc::new(FailSafeInputActuator::new_with_backend(
                Arc::new(MockRawBackend::new()),
                SafeActuatorConfig::default(),
            ));
            let mut runner = PlatformRuntimeRunner::new(
                PlatformRunnerConfig::default(),
                tracker,
                capturer,
                actuator,
                AutonomousEngineConfig::default(),
                CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
                NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
                mode,
                42,
            );
            runner.attach().expect("attach");
            runner.start(0.0);
            runner
        };

        // 1. LL Escape hard-stop stops before tick 1 and latches Stopped.
        let mut r_stop = build_runner(OperatingMode::Normal);
        let ll_stop = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_stop.record_keyboard(VK_ESCAPE, 0);
        super::run_runner_session(&mut r_stop, false, false, 5, 10, true, Some(&ll_stop))
            .expect("hard stop session");
        assert_eq!(r_stop.cycle_count(), 0);
        assert_eq!(r_stop.engine().supervisor().state(), DispatchState::Stopped);
        assert!(r_stop.actuator().is_clean());

        // The same check guards the REPL, where typing sets only the takeover latch.
        let mut r_repl = build_runner(OperatingMode::Normal);
        let ll_repl = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_repl.record_keyboard(0x41, 0);
        assert!(!super::stop_on_hard_stop(&mut r_repl, Some(&ll_repl), 1.0));
        ll_repl.record_keyboard(VK_ESCAPE, 0);
        assert!(super::stop_on_hard_stop(&mut r_repl, Some(&ll_repl), 2.0));
        assert_eq!(r_repl.engine().supervisor().state(), DispatchState::Stopped);

        // 2. SAFE mode: LL mouse movement pauses before tick 1 and latches ExplicitlyPaused.
        let mut r_safe = build_runner(OperatingMode::Safe);
        let ll_safe = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_safe.record_mouse(0);
        super::run_runner_session(&mut r_safe, false, false, 5, 10, true, Some(&ll_safe))
            .expect("safe mode takeover session");
        assert_eq!(r_safe.cycle_count(), 0);
        assert_eq!(
            r_safe.engine().supervisor().state(),
            DispatchState::ExplicitlyPaused
        );
        assert!(r_safe.actuator().is_clean());

        // 3. NORMAL mode: explicit keyboard/click takeover pauses before tick 1 (never auto-resumes).
        let mut r_key = build_runner(OperatingMode::Normal);
        let ll_key = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_key.record_keyboard(0x57, 0);
        super::run_runner_session(&mut r_key, false, false, 5, 10, true, Some(&ll_key))
            .expect("normal keyboard takeover session");
        assert_eq!(r_key.cycle_count(), 0);
        assert_eq!(
            r_key.engine().supervisor().state(),
            DispatchState::ExplicitlyPaused
        );
        assert!(r_key.actuator().is_clean());

        // 4. NORMAL mode: LL mouse motion pauses dispatch (ImplicitlyPaused) and auto-resumes
        // after >= 3s sustained quiet + >= 3s countdown (AGENTS.md).
        let mut r_norm_pause = build_runner(OperatingMode::Normal);
        let ll_norm_pause = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_norm_pause.record_mouse(0);
        // 1 tick at 100ms: consumes mouse_activity and enters ImplicitlyPaused.
        super::run_runner_session(
            &mut r_norm_pause,
            false,
            false,
            1,
            100,
            true,
            Some(&ll_norm_pause),
        )
        .expect("normal mouse pause tick");
        assert_eq!(r_norm_pause.cycle_count(), 1);
        assert_eq!(
            r_norm_pause.engine().supervisor().state(),
            DispatchState::ImplicitlyPaused
        );
        assert!(!ll_norm_pause
            .mouse_activity
            .load(std::sync::atomic::Ordering::Acquire));
        assert!(r_norm_pause.actuator().is_clean());

        // Run a fresh NORMAL session spanning 7.0s (7 ticks x 1000ms) with mouse motion before tick 1:
        // tick 1 (1000ms) pauses, ticks 2..4 satisfy >=3s quiet, ticks 5..7 finish >=3s countdown -> Running.
        let mut r_norm_resume = build_runner(OperatingMode::Normal);
        let ll_norm_resume = LlHookSharedState::new(super::RUNNER_LL_EXEMPT_TAG);
        ll_norm_resume.record_mouse(0);
        super::run_runner_session(
            &mut r_norm_resume,
            false,
            false,
            8,
            1_000,
            true,
            Some(&ll_norm_resume),
        )
        .expect("normal mouse resume session");
        assert_eq!(r_norm_resume.cycle_count(), 8);
        assert_eq!(
            r_norm_resume.engine().supervisor().state(),
            DispatchState::Running
        );
        assert!(r_norm_resume.actuator().is_clean());
    }

    #[test]
    fn parse_optional_broadcast_port_defaults_disabled_and_fails_closed() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_optional_broadcast_port(&s(&["--serve-pipe", "root"])).unwrap(),
            None
        );
        assert_eq!(
            parse_optional_broadcast_port(&s(&["--serve-pipe", "root", "--broadcast-port", "0"]))
                .unwrap(),
            Some(0)
        );
        assert_eq!(
            parse_optional_broadcast_port(&s(&["--run-host", "root", "--broadcast-port", "49152"]))
                .unwrap(),
            Some(49152)
        );
        assert!(parse_optional_broadcast_port(&s(&["--broadcast-port"])).is_err());
        assert!(parse_optional_broadcast_port(&s(&["--broadcast-port", "abc"])).is_err());
        assert!(parse_optional_broadcast_port(&s(&["--broadcast-port", "70000"])).is_err());
        assert!(parse_optional_broadcast_port(&s(&[
            "--broadcast-port",
            "0",
            "--broadcast-port",
            "1"
        ]))
        .is_err());
    }
}
