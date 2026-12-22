;; Fills 64 MiB, decommits it and sleeps, so that samples are taken after the
;; pages went back to the system. A page of it then reads 0.
(module
  (import "env" "vesper_mem_decommit" (func $decommit (param i32 i32 i32)))
  (import "env" "mem_slabs" (memory $slabs 1024 1024 shared))
  (func (export "run") (result i32)
    (memory.fill (i32.const 0) (i32.const 42) (i32.const 0x4000000))
    (call $decommit (i32.const 1) (i32.const 0) (i32.const 0x4000000))
    (drop (memory.atomic.wait32 (i32.const 0) (i32.const 0) (i64.const 500000000)))
    (i32.load (i32.const 0x3ff0000))))
