(component
  (import "test:host/api" (instance $api
    (type $entry' (record (field "id" u32) (field "name" string)))
    (export "entry" (type $entry (eq $entry')))
    (type $shape' (variant (case "dot") (case "line" u32)))
    (export "shape" (type $shape (eq $shape')))
    (type $colour' (enum "red" "green"))
    (export "colour" (type $colour (eq $colour')))
    (export "echo" (func
      (param "entry" $entry)
      (param "items" (list u32))
      (param "pair" (tuple bool u64))
      (param "maybe" (option string))
      (param "outcome" (result u32 (error string)))
      (param "shape" $shape)
      (param "colour" $colour)
      (result (tuple $entry (list u32) (tuple bool u64) (option string) (result u32 (error string)) $shape $colour))))))
  (alias export $api "entry" (type $given-entry))
  (alias export $api "shape" (type $given-shape))
  (alias export $api "colour" (type $given-colour))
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
  (core func $echo (canon lower (func $api "echo")
    (memory (core memory $libc "memory")) (realloc (core func $libc "realloc"))))
  ;; The arguments arrive flattened and the host writes its answer at 32.
  (core module $m
    (import "host" "echo" (func $echo (param i32 i32 i32 i32 i32 i32 i64 i32 i32 i32 i32 i32 i32 i32 i32 i32 i32)))
    (func (export "run") (param i32 i32 i32 i32 i32 i32 i64 i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      local.get 7
      local.get 8
      local.get 9
      local.get 10
      local.get 11
      local.get 12
      local.get 13
      local.get 14
      local.get 15
      i32.const 32
      call $echo
      i32.const 32))
  (core instance $i (instantiate $m
    (with "host" (instance (export "echo" (func $echo))))))
  (func (export "echo")
      (param "entry" $given-entry)
      (param "items" (list u32))
      (param "pair" (tuple bool u64))
      (param "maybe" (option string))
      (param "outcome" (result u32 (error string)))
      (param "shape" $given-shape)
      (param "colour" $given-colour)
      (result (tuple $given-entry (list u32) (tuple bool u64) (option string) (result u32 (error string)) $given-shape $given-colour))
    (canon lift (core func $i "run")
      (memory (core memory $libc "memory")) (realloc (core func $libc "realloc")))))
