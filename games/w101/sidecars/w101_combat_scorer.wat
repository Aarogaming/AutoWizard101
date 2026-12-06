(module
  ;; Sandboxed W101 Turn-Based Combat Scorer Sidecar (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory.
  (memory (export "memory") 1)
  (data (i32.const 0) "{\"action\":\"CastHeal\"}")
  (data (i32.const 32) "{\"action\":\"CastAoe\"}")
  (data (i32.const 64) "{\"action\":\"CastBlade\"}")

  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.gt_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 64512)))
      (then (i32.const 1024))
      (else (i32.const 0))
    )
  )

  ;; Scalar probe: input = pips (0..14); >= 4 pips -> 1 (AoE ready), else 0 (buff/blade).
  (func (export "evaluate_tick") (param $pips i32) (result i32)
    (i32.ge_s (local.get $pips) (i32.const 4))
  )

  ;; Linear-memory capability invoke:
  ;;   'L' (low health) -> CastHeal (ptr=0, len=21)
  ;;   '4'..'9' (pips >= 4) -> CastAoe (ptr=32, len=20)
  ;;   otherwise -> CastBlade (ptr=64, len=22)
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $first i32)
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then
        (return (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 22)))
      )
    )
    (local.set $first (i32.load8_u (local.get $req_ptr)))
    (if (result i64) (i32.eq (local.get $first) (i32.const 76)) ;; 'L'
      (then
        (i64.const 21) ;; (0 << 32) | 21
      )
      (else
        (if (result i64) (i32.ge_u (local.get $first) (i32.const 52)) ;; >= '4'
          (then
            (i64.or (i64.shl (i64.const 32) (i64.const 32)) (i64.const 20))
          )
          (else
            (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 22))
          )
        )
      )
    )
  )
)
