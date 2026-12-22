(module
  (import "env" "memory" (memory 1 1))
  ;; The sum of the bytes at `$start`.
  (func (export "sum") (param $start i32) (param $length i32) (result i32)
    (local $total i32)
    (block $done
      (loop $next
        local.get $length
        i32.eqz
        br_if $done
        local.get $total
        local.get $start
        i32.load8_u
        i32.add
        local.set $total
        local.get $start
        i32.const 1
        i32.add
        local.set $start
        local.get $length
        i32.const 1
        i32.sub
        local.set $length
        br $next))
    local.get $total)
  (func (export "bump") (param $at i32)
    local.get $at
    local.get $at
    i32.load8_u
    i32.const 1
    i32.add
    i32.store8)
  (func (export "wide") (param i64 i64) (result i64)
    local.get 0
    local.get 1
    i64.add)
  (func (export "spin")
    (loop $again
      br $again))
  (func (export "crash")
    unreachable))
