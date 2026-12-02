// Phase 3 platform tests

use maelstrom_core::InputEvent;
use maelstrom_platform::{spawn_suspended, ClientOperationGuard, JobObjectGuard, PlatformError};

#[test]
fn test_client_operation_guard_enforces_policy() {
    let guard = ClientOperationGuard::new(true);
    match guard.check_network_allowed() {
        Err(PlatformError::NetworkManipulationBlocked) => {}
        _ => panic!("Network check did not block as expected"),
    }
    match guard.check_disk_write_allowed() {
        Err(PlatformError::DiskModificationBlocked) => {}
        _ => panic!("Disk write check did not block as expected"),
    }
}

#[cfg(windows)]
#[test]
fn test_job_object_guard_cleanup() {
    let _guard = JobObjectGuard::new().expect("Failed to create JobObjectGuard");
    // No further action needed; test ensures construction works.
}

#[cfg(windows)]
#[test]
fn test_job_object_guard_assign_and_cleanup() {
    use std::os::windows::io::AsRawHandle;
    let guard = JobObjectGuard::new().expect("Failed to create JobObjectGuard");
    assert!(spawn_suspended("cmd", &["/C", "exit"]).is_err());
    let mut child = std::process::Command::new("cmd")
        .args(["/C", "exit", "0"])
        .spawn()
        .expect("Failed to spawn real cmd child");
    guard
        .assign(windows::Win32::Foundation::HANDLE(child.as_raw_handle()))
        .expect("Failed to assign real process to job");
    let _ = child.wait();
}

#[test]
fn test_input_actuator_placeholder() {
    let _event = InputEvent::MouseClick {
        x: 100,
        y: 200,
        button: 1,
    };
    #[cfg(not(windows))]
    {
        use maelstrom_platform::INPUT_ACTUATOR;
        match INPUT_ACTUATOR.dispatch_event(0, &event) {
            Err(PlatformError::ActuationFailed(_)) => {}
            _ => panic!("Expected ActuationFailed on non-windows"),
        }
    }
}

#[test]
#[cfg(feature = "w101-builtin")]
fn test_runner_cli_dry_run_execution() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--dry-run")
        .arg("--ticks")
        .arg("5")
        .output()
        .expect("Failed to execute maelstrom-runner binary");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Starting platform runner"));
    assert!(stdout.contains("Cycle 001"));
    assert!(stdout.contains("overlay_dock=true"));
    assert!(stdout.contains("Dry-run complete"));
}

#[test]
#[cfg(feature = "w101-builtin")]
fn test_runner_cli_overlay_flag() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--dry-run")
        .arg("--ticks")
        .arg("3")
        .arg("--overlay")
        .arg("false")
        .output()
        .expect("Failed to execute maelstrom-runner binary");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("overlay_dock=false"));
}

#[test]
#[cfg(feature = "w101-builtin")]
fn test_runner_cli_status() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_maelstrom-runner"))
        .arg("--status")
        .output()
        .expect("Failed to execute maelstrom-runner binary");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("W101 Client-Side Exception"));
    assert!(stdout.contains("FailSafeInputActuator"));
    assert!(stdout.contains("Secondary Deckbook Overlay: ENABLED"));
}

#[test]
fn test_deckbook_overlay_lifecycle_and_hit_testing() {
    use maelstrom_platform::{
        calculate_book_bounds, calculate_dock_bounds, win32_overlay_flags,
        DeckbookOverlayCoordinator, DeckbookOverlayEvent, PhysicalRect,
    };
    use maelstrom_core::folio::{CardFace, CardSchool, SpellbookCard, SpellbookFolio};

    // Verify extended style flags match WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST
    let ex_style = win32_overlay_flags::standard_overlay_ex_style();
    assert_ne!(ex_style & win32_overlay_flags::WS_EX_NOACTIVATE, 0);
    assert_ne!(ex_style & win32_overlay_flags::WS_EX_LAYERED, 0);
    assert_ne!(ex_style & win32_overlay_flags::WS_EX_TOPMOST, 0);

    // Setup custom folio with ladder logic cards
    let card = SpellbookCard::new("supervisory_card", "Shield Ward", 0, 100, CardSchool::Ice);
    assert_eq!(card.face, CardFace::Front);
    let folio = SpellbookFolio::new(vec![card]);

    let mut coord = DeckbookOverlayCoordinator::new(0x4200, folio);
    let client = PhysicalRect::new(50, 50, 1920, 1080);

    // 1. Tick when target is background (should not show)
    let visible_bg = coord.tick(true, false, 0x9999, client, 96);
    assert!(!visible_bg);
    assert!(!coord.is_dock_visible);
    assert!(!coord.is_book_expanded);

    // 2. Tick when target gains foreground focus
    let visible_fg = coord.tick(true, false, 0x4200, client, 96);
    assert!(visible_fg);
    assert!(coord.is_dock_visible);
    assert!(!coord.is_book_expanded);

    // 3. Verify dock bounds calculation
    let dock = coord.dock_bounds();
    assert_eq!(dock, calculate_dock_bounds(client, 96));
    assert!(dock.contains(dock.x + 10, dock.y + 10));

    // 4. Click dock to expand book
    let ev1 = coord.handle_click(dock.x + 10, dock.y + 10);
    assert_eq!(
        ev1,
        DeckbookOverlayEvent::ToggleBookRequested { expanded: true }
    );
    assert!(coord.is_book_expanded);

    // 5. Verify book bounds calculation
    let book = coord.book_bounds();
    assert_eq!(book, calculate_book_bounds(client, 96));
    assert_eq!(book.width, 940);
    assert_eq!(book.height, 600);

    // 6. Click close button inside book
    let close_norm = coord.folio.layout.close_button_bounds();
    let (cx, cy) = maelstrom_platform::normalized_to_screen(
        maelstrom_core::viewport_grid::NormalizedPoint::new_clamped(
            (close_norm.u_min + close_norm.u_max) * 0.5,
            (close_norm.v_min + close_norm.v_max) * 0.5,
        ),
        book,
    );
    let ev2 = coord.handle_click(cx, cy);
    assert_eq!(ev2, DeckbookOverlayEvent::CloseRequested);
    assert!(!coord.is_book_expanded);
}
