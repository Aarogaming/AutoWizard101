//! `ipc_bus`: Zero-polling local socket/pipe IPC backed by `interprocess`
//! for streaming `DataBorrow` snapshots between `maelstrom-runner` and subscribers.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.transport.local-lines",
        inputs: &["text-line"],
        outputs: &["text-line"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use interprocess::local_socket::{
    prelude::*, GenericNamespaced, ListenerOptions, Stream, ToNsName,
};
use std::io::{BufRead, BufReader, Write};

pub fn bind_local_bus(name: &str) -> Result<interprocess::local_socket::Listener, String> {
    let ns_name = name
        .to_ns_name::<GenericNamespaced>()
        .map_err(|e| format!("invalid ipc name: {e}"))?;
    ListenerOptions::new()
        .name(ns_name)
        .create_sync()
        .map_err(|e| format!("ipc bind failed: {e}"))
}

pub fn connect_local_bus(name: &str) -> Result<Stream, String> {
    let ns_name = name
        .to_ns_name::<GenericNamespaced>()
        .map_err(|e| format!("invalid ipc name: {e}"))?;
    Stream::connect(ns_name).map_err(|e| format!("ipc connect failed: {e}"))
}

pub fn send_line(stream: &mut Stream, json_line: &str) -> Result<(), String> {
    stream
        .write_all(json_line.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("ipc write failed: {e}"))
}

pub fn recv_line(stream: &mut Stream) -> Result<String, String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("ipc read failed: {e}"))?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interprocess_local_bus_streams_json_lines() {
        let pipe_name = format!("maelstrom-ipc-test-{}.sock", std::process::id());
        let listener = bind_local_bus(&pipe_name).unwrap();

        let name_clone = pipe_name.clone();
        let client = std::thread::spawn(move || {
            let mut s = connect_local_bus(&name_clone).unwrap();
            send_line(&mut s, r#"{"sequence":1,"epoch":2,"grounded":true}"#).unwrap();
        });

        let mut conn = listener.incoming().next().unwrap().unwrap();
        let line = recv_line(&mut conn).unwrap();
        assert_eq!(line, r#"{"sequence":1,"epoch":2,"grounded":true}"#);
        client.join().unwrap();
    }
}
