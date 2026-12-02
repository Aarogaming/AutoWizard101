(module
  ;; Sandboxed Dodge Hazard-Lane Survival Adapter (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory.
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"lane\":\"MoveRight\"}")
  (data (i32.const 32) "{\"lane\":\"MoveLeft\"}")
  (data (i32.const 64) "{\"lane\":\"HoldCenter\"}")

  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.gt_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 64512)))
      (then (i32.const 1024))
      (else (i32.const 0))
    )
  )

  ;; Scalar probe: signed hazard x offset (-1=left, 0=clear, +1=right) -> evasion direction (+1/-1/0).
  (func (export "evaluate_tick") (param $hazard_side i32) (result i32)
    (if (result i32) (i32.lt_s (local.get $hazard_side) (i32.const 0))
      (then (i32.const 1))
      (else
        (if (result i32) (i32.gt_s (local.get $hazard_side) (i32.const 0))
          (then (i32.const -1))
          (else (i32.const 0))
        )
      )
    )
  )

  ;; Linear-memory capability invoke: 'L' -> MoveRight, 'R' -> MoveLeft, else HoldCenter.
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $first i32)
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then
        (return (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 21)))
      )
    )
    (local.set $first (i32.load8_u (local.get $req_ptr)))
    (if (result i64) (i32.eq (local.get $first) (i32.const 76)) ;; 'L'
      (then
        (i64.const 20) ;; (0 << 32) | 20
      )
      (else
        (if (result i64) (i32.eq (local.get $first) (i32.const 82)) ;; 'R'
          (then
            (i64.or (i64.shl (i64.const 32) (i64.const 32)) (i64.const 19))
          )
          (else
            (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 21))
          )
        )
      )
    )
  )
)
