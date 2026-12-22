;; Waits 300 ms on a word nothing writes, so that the host samples the run.
(module
  (import "env" "mem_world" (memory 1 1 shared))
  (func (export "run") (result i32)
    (drop (memory.atomic.wait32 (i32.const 0) (i32.const 0) (i64.const 300000000)))
    (i32.const 0)))
