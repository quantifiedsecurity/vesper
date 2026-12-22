(module
  (import "nexus" "ring" (memory $ring 1))
  (func (export "filter") (param $grant i32) (result i32)
    (local $src i32) (local $end i32) (local $dst i32) (local $base i32)
    (local.set $base (i32.load offset=0 (local.get $grant)))
    (local.set $src (local.get $base))
    (local.set $dst (local.get $base))
    (local.set $end (i32.add (local.get $base) (i32.load offset=4 (local.get $grant))))
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $src) (local.get $end)))
        (if (i64.eqz (i64.and (i64.load offset=0 (local.get $src)) (i64.const 1)))
          (then
            (i64.store offset=0 (local.get $dst) (i64.load offset=0 (local.get $src)))
            (i64.store offset=8 (local.get $dst)
              (i64.shl (i64.load offset=8 (local.get $src)) (i64.const 1)))
            (local.set $dst (i32.add (local.get $dst) (i32.const 16)))))
        (local.set $src (i32.add (local.get $src) (i32.const 16)))
        (br $next)))
    (i32.sub (local.get $dst) (local.get $base)))
)
