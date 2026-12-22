;; `run` writes a mark, decommits its page and reads it back (0). The other
;; exports make the requests the host must refuse.
(module
  (import "env" "vesper_mem_decommit" (func $decommit (param i32 i32 i32)))
  (import "env" "mem_slabs" (memory $slabs 4 8 shared))
  (func (export "run") (result i32)
    (i32.store (i32.const 0) (i32.const 7))
    (call $decommit (i32.const 1) (i32.const 0) (i32.const 65536))
    (i32.load (i32.const 0)))
  (func (export "misaligned")
    (call $decommit (i32.const 1) (i32.const 1) (i32.const 65536)))
  (func (export "past-the-memory")
    (call $decommit (i32.const 1) (i32.const 0) (i32.const -65536)))
  (func (export "no-memory")
    (call $decommit (i32.const 7) (i32.const 0) (i32.const 0)))
  (func (export "absent-memory")
    (call $decommit (i32.const 0) (i32.const 0) (i32.const 0))))
