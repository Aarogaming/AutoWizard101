(module
  ;; Sandboxed Minecraft Redstone Farm Capability Adapter (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory.
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"phase\":\"FlushWater\"}")
  (data (i32.const 64) "{\"phase\":\"WaitGrowth\"}")

  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.gt_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 64512)))
      (then (i32.const 1024))
      (else (i32.const 0))
    )
  )

  (func (export "evaluate_tick") (param $ready i32) (result i32)
    (i32.ne (local.get $ready) (i32.const 0))
  )

  ;; Linear-memory capability invoke: leading '1' triggers FlushWater, otherwise WaitGrowth.
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $first i32)
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then
        (return (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 22)))
      )
    )
    (local.set $first (i32.load8_u (local.get $req_ptr)))
    (if (result i64) (i32.eq (local.get $first) (i32.const 49)) ;; '1'
      (then
        (i64.const 22) ;; (0 << 32) | 22
      )
      (else
        (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 22))
      )
    )
  )
)
