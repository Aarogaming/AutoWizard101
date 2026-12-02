//! `wasm_adapter`: Sandboxed `.wasm` adapter runtime (`PROP-PLUGIN-WASM-01`)
//! using `wasmtime` with fuel metering and zero Win32/FS/network host imports.

use maelstrom_core::virtual_patch::sha256_hex;
use wasmtime::{Config, Engine, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Default per-instance linear memory ceiling (`16 MiB`) enforced by `StoreLimitsBuilder`.
pub const DEFAULT_MAX_WASM_MEMORY_BYTES: usize = 16 * 1024 * 1024;

pub struct WasmAdapterHost {
    engine: Engine,
    fuel_budget: u64,
    max_memory_bytes: usize,
}

impl WasmAdapterHost {
    pub fn new(fuel_budget: u64) -> Result<Self, String> {
        Self::with_limits(fuel_budget, DEFAULT_MAX_WASM_MEMORY_BYTES)
    }

    /// Creates a sandboxed WASM host with explicit fuel and linear-memory byte ceilings.
    pub fn with_limits(fuel_budget: u64, max_memory_bytes: usize) -> Result<Self, String> {
        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg).map_err(|e| format!("wasmtime engine: {e}"))?;
        Ok(Self {
            engine,
            fuel_budget,
            max_memory_bytes: max_memory_bytes.max(64 * 1024),
        })
    }

    /// Loads and executes a sandboxed WASM/WAT adapter module's `evaluate_tick(i32) -> i32`
    /// under strict fuel and linear-memory limits. Traps cleanly on infinite loops or OOM.
    pub fn run_evaluate_tick(&self, wasm_or_wat: &[u8], arg: i32) -> Result<i32, String> {
        let module = Module::new(&self.engine, wasm_or_wat)
            .map_err(|e| format!("wasmtime module: {e}"))?;
        self.run_loaded_module(&module, arg)
    }

    fn run_loaded_module(&self, module: &Module, arg: i32) -> Result<i32, String> {
        let limits: StoreLimits = StoreLimitsBuilder::new()
            .memory_size(self.max_memory_bytes)
            .instances(1)
            .tables(2)
            .memories(1)
            .build();
        let mut store = Store::new(&self.engine, limits);
        store.limiter(|state| state);
        store
            .set_fuel(self.fuel_budget)
            .map_err(|e| format!("wasmtime fuel: {e}"))?;
        let instance = wasmtime::Instance::new(&mut store, module, &[])
            .map_err(|e| format!("wasmtime instantiate: {e}"))?;
        let func = instance
            .get_typed_func::<i32, i32>(&mut store, "evaluate_tick")
            .map_err(|e| format!("wasmtime export evaluate_tick: {e}"))?;
        func.call(&mut store, arg)
            .map_err(|e| format!("wasmtime trap: {e}"))
    }
}

/// Digest-checked hot-reload slot for sandboxed `.wasm`/`.wat` adapter modules (`PROP-PLUGIN-WASM-01`).
///
/// Fails closed on SHA-256 mismatch or compile error without disturbing the previously active module.
pub struct HotReloadWasmSlot {
    host: WasmAdapterHost,
    current_sha256: Option<String>,
    current_module: Option<Module>,
    reload_count: u64,
}

impl HotReloadWasmSlot {
    pub fn new(fuel_budget: u64) -> Result<Self, String> {
        Ok(Self {
            host: WasmAdapterHost::new(fuel_budget)?,
            current_sha256: None,
            current_module: None,
            reload_count: 0,
        })
    }

    pub fn current_sha256(&self) -> Option<&str> {
        self.current_sha256.as_deref()
    }

    pub fn reload_count(&self) -> u64 {
        self.reload_count
    }

