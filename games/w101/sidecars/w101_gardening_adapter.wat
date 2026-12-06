(module
  ;; Sandboxed W101 Stacked-Garden Energy Reserve Adapter (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory.
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"action\":\"CastGardenAoE\"}")
  (data (i32.const 64) "{\"action\":\"HoldInsufficientEnergy\"}")

  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.gt_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 64512)))
      (then (i32.const 1024))
      (else (i32.const 0))
    )
  )

  ;; Scalar probe: returns 1 when energy >= 45 (enough for 4-spell AoE sweep), else 0.
  (func (export "evaluate_tick") (param $energy i32) (result i32)
    (i32.ge_s (local.get $energy) (i32.const 45))
  )

  ;; Linear-memory capability invoke: leading '4'..'9' (>= 40 energy tier) casts Garden AoE,
  ;; otherwise holds without wasting energy or buying Crowns elixirs.
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $first i32)
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then
        (return (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 35)))
      )
    )
    (local.set $first (i32.load8_u (local.get $req_ptr)))
    (if (result i64) (i32.ge_u (local.get $first) (i32.const 52)) ;; >= '4'
      (then
        (i64.const 26) ;; (0 << 32) | 26
      )
      (else
        (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 35))
      )
    )
  )
)
