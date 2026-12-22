
(module
  (type $ft (func (result i32)))
  (type $ct (cont $ft))
  (tag $yield (param i32))
  (func $producer (result i32)
    (call $helper)
    (suspend $yield (i32.const 2))
    (i32.const 3))
  (func $helper (local i32) i32.const 40 local.set 0 local.get 0 suspend $yield local.get 0 suspend $yield) (elem declare func $producer)
  (func (export "handle_sum") (result i32)
    (local $k (ref null $ct))
    (local $acc i32)
    (local.set $k (cont.new $ct (ref.func $producer)))
    (loop $again
      (block $on_yield (result i32 (ref $ct))
        (resume $ct (on $yield $on_yield) (local.get $k))
        ;; producer returned normally: add its result and finish
        (return (i32.add (local.get $acc))))
      ;; suspended: stack is [value, continuation]
      (local.set $k)
      (local.set $acc (i32.add (local.get $acc)))
      (br $again))
    (unreachable))
)
