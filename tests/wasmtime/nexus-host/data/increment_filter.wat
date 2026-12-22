(module
  (import "nexus" "ring" (memory 1))
  (func (export "filter") (param $grant i32) (result i32)
    (local $at i32)
    (local.set $at (i32.load (local.get $grant)))
    (v128.store (local.get $at)
      (i64x2.add (v128.load (local.get $at)) (v128.const i64x2 0 1)))
    (i32.load offset=4 (local.get $grant))))
