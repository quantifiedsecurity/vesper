(component
  (import "test:host/counters" (instance $api
    (export "counter" (type $counter (sub resource)))
    (export "[constructor]counter" (func (param "start" u32) (result (own $counter))))
    (export "[method]counter.read" (func (param "self" (borrow $counter)) (result u32)))
    (export "consume" (func (param "counter" (own $counter)) (result u32)))))
  (alias export $api "counter" (type $counter))
  (core func $new (canon lower (func $api "[constructor]counter")))
  (core func $read (canon lower (func $api "[method]counter.read")))
  (core func $consume (canon lower (func $api "consume")))
  (core func $drop (canon resource.drop $counter))
  (core module $m
    (import "host" "new" (func $new (param i32) (result i32)))
    (import "host" "read" (func $read (param i32) (result i32)))
    (import "host" "consume" (func $consume (param i32) (result i32)))
    (import "host" "drop" (func $drop (param i32)))
    ;; Makes counters `start` and `start + 1`, reads both, drops the second,
    ;; gives the first to the host, and answers the sum of all three answers.
    (func (export "run") (param $start i32) (result i32)
      (local $first i32)
      (local $second i32)
      (local $sum i32)
      local.get $start
      call $new
      local.set $first
      local.get $start
      i32.const 1
      i32.add
      call $new
      local.set $second
      local.get $first
      call $read
      local.get $second
      call $read
      i32.add
      local.set $sum
      local.get $second
      call $drop
      local.get $first
      call $consume
      local.get $sum
      i32.add))
  (core instance $i (instantiate $m
    (with "host" (instance
      (export "new" (func $new))
      (export "read" (func $read))
      (export "consume" (func $consume))
      (export "drop" (func $drop))))))
  (func (export "run") (param "start" u32) (result u32)
    (canon lift (core func $i "run"))))
