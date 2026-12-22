(component
  (import "test:host/api" (instance $api
    (export "shout" (func (param "text" string) (result string)))))
  (core module $libc
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const 1024))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $start i32)
      global.get $next
      local.set $start
      global.get $next
      local.get 3
      i32.add
      i32.const 7
      i32.add
      i32.const -8
      i32.and
      global.set $next
      local.get $start))
  (core instance $libc (instantiate $libc))
  (core func $shout (canon lower (func $api "shout")
    (memory (core memory $libc "memory")) (realloc (core func $libc "realloc"))))
  (core module $m
    (import "host" "shout" (func $shout (param i32 i32 i32)))
    (func (export "run") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      i32.const 16
      call $shout
      i32.const 16))
  (core instance $i (instantiate $m
    (with "host" (instance (export "shout" (func $shout))))))
  (func (export "run") (param "text" string) (result string)
    (canon lift (core func $i "run")
      (memory (core memory $libc "memory")) (realloc (core func $libc "realloc")))))
