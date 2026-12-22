(module
  (import "nexus" "ring" (memory 1))
  (func $start
    (i32.store (i32.const 2000) (i32.const 5))
    (loop $again (br $again)))
  (start $start)
  (func (export "filter") (param i32) (result i32) (i32.const 0)))