    /// Compiles and atomically swaps in `wasm_or_wat` if its SHA-256 differs from the active module.
    /// When `expected_sha256` is `Some`, fails closed on digest mismatch before touching active state.
    /// Returns `Ok(true)` if swapped, `Ok(false)` if unchanged.
    pub fn reload_if_changed(
        &mut self,
        wasm_or_wat: &[u8],
        expected_sha256: Option<&str>,
    ) -> Result<bool, String> {
        let digest = sha256_hex(wasm_or_wat);
        if let Some(expected) = expected_sha256 {
            if !expected.eq_ignore_ascii_case(&digest) {
                return Err(format!(
                    "wasm hot-reload sha256 mismatch: expected {expected}, got {digest}"
                ));
            }
        }
        if self.current_sha256.as_deref() == Some(digest.as_str()) {
            return Ok(false);
        }
        let compiled = Module::new(&self.host.engine, wasm_or_wat)
            .map_err(|e| format!("wasmtime hot-reload compile: {e}"))?;
        self.current_module = Some(compiled);
        self.current_sha256 = Some(digest);
        self.reload_count += 1;
        Ok(true)
    }

    /// Executes `evaluate_tick(arg)` against the currently loaded module under the fuel budget.
    pub fn evaluate_tick(&self, arg: i32) -> Result<i32, String> {
        let module = self
            .current_module
            .as_ref()
            .ok_or_else(|| "no wasm adapter module loaded".to_string())?;
        self.host.run_loaded_module(module, arg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasmtime_sandbox_executes_adapter_and_traps_infinite_loops_via_fuel() {
        let host = WasmAdapterHost::new(10_000).expect("engine");

        let valid_wat = br#"(module
            (func (export "evaluate_tick") (param i32) (result i32)
                local.get 0
                i32.const 7
                i32.add)
        )"#;
        assert_eq!(host.run_evaluate_tick(valid_wat, 35).unwrap(), 42);

        let infinite_loop_wat = br#"(module
            (func (export "evaluate_tick") (param i32) (result i32)
                (loop $l
                    br $l)
                i32.const 0)
        )"#;
        let err = host.run_evaluate_tick(infinite_loop_wat, 1).unwrap_err();
        assert!(err.contains("trap"), "expected fuel trap, got: {err}");
    }

    #[test]
    fn hot_reload_slot_swaps_on_digest_change_and_fails_closed_on_mismatch() {
        let mut slot = HotReloadWasmSlot::new(10_000).expect("slot");
        let wat_v1 = br#"(module
            (func (export "evaluate_tick") (param i32) (result i32)
                local.get 0
                i32.const 1
                i32.add)
        )"#;
        let wat_v2 = br#"(module
            (func (export "evaluate_tick") (param i32) (result i32)
                local.get 0
                i32.const 10
                i32.add)
        )"#;

        assert!(slot.reload_if_changed(wat_v1, None).expect("load v1"));
        assert_eq!(slot.reload_count(), 1);
        assert_eq!(slot.evaluate_tick(5).expect("eval v1"), 6);

        // Identical bytes -> no-op
        assert!(!slot.reload_if_changed(wat_v1, None).expect("noop v1"));
        assert_eq!(slot.reload_count(), 1);

        // Digest mismatch -> fail closed without disturbing v1
        let err = slot
            .reload_if_changed(wat_v2, Some(&"0".repeat(64)))
            .expect_err("expected sha256 mismatch");
        assert!(err.contains("sha256 mismatch"));
        assert_eq!(slot.evaluate_tick(5).expect("v1 preserved"), 6);

        // Valid hot-swap to v2
        assert!(slot.reload_if_changed(wat_v2, None).expect("load v2"));
        assert_eq!(slot.reload_count(), 2);
        assert_eq!(slot.evaluate_tick(5).expect("eval v2"), 15);
    }

    #[test]
    fn wasmtime_store_limits_reject_excessive_linear_memory_allocation() {
        // 128 KiB ceiling (2 pages of 64 KiB) must reject a 4-page (256 KiB) module.
        let host = WasmAdapterHost::with_limits(10_000, 128 * 1024).expect("host");
        let oom_wat = br#"(module
            (memory 4)
            (func (export "evaluate_tick") (param i32) (result i32)
                local.get 0)
        )"#;
        let err = host
            .run_evaluate_tick(oom_wat, 1)
            .expect_err("memory ceiling must reject 256 KiB module");
        assert!(
            err.contains("instantiate"),
            "expected instantiation memory limit error, got: {err}"
        );
    }
}
