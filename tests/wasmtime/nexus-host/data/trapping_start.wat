(module
  (import "nexus" "ring" (memory 1))
  (func $start
    (i32.store (i32.const 3000) (i32.const 9))
    (unreachable))
  (start $start)
  (func (export "filter") (param i32) (result i32) (i32.const 0)))
