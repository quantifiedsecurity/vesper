;; Three workers add their ids and count down a barrier that thread 0 waits on:
;; the exit status is 6.
(module
  (import "wasi" "thread-spawn" (func $spawn (param i32) (result i32)))
  (import "env" "mem_world" (memory $world 1 4 shared))
  (import "env" "mem_slabs" (memory $slabs 64 128 shared))
  (memory $scratch 1 1)
  (func (export "run") (result i32)
    (local $active i32)
    (i32.atomic.store $world (i32.const 128) (i32.const 3))
    (drop (call $spawn (i32.const 0)))
    (drop (call $spawn (i32.const 0)))
    (drop (call $spawn (i32.const 0)))
    (block $done
      (loop $wait
        (if (i32.atomic.load $world (i32.const 192)) (then unreachable))
        (local.set $active (i32.atomic.load $world (i32.const 128)))
        (br_if $done (i32.eqz (local.get $active)))
        (drop (memory.atomic.wait32 $world (i32.const 128) (local.get $active) (i64.const -1)))
        (br $wait)))
    (i32.add
      (i32.atomic.load $world (i32.const 1024))
      (i32.mul (i32.load $scratch (i32.const 0)) (i32.const 1000))))
  (func (export "wasi_thread_start") (param $tid i32) (param $arg i32)
    (local $served i32) (local $seen i32)
    (i32.store $scratch (i32.const 0) (local.get $tid))
    (drop (i32.atomic.rmw.add $world (i32.const 1024) (i32.load $scratch (i32.const 0))))
    (drop (i32.atomic.rmw.sub $world (i32.const 128) (i32.const 1)))
    (drop (memory.atomic.notify $world (i32.const 128) (i32.const -1)))
  ))
