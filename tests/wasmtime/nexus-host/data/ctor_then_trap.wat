(component
  (import "vesper:nexus/host@0.1.0" (instance $host
    (export "blob" (type $blob (sub resource)))
    (export "[constructor]blob" (func (param "tag" u32) (result (own $blob))))
  ))
  (core func $ctor (canon lower (func $host "[constructor]blob")))
  (core module $m
    (import "h" "ctor" (func $ctor (param i32) (result i32)))
    (func $start (drop (call $ctor (i32.const 1))) unreachable)
    (start $start))
  (core instance $hi (export "ctor" (func $ctor)))
  (core instance $i (instantiate $m (with "h" (instance $hi))))
)
