//! Read-only parity checks for self-test-only core seams against the shared C# contracts fixture.
//! Nothing here wires a production owner or touches a game client.

use interprocess::local_socket::prelude::*;
use maelstrom_core::{data_hub::DataBorrow, ipc_bus, pack_store::PackStore};
use serde_json::Value;
use std::{path::Path, thread, time::SystemTime};

fn fixture() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/core_seam_parity_v1.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("core parity fixture"))
        .expect("fixture json")
}

fn unique_name(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}-{}-{nanos}", std::process::id())
}

#[test]
fn data_borrow_contract_matches_shared_fixture() {
    let expected = &fixture()["dataBorrow"];
    let borrow = DataBorrow {
        sequence: expected["sequence"].as_u64().unwrap(),
        transition_epoch: expected["transitionEpoch"].as_u64().unwrap(),
        observed_ms: expected["observedMs"].as_f64().unwrap(),
        max_staleness_ms: expected["maxStalenessMs"].as_f64().unwrap(),
        loading: expected["loading"].as_bool().unwrap(),
        grounded: expected["grounded"].as_bool().unwrap(),
        location: Some(expected["location"].as_str().unwrap().to_string()),
        energy_percent: expected["energyPercent"].as_f64(),
        energy_regen_monitor_active: expected["energyRegenMonitorActive"].as_bool().unwrap(),
    };
    let now = expected["nowMs"].as_f64().unwrap();
    let epoch = borrow.transition_epoch;
    let stale_epoch = expected["staleEpoch"].as_u64().unwrap();
    let stale_now = now + borrow.max_staleness_ms + 1.0;

    assert_eq!(
        borrow.can_act(now, epoch),
        expected["canActFresh"].as_bool().unwrap()
    );
    assert_eq!(
        borrow.can_act(now, stale_epoch),
        expected["canActStaleEpoch"].as_bool().unwrap()
    );
    assert_eq!(
        borrow.can_act(stale_now, epoch),
        expected["canActStaleTime"].as_bool().unwrap()
    );
    let loading = DataBorrow {
        loading: true,
        ..borrow.clone()
    };
    assert_eq!(
        loading.can_act(now, epoch),
        expected["canActLoading"].as_bool().unwrap()
    );
}

#[test]
fn ipc_bus_streams_the_shared_json_line_unchanged() {
    let line = fixture()["ipcLine"].to_string();
    let name = unique_name("maelstrom-core-parity");
    let listener = ipc_bus::bind_local_bus(&name).expect("bind parity bus");

    let client_name = name.clone();
    let client_line = line.clone();
    let client = thread::spawn(move || {
        let mut stream = ipc_bus::connect_local_bus(&client_name).expect("connect parity bus");
        ipc_bus::send_line(&mut stream, &client_line).expect("send parity line");
    });

    let mut connection = listener
        .incoming()
        .next()
        .expect("client connection")
        .expect("stream");
    assert_eq!(
        line,
        ipc_bus::recv_line(&mut connection).expect("recv parity line")
    );
    client.join().expect("client thread");
}

#[test]
fn pack_store_roundtrips_the_shared_manifest_shape() {
    let manifest = fixture()["packManifest"].clone();
    let dir = std::env::temp_dir().join(unique_name("maelstrom-redb-parity"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("packs.redb");
    {
        let store = PackStore::open(&path).expect("open pack store");
        store
            .put_json("generic-rpg", &manifest.to_string())
            .expect("put manifest");
        let stored = store
            .get_json("generic-rpg")
            .expect("get manifest")
            .expect("manifest exists");
        assert_eq!(
            manifest,
            serde_json::from_str::<Value>(&stored).expect("stored json")
        );
    };
    let _ = std::fs::remove_dir_all(&dir);
}
