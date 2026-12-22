;; Grows the world memory past two batches of huge-page advice, pausing so that
;; the host gives it. The byte written before still reads 42, the exit status.
(module
  (import "env" "mem_world" (memory $world 1 2048 shared))
  (func $pause
    (drop (memory.atomic.wait32 (i32.const 8) (i32.const 0) (i64.const 100000000))))
  (func (export "run") (result i32)
    (i32.store8 (i32.const 0) (i32.const 42))
    (drop (memory.grow (i32.const 1023)))
    (call $pause)
    (drop (memory.grow (i32.const 1)))
    (call $pause)
    (drop (memory.grow (i32.const 1023)))
    (call $pause)
    (i32.load8_u (i32.const 0))))
