;; One shared memory named `memory` is the world memory, and thread 0 calls the
;; pool stop after its entry: the trap comes from there.
(module
  (import "env" "memory" (memory 1 4 shared))
  (func (export "run") (result i32)
    (i32.store (i32.const 0) (i32.const 7))
    (i32.load (i32.const 0)))
  (func (export "vesper_pool_stop")
    unreachable))
