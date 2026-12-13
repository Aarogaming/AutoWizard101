(module
  ;; Sandboxed W101 Offline Fetch-Quest Progression & Safety Gate Sidecar (maelstrom-wasm-abi-v1)
  ;; Zero host imports; bounded 1-page (64 KiB) linear memory; single-pass O(N) top-level JSON
  ;; object parser that ignores arbitrary RFC 8259 whitespace around colons/commas/braces,
  ;; rejects malformed JSON, skips nested objects/arrays/escaped strings safely, and requires
  ;; explicit safe values for every safety precondition (fail-closed on missing/null fields,
  ;; matching native Rust `FetchQuestPlanner`).
  (memory (export "memory") 1)

  ;; Response table (offsets 0..1663; request buffer starts at 2048 via `alloc`)
  (data (i32.const 0) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"UserTakeover\",\"physical_input_dispatched\":false}")
  (data (i32.const 128) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"FocusLost\",\"physical_input_dispatched\":false}")
  (data (i32.const 256) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"LoadingOrUnknownLoading\",\"physical_input_dispatched\":false}")
  (data (i32.const 384) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"CombatOrUnknownCombat\",\"physical_input_dispatched\":false}")
  (data (i32.const 512) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"UnreadVitals\",\"physical_input_dispatched\":false}")
  (data (i32.const 640) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"StepBudgetExhausted\",\"physical_input_dispatched\":false}")
  (data (i32.const 768) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"DuplicateDialoguePage\",\"physical_input_dispatched\":false}")
  (data (i32.const 896) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"UnsupportedOrMissingObjective\",\"physical_input_dispatched\":false}")
  (data (i32.const 1024) "{\"ok\":true,\"phase\":\"Completed\",\"decision\":\"Completed\",\"verified_postcondition\":true,\"physical_input_dispatched\":false}")
  (data (i32.const 1152) "{\"ok\":true,\"phase\":\"PageDialogue\",\"decision\":\"ProposeAdvanceDialogue\",\"physical_input_dispatched\":false}")
  (data (i32.const 1280) "{\"ok\":true,\"phase\":\"InteractPrompt\",\"decision\":\"ProposeInteract\",\"physical_input_dispatched\":false}")
  (data (i32.const 1408) "{\"ok\":true,\"phase\":\"NavigateToTarget\",\"decision\":\"ProposeNavigate\",\"physical_input_dispatched\":false}")
  (data (i32.const 1536) "{\"ok\":false,\"phase\":\"Halted\",\"decision\":\"Halted\",\"reason\":\"InvalidJsonPayload\",\"physical_input_dispatched\":false}")

  ;; Key & token table (offsets 1664..2047)
  (data (i32.const 1664) "user_takeover_active")  ;; len 20
  (data (i32.const 1688) "window_focused")        ;; len 14
  (data (i32.const 1704) "loading")               ;; len 7
  (data (i32.const 1712) "in_combat")             ;; len 9
  (data (i32.const 1724) "health_ratio")          ;; len 12
  (data (i32.const 1740) "mana_ratio")            ;; len 10
  (data (i32.const 1752) "duplicate_page")        ;; len 14
  (data (i32.const 1768) "budget_exhausted")      ;; len 16
  (data (i32.const 1788) "steps_used")            ;; len 10
  (data (i32.const 1800) "max_total_steps")       ;; len 15
  (data (i32.const 1820) "quest_completed")       ;; len 15
  (data (i32.const 1840) "journal_advanced")      ;; len 16
  (data (i32.const 1860) "dialogue_open")         ;; len 13
  (data (i32.const 1876) "arrived_at_target")     ;; len 17
  (data (i32.const 1896) "objective_text")        ;; len 14
  (data (i32.const 1912) "true")                  ;; len 4
  (data (i32.const 1920) "false")                 ;; len 5
  (data (i32.const 1928) "null")                  ;; len 4
  (data (i32.const 1936) "Talk To ")              ;; len 8
  (data (i32.const 1948) "Go To ")                ;; len 6

  (func (export "alloc") (param $len i32) (result i32)
    (if (result i32)
      (i32.and (i32.ge_s (local.get $len) (i32.const 0)) (i32.le_s (local.get $len) (i32.const 63488)))
      (then (i32.const 2048))
      (else (i32.const 0))
    )
  )

  ;; Scalar probe: returns 1 when remaining step budget > 0, else 0 (fail closed at 0).
  (func (export "evaluate_tick") (param $remaining_budget i32) (result i32)
    (i32.gt_s (local.get $remaining_budget) (i32.const 0))
  )

  (func $pack (param $ptr i32) (param $len i32) (result i64)
    (i64.or (i64.shl (i64.extend_i32_u (local.get $ptr)) (i64.const 32)) (i64.extend_i32_u (local.get $len)))
  )

  ;; Skips RFC 8259 JSON whitespace (' ', '\t', '\n', '\r').
  (func $skip_ws (param $p i32) (param $end i32) (result i32)
    (local $ch i32)
    (block $done
      (loop $loop
        (br_if $done (i32.ge_s (local.get $p) (local.get $end)))
        (local.set $ch (i32.load8_u (local.get $p)))
        (if (i32.or
              (i32.or (i32.eq (local.get $ch) (i32.const 32)) (i32.eq (local.get $ch) (i32.const 9)))
              (i32.or (i32.eq (local.get $ch) (i32.const 10)) (i32.eq (local.get $ch) (i32.const 13))))
          (then
            (local.set $p (i32.add (local.get $p) (i32.const 1)))
            (br $loop)
          )
        )
        (br $done)
      )
    )
    (local.get $p)
  )

  ;; Returns 1 iff slice [a, a+a_len) equals [b, b+b_len).
  (func $slice_eq (param $a i32) (param $a_len i32) (param $b i32) (param $b_len i32) (result i32)
    (local $i i32)
    (if (i32.ne (local.get $a_len) (local.get $b_len))
      (then (return (i32.const 0)))
    )
    (local.set $i (i32.const 0))
    (block $done
      (loop $cmp
        (br_if $done (i32.ge_s (local.get $i) (local.get $a_len)))
        (if (i32.ne
              (i32.load8_u (i32.add (local.get $a) (local.get $i)))
              (i32.load8_u (i32.add (local.get $b) (local.get $i))))
          (then (return (i32.const 0)))
        )
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $cmp)
      )
    )
    (i32.const 1)
  )

  ;; Returns 1 iff slice [a, a+a_len) starts with [b, b+b_len).
  (func $slice_starts_with (param $a i32) (param $a_len i32) (param $b i32) (param $b_len i32) (result i32)
    (if (i32.lt_s (local.get $a_len) (local.get $b_len))
      (then (return (i32.const 0)))
    )
    (call $slice_eq (local.get $a) (local.get $b_len) (local.get $b) (local.get $b_len))
  )

  ;; Scans a JSON string starting at opening '"' (p), returning position right AFTER closing '"',
  ;; or -1 on unterminated string.
  (func $scan_string_end (param $p i32) (param $end i32) (result i32)
    (local $ch i32)
    (if (i32.or (i32.ge_s (local.get $p) (local.get $end)) (i32.ne (i32.load8_u (local.get $p)) (i32.const 34)))
      (then (return (i32.const -1)))
    )
    (local.set $p (i32.add (local.get $p) (i32.const 1)))
    (block $done
      (loop $loop
        (if (i32.ge_s (local.get $p) (local.get $end))
          (then (return (i32.const -1)))
        )
        (local.set $ch (i32.load8_u (local.get $p)))
        (if (i32.eq (local.get $ch) (i32.const 34)) ;; '"'
          (then (return (i32.add (local.get $p) (i32.const 1))))
        )
        (if (i32.eq (local.get $ch) (i32.const 92)) ;; '\\'
          (then
            (local.set $p (i32.add (local.get $p) (i32.const 2)))
            (br $loop)
          )
        )
        (local.set $p (i32.add (local.get $p) (i32.const 1)))
        (br $loop)
      )
    )
    (i32.const -1)
  )

  ;; Scans any valid JSON value starting at `p`, returning offset right after the value, or -1 on error.
  (func $scan_value_end (param $p i32) (param $end i32) (result i32)
    (local $ch i32)
    (local $depth i32)
    (if (i32.ge_s (local.get $p) (local.get $end))
      (then (return (i32.const -1)))
    )
    (local.set $ch (i32.load8_u (local.get $p)))
    ;; String
    (if (i32.eq (local.get $ch) (i32.const 34))
      (then (return (call $scan_string_end (local.get $p) (local.get $end))))
    )
    ;; Nested object or array (tracks nesting depth while respecting quoted strings)
    (if (i32.or (i32.eq (local.get $ch) (i32.const 123)) (i32.eq (local.get $ch) (i32.const 91)))
      (then
        (local.set $depth (i32.const 1))
        (local.set $p (i32.add (local.get $p) (i32.const 1)))
        (block $nest_done
          (loop $nest
            (if (i32.ge_s (local.get $p) (local.get $end))
              (then (return (i32.const -1)))
            )
            (local.set $ch (i32.load8_u (local.get $p)))
            (if (i32.eq (local.get $ch) (i32.const 34))
              (then
                (local.set $p (call $scan_string_end (local.get $p) (local.get $end)))
                (if (i32.lt_s (local.get $p) (i32.const 0))
                  (then (return (i32.const -1)))
                )
                (br $nest)
              )
            )
            (if (i32.or (i32.eq (local.get $ch) (i32.const 123)) (i32.eq (local.get $ch) (i32.const 91)))
              (then (local.set $depth (i32.add (local.get $depth) (i32.const 1))))
            )
            (if (i32.or (i32.eq (local.get $ch) (i32.const 125)) (i32.eq (local.get $ch) (i32.const 93)))
              (then
                (local.set $depth (i32.sub (local.get $depth) (i32.const 1)))
                (local.set $p (i32.add (local.get $p) (i32.const 1)))
                (if (i32.eq (local.get $depth) (i32.const 0))
                  (then (return (local.get $p)))
                )
                (br $nest)
              )
            )
            (local.set $p (i32.add (local.get $p) (i32.const 1)))
            (br $nest)
          )
        )
        (return (i32.const -1))
      )
    )
    ;; Primitive token (true, false, null, or number): scan until delimiter/whitespace
    (block $prim_done
      (loop $prim
        (br_if $prim_done (i32.ge_s (local.get $p) (local.get $end)))
        (local.set $ch (i32.load8_u (local.get $p)))
        (br_if $prim_done
          (i32.or
            (i32.or (i32.eq (local.get $ch) (i32.const 44)) (i32.eq (local.get $ch) (i32.const 125)))
            (i32.or
              (i32.or (i32.eq (local.get $ch) (i32.const 32)) (i32.eq (local.get $ch) (i32.const 9)))
              (i32.or (i32.eq (local.get $ch) (i32.const 10)) (i32.eq (local.get $ch) (i32.const 13)))
            )
          )
        )
        (local.set $p (i32.add (local.get $p) (i32.const 1)))
        (br $prim)
      )
    )
    (local.get $p)
  )

  ;; Parses a strict JSON boolean slice: 1 = true, 0 = false, -1 = null/invalid.
  (func $parse_bool (param $v_ptr i32) (param $v_len i32) (result i32)
    (if (call $slice_eq (local.get $v_ptr) (local.get $v_len) (i32.const 1912) (i32.const 4))
      (then (return (i32.const 1)))
    )
    (if (call $slice_eq (local.get $v_ptr) (local.get $v_len) (i32.const 1920) (i32.const 5))
      (then (return (i32.const 0)))
    )
    (i32.const -1)
  )

  ;; Returns 1 iff slice is a valid non-negative JSON number (digits with optional decimal fraction), else 0.
  (func $is_nonneg_number (param $v_ptr i32) (param $v_len i32) (result i32)
    (local $i i32)
    (local $ch i32)
    (local $dots i32)
    (local $digits i32)
    (if (i32.le_s (local.get $v_len) (i32.const 0))
      (then (return (i32.const 0)))
    )
    (local.set $i (i32.const 0))
    (local.set $dots (i32.const 0))
    (local.set $digits (i32.const 0))
    (block $done
      (loop $loop
        (br_if $done (i32.ge_s (local.get $i) (local.get $v_len)))
        (local.set $ch (i32.load8_u (i32.add (local.get $v_ptr) (local.get $i))))
        (if (i32.and (i32.ge_u (local.get $ch) (i32.const 48)) (i32.le_u (local.get $ch) (i32.const 57)))
          (then
            (local.set $digits (i32.add (local.get $digits) (i32.const 1)))
          )
          (else
            (if (i32.and (i32.eq (local.get $ch) (i32.const 46)) (i32.eq (local.get $dots) (i32.const 0)))
              (then (local.set $dots (i32.const 1)))
              (else (return (i32.const 0)))
            )
          )
        )
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
    (i32.gt_s (local.get $digits) (i32.const 0))
  )

  ;; Parses a strict non-negative ASCII integer slice, or -1 if invalid.
  (func $parse_uint (param $v_ptr i32) (param $v_len i32) (result i32)
    (local $i i32)
    (local $acc i32)
    (local $ch i32)
    (if (i32.le_s (local.get $v_len) (i32.const 0))
      (then (return (i32.const -1)))
    )
    (local.set $i (i32.const 0))
    (local.set $acc (i32.const 0))
    (block $done
      (loop $loop
        (br_if $done (i32.ge_s (local.get $i) (local.get $v_len)))
        (local.set $ch (i32.load8_u (i32.add (local.get $v_ptr) (local.get $i))))
        (if (i32.or (i32.lt_u (local.get $ch) (i32.const 48)) (i32.gt_u (local.get $ch) (i32.const 57)))
          (then (return (i32.const -1)))
        )
        (local.set $acc (i32.add (i32.mul (local.get $acc) (i32.const 10)) (i32.sub (local.get $ch) (i32.const 48))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $loop)
      )
    )
    (local.get $acc)
  )

  ;; Linear-memory capability invoke deserializing a JSON object of typed FetchQuestObservation
  ;; fields before evaluating fail-closed safety preconditions and progression phase.
  (func (export "invoke") (param $req_ptr i32) (param $req_len i32) (result i64)
    (local $p i32)
    (local $end i32)
    (local $k_ptr i32)
    (local $k_end i32)
    (local $k_len i32)
    (local $v_ptr i32)
    (local $v_end i32)
    (local $v_len i32)
    (local $ch i32)
    ;; Required safety fields initialized to -1 (missing/unknown -> fail closed!)
    (local $takeover i32)
    (local $focused i32)
    (local $loading i32)
    (local $combat i32)
    (local $has_health i32)
    (local $has_mana i32)
    ;; Optional progression / budget fields
    (local $dup_page i32)
    (local $budget_flag i32)
    (local $steps i32)
    (local $max_steps i32)
    (local $completed i32)
    (local $dialogue_open i32)
    (local $arrived i32)
    (local $fetch_obj i32)

    ;; Empty payload fails closed.
    (if (i32.le_s (local.get $req_len) (i32.const 0))
      (then (return (call $pack (i32.const 896) (i32.const 124))))
    )

    (local.set $takeover (i32.const -1))
    (local.set $focused (i32.const -1))
    (local.set $loading (i32.const -1))
    (local.set $combat (i32.const -1))
    (local.set $has_health (i32.const 0))
    (local.set $has_mana (i32.const 0))
    (local.set $dup_page (i32.const 0))
    (local.set $budget_flag (i32.const 0))
    (local.set $steps (i32.const -1))
    (local.set $max_steps (i32.const -1))
    (local.set $completed (i32.const 0))
    (local.set $dialogue_open (i32.const 0))
    (local.set $arrived (i32.const 0))
    (local.set $fetch_obj (i32.const 0))

    (local.set $end (i32.add (local.get $req_ptr) (local.get $req_len)))
    (local.set $p (call $skip_ws (local.get $req_ptr) (local.get $end)))
    ;; Must start with '{'
    (if (i32.or (i32.ge_s (local.get $p) (local.get $end)) (i32.ne (i32.load8_u (local.get $p)) (i32.const 123)))
      (then (return (call $pack (i32.const 1536) (i32.const 113))))
    )
    (local.set $p (call $skip_ws (i32.add (local.get $p) (i32.const 1)) (local.get $end)))

    ;; Handle empty object `{}` -> fails closed on missing safety fields below.
    (if (i32.and (i32.lt_s (local.get $p) (local.get $end)) (i32.eq (i32.load8_u (local.get $p)) (i32.const 125)))
      (then
        (local.set $p (call $skip_ws (i32.add (local.get $p) (i32.const 1)) (local.get $end)))
        (if (i32.ne (local.get $p) (local.get $end))
          (then (return (call $pack (i32.const 1536) (i32.const 113))))
        )
      )
      (else
        ;; Parse top-level `"key" : value` members separated by ',' until '}'.
        (block $obj_done
          (loop $member
            (local.set $k_end (call $scan_string_end (local.get $p) (local.get $end)))
            (if (i32.lt_s (local.get $k_end) (i32.const 0))
              (then (return (call $pack (i32.const 1536) (i32.const 113))))
            )
            (local.set $k_ptr (i32.add (local.get $p) (i32.const 1)))
            (local.set $k_len (i32.sub (i32.sub (local.get $k_end) (local.get $p)) (i32.const 2)))

            (local.set $p (call $skip_ws (local.get $k_end) (local.get $end)))
            ;; Must have ':'
            (if (i32.or (i32.ge_s (local.get $p) (local.get $end)) (i32.ne (i32.load8_u (local.get $p)) (i32.const 58)))
              (then (return (call $pack (i32.const 1536) (i32.const 113))))
            )
            (local.set $v_ptr (call $skip_ws (i32.add (local.get $p) (i32.const 1)) (local.get $end)))
            (local.set $v_end (call $scan_value_end (local.get $v_ptr) (local.get $end)))
            (if (i32.or (i32.lt_s (local.get $v_end) (i32.const 0)) (i32.le_s (local.get $v_end) (local.get $v_ptr)))
              (then (return (call $pack (i32.const 1536) (i32.const 113))))
            )
            (local.set $v_len (i32.sub (local.get $v_end) (local.get $v_ptr)))

            ;; Bind typed fields by exact JSON key name.
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1664) (i32.const 20))
              (then (local.set $takeover (call $parse_bool (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1688) (i32.const 14))
              (then (local.set $focused (call $parse_bool (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1704) (i32.const 7))
              (then (local.set $loading (call $parse_bool (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1712) (i32.const 9))
              (then (local.set $combat (call $parse_bool (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1724) (i32.const 12))
              (then (local.set $has_health (call $is_nonneg_number (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1740) (i32.const 10))
              (then (local.set $has_mana (call $is_nonneg_number (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1752) (i32.const 14))
              (then
                (if (i32.eq (call $parse_bool (local.get $v_ptr) (local.get $v_len)) (i32.const 1))
                  (then (local.set $dup_page (i32.const 1)))
                )
              )
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1768) (i32.const 16))
              (then
                (if (i32.eq (call $parse_bool (local.get $v_ptr) (local.get $v_len)) (i32.const 1))
                  (then (local.set $budget_flag (i32.const 1)))
                )
              )
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1788) (i32.const 10))
              (then (local.set $steps (call $parse_uint (local.get $v_ptr) (local.get $v_len))))
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1800) (i32.const 15))
              (then (local.set $max_steps (call $parse_uint (local.get $v_ptr) (local.get $v_len))))
            )
            (if (i32.or
                  (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1820) (i32.const 15))
                  (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1840) (i32.const 16)))
              (then
                (if (i32.eq (call $parse_bool (local.get $v_ptr) (local.get $v_len)) (i32.const 1))
                  (then (local.set $completed (i32.const 1)))
                )
              )
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1860) (i32.const 13))
              (then
                (if (i32.eq (call $parse_bool (local.get $v_ptr) (local.get $v_len)) (i32.const 1))
                  (then (local.set $dialogue_open (i32.const 1)))
                )
              )
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1876) (i32.const 17))
              (then
                (if (i32.eq (call $parse_bool (local.get $v_ptr) (local.get $v_len)) (i32.const 1))
                  (then (local.set $arrived (i32.const 1)))
                )
              )
            )
            (if (call $slice_eq (local.get $k_ptr) (local.get $k_len) (i32.const 1896) (i32.const 14))
              (then
                (if (i32.and
                      (i32.ge_s (local.get $v_len) (i32.const 2))
                      (i32.eq (i32.load8_u (local.get $v_ptr)) (i32.const 34)))
                  (then
                    (if (i32.or
                          (call $slice_starts_with (i32.add (local.get $v_ptr) (i32.const 1)) (i32.sub (local.get $v_len) (i32.const 2)) (i32.const 1936) (i32.const 8))
                          (call $slice_starts_with (i32.add (local.get $v_ptr) (i32.const 1)) (i32.sub (local.get $v_len) (i32.const 2)) (i32.const 1948) (i32.const 6)))
                      (then (local.set $fetch_obj (i32.const 1)))
                    )
                  )
                )
              )
            )

            (local.set $p (call $skip_ws (local.get $v_end) (local.get $end)))
            (if (i32.ge_s (local.get $p) (local.get $end))
              (then (return (call $pack (i32.const 1536) (i32.const 113))))
            )
            (local.set $ch (i32.load8_u (local.get $p)))
            (if (i32.eq (local.get $ch) (i32.const 44)) ;; ','
              (then
                (local.set $p (call $skip_ws (i32.add (local.get $p) (i32.const 1)) (local.get $end)))
                (br $member)
              )
            )
            (if (i32.eq (local.get $ch) (i32.const 125)) ;; '}'
              (then
                (local.set $p (call $skip_ws (i32.add (local.get $p) (i32.const 1)) (local.get $end)))
                (if (i32.ne (local.get $p) (local.get $end))
                  (then (return (call $pack (i32.const 1536) (i32.const 113))))
                )
                (br $obj_done)
              )
            )
            (return (call $pack (i32.const 1536) (i32.const 113)))
          )
        )
      )
    )

    ;; 1. Strict fail-closed safety preconditions (EVERY required safety input must be explicitly safe).
    (if (i32.ne (local.get $focused) (i32.const 1))
      (then (return (call $pack (i32.const 128) (i32.const 104))))
    )
    (if (i32.ne (local.get $takeover) (i32.const 0))
      (then (return (call $pack (i32.const 0) (i32.const 107))))
    )
    (if (i32.ne (local.get $loading) (i32.const 0))
      (then (return (call $pack (i32.const 256) (i32.const 118))))
    )
    (if (i32.ne (local.get $combat) (i32.const 0))
      (then (return (call $pack (i32.const 384) (i32.const 116))))
    )
    (if (i32.or (i32.ne (local.get $has_health) (i32.const 1)) (i32.ne (local.get $has_mana) (i32.const 1)))
      (then (return (call $pack (i32.const 512) (i32.const 107))))
    )
    (if (i32.eq (local.get $dup_page) (i32.const 1))
      (then (return (call $pack (i32.const 768) (i32.const 116))))
    )
    (if (i32.eq (local.get $budget_flag) (i32.const 1))
      (then (return (call $pack (i32.const 640) (i32.const 114))))
    )
    (if (i32.and (i32.ge_s (local.get $steps) (i32.const 0)) (i32.ge_s (local.get $max_steps) (i32.const 0)))
      (then
        (if (i32.ge_s (local.get $steps) (local.get $max_steps))
          (then (return (call $pack (i32.const 640) (i32.const 114))))
        )
      )
    )

    ;; 2. Verified postcondition completion.
    (if (i32.eq (local.get $completed) (i32.const 1))
      (then (return (call $pack (i32.const 1024) (i32.const 118))))
    )

    ;; 3. Fetch-quest progression phases.
    (if (i32.eq (local.get $dialogue_open) (i32.const 1))
      (then (return (call $pack (i32.const 1152) (i32.const 104))))
    )
    (if (i32.eq (local.get $arrived) (i32.const 1))
      (then (return (call $pack (i32.const 1280) (i32.const 99))))
    )
    (if (i32.eq (local.get $fetch_obj) (i32.const 1))
      (then (return (call $pack (i32.const 1408) (i32.const 101))))
    )

    ;; 4. Default fail closed on unsupported/missing objective.
    (call $pack (i32.const 896) (i32.const 124))
  )
)
