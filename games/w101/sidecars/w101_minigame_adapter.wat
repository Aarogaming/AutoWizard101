(module
  ;; Sandboxed W101 Pet Dance / Minigame Capability Adapter (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory.
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"decision\":\"ExitAfterMaxXp\"}")
  (data (i32.const 64) "{\"decision\":\"ContinueWinning\"}")

  ;; Bump/scratch request allocator starting at byte offset 1024.
  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.gt_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 64512)))
      (then (i32.const 1024))
      (else (i32.const 0))
    )
  )

  ;; Fast scalar tick probe: returns 1 when rounds_won >= 4 (max pet XP exit), else 0.
  (func (export "evaluate_tick") (param $rounds_won i32) (result i32)
    (i32.ge_s (local.get $rounds_won) (i32.const 4))
  )

  ;; Linear-memory capability invoke: expects leading ASCII round digit ('0'..'9'),
  ;; returning packed (resp_ptr << 32) | resp_len JSON decision.
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $first i32)
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then
        (return (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 30)))
      )
    )
    (local.set $first (i32.load8_u (local.get $req_ptr)))
    (if (result i64) (i32.ge_u (local.get $first) (i32.const 52)) ;; >= '4'
      (then
        (i64.const 29) ;; (0 << 32) | 29
      )
      (else
        (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 30))
      )
    )
  )
)
