//! `wasm_adapter`: Sandboxed `.wasm` adapter runtime (`PROP-PLUGIN-WASM-01`)
//! using `wasmtime` with fuel metering and zero Win32/FS/network host imports.

use wasmtime::{Config, Engine, Module, Store};

pub struct WasmAdapterHost {
    engine: Engine,
    fuel_budget: u64,
}

impl WasmAdapterHost {
    pub fn new(fuel_budget: u64) -> Result<Self, String> {
        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg).map_err(|e| format!("wasmtime engine: {e}"))?;
        Ok(Self {
            engine,
            fuel_budget,
        })
    }

    /// Loads and executes a sandboxed WASM/WAT adapter module's `evaluate_tick(i32) -> i32`
    /// under a strict fuel budget. Traps cleanly on infinite loops.
    pub fn run_evaluate_tick(&self, wasm_or_wat: &[u8], arg: i32) -> Result<i32, String> {
        let module = Module::new(&self.engine, wasm_or_wat)
            .map_err(|e| format!("wasmtime module: {e}"))?;
        let mut store = Store::new(&self.engine, ());
        store
            .set_fuel(self.fuel_budget)
            .map_err(|e| format!("wasmtime fuel: {e}"))?;
        let instance = wasmtime::Instance::new(&mut store, &module, &[])
            .map_err(|e| format!("wasmtime instantiate: {e}"))?;
        let func = instance
            .get_typed_func::<i32, i32>(&mut store, "evaluate_tick")
            .map_err(|e| format!("wasmtime export evaluate_tick: {e}"))?;
        func.call(&mut store, arg)
            .map_err(|e| format!("wasmtime trap: {e}"))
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
}
