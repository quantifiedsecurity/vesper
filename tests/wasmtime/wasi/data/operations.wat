;; A guest for `src/operations.ves`. Its core module makes file and stream
;; calls and logs what each answers, one character or group to a call; the
;; component around it is the canonical ABI for wasmtime-wasi 51's WIT.
;;
;; `run` creates, links, renames and removes beneath the second preopen, calls
;; a file's own methods and drives its streams. `denied` tries the same
;; changes beneath a preopen it may only read. `trap n` makes the n-th call
;; that traps. A log letter after `.` for success is an `error-code`: `a` is
;; its first case, `A` its 27th. A stream error is `x` for closed, or `y`, the
;; error's code and `m` for a debug string.
;;
;; `wasmtime run -S max-io-size=65536 --dir in::/in --dir out::/out
;; --invoke 'run()'` shows what wasmtime-wasi answers.
(component
  (type $ty-wasi:io/error@0.2.12 (;0;)
    (instance
      (export (;0;) "error" (type (sub resource)))
      (type (;1;) (borrow 0))
      (type (;2;) (func (param "self" 1) (result string)))
      (export (;0;) "[method]error.to-debug-string" (func (type 2)))
    )
  )
  (import "wasi:io/error@0.2.12" (instance $wasi:io/error@0.2.12 (;0;) (type $ty-wasi:io/error@0.2.12)))
  (type $ty-wasi:io/poll@0.2.12 (;1;)
    (instance
      (export (;0;) "pollable" (type (sub resource)))
      (type (;1;) (borrow 0))
      (type (;2;) (func (param "self" 1) (result bool)))
      (export (;0;) "[method]pollable.ready" (func (type 2)))
      (type (;3;) (func (param "self" 1)))
      (export (;1;) "[method]pollable.block" (func (type 3)))
      (type (;4;) (list 1))
      (type (;5;) (list u32))
      (type (;6;) (func (param "in" 4) (result 5)))
      (export (;2;) "poll" (func (type 6)))
    )
  )
  (import "wasi:io/poll@0.2.12" (instance $wasi:io/poll@0.2.12 (;1;) (type $ty-wasi:io/poll@0.2.12)))
  (alias export $wasi:io/error@0.2.12 "error" (type $error (;2;)))
  (alias export $wasi:io/poll@0.2.12 "pollable" (type $pollable (;3;)))
  (type $ty-wasi:io/streams@0.2.12 (;4;)
    (instance
      (export (;0;) "input-stream" (type (sub resource)))
      (export (;1;) "output-stream" (type (sub resource)))
      (alias outer 1 $error (type (;2;)))
      (export (;3;) "error" (type (eq 2)))
      (type (;4;) (own 3))
      (type (;5;) (variant (case "last-operation-failed" 4) (case "closed")))
      (export (;6;) "stream-error" (type (eq 5)))
      (alias outer 1 $pollable (type (;7;)))
      (export (;8;) "pollable" (type (eq 7)))
      (type (;9;) (borrow 0))
      (type (;10;) (list u8))
      (type (;11;) (result 10 (error 6)))
      (type (;12;) (func (param "self" 9) (param "len" u64) (result 11)))
      (export (;0;) "[method]input-stream.read" (func (type 12)))
      (export (;1;) "[method]input-stream.blocking-read" (func (type 12)))
      (type (;13;) (result u64 (error 6)))
      (type (;14;) (func (param "self" 9) (param "len" u64) (result 13)))
      (export (;2;) "[method]input-stream.skip" (func (type 14)))
      (export (;3;) "[method]input-stream.blocking-skip" (func (type 14)))
      (type (;15;) (own 8))
      (type (;16;) (func (param "self" 9) (result 15)))
      (export (;4;) "[method]input-stream.subscribe" (func (type 16)))
      (type (;17;) (borrow 1))
      (type (;18;) (func (param "self" 17) (result 13)))
      (export (;5;) "[method]output-stream.check-write" (func (type 18)))
      (type (;19;) (result (error 6)))
      (type (;20;) (func (param "self" 17) (param "contents" 10) (result 19)))
      (export (;6;) "[method]output-stream.write" (func (type 20)))
      (export (;7;) "[method]output-stream.blocking-write-and-flush" (func (type 20)))
      (type (;21;) (func (param "self" 17) (result 19)))
      (export (;8;) "[method]output-stream.flush" (func (type 21)))
      (export (;9;) "[method]output-stream.blocking-flush" (func (type 21)))
      (type (;22;) (func (param "self" 17) (result 15)))
      (export (;10;) "[method]output-stream.subscribe" (func (type 22)))
      (type (;23;) (func (param "self" 17) (param "len" u64) (result 19)))
      (export (;11;) "[method]output-stream.write-zeroes" (func (type 23)))
      (export (;12;) "[method]output-stream.blocking-write-zeroes-and-flush" (func (type 23)))
      (type (;24;) (func (param "self" 17) (param "src" 9) (param "len" u64) (result 13)))
      (export (;13;) "[method]output-stream.splice" (func (type 24)))
      (export (;14;) "[method]output-stream.blocking-splice" (func (type 24)))
    )
  )
  (import "wasi:io/streams@0.2.12" (instance $wasi:io/streams@0.2.12 (;2;) (type $ty-wasi:io/streams@0.2.12)))
  (type $ty-wasi:clocks/wall-clock@0.2.12 (;5;)
    (instance
      (type (;0;) (record (field "seconds" u64) (field "nanoseconds" u32)))
      (export (;1;) "datetime" (type (eq 0)))
    )
  )
  (import "wasi:clocks/wall-clock@0.2.12" (instance $wasi:clocks/wall-clock@0.2.12 (;3;) (type $ty-wasi:clocks/wall-clock@0.2.12)))
  (alias export $wasi:clocks/wall-clock@0.2.12 "datetime" (type $datetime (;6;)))
  (alias export $wasi:io/streams@0.2.12 "input-stream" (type $input-stream (;7;)))
  (alias export $wasi:io/streams@0.2.12 "output-stream" (type $output-stream (;8;)))
  (alias export $wasi:io/streams@0.2.12 "error" (type $"#type9 error" (@name "error") (;9;)))
  (type $ty-wasi:filesystem/types@0.2.12 (;10;)
    (instance
      (export (;0;) "descriptor" (type (sub resource)))
      (type (;1;) (flags "symlink-follow"))
      (export (;2;) "path-flags" (type (eq 1)))
      (type (;3;) (flags "create" "directory" "exclusive" "truncate"))
      (export (;4;) "open-flags" (type (eq 3)))
      (type (;5;) (flags "read" "write" "file-integrity-sync" "data-integrity-sync" "requested-write-sync" "mutate-directory"))
      (export (;6;) "descriptor-flags" (type (eq 5)))
      (type (;7;) (enum "access" "would-block" "already" "bad-descriptor" "busy" "deadlock" "quota" "exist" "file-too-large" "illegal-byte-sequence" "in-progress" "interrupted" "invalid" "io" "is-directory" "loop" "too-many-links" "message-size" "name-too-long" "no-device" "no-entry" "no-lock" "insufficient-memory" "insufficient-space" "not-directory" "not-empty" "not-recoverable" "unsupported" "no-tty" "no-such-device" "overflow" "not-permitted" "pipe" "read-only" "invalid-seek" "text-file-busy" "cross-device"))
      (export (;8;) "error-code" (type (eq 7)))
      (type (;9;) (enum "unknown" "block-device" "character-device" "directory" "fifo" "symbolic-link" "regular-file" "socket"))
      (export (;10;) "descriptor-type" (type (eq 9)))
      (type (;11;) u64)
      (export (;12;) "link-count" (type (eq 11)))
      (type (;13;) u64)
      (export (;14;) "filesize" (type (eq 13)))
      (alias outer 1 $datetime (type (;15;)))
      (export (;16;) "datetime" (type (eq 15)))
      (type (;17;) (option 16))
      (type (;18;) (record (field "type" 10) (field "link-count" 12) (field "size" 14) (field "data-access-timestamp" 17) (field "data-modification-timestamp" 17) (field "status-change-timestamp" 17)))
      (export (;19;) "descriptor-stat" (type (eq 18)))
      (type (;20;) (variant (case "no-change") (case "now") (case "timestamp" 16)))
      (export (;21;) "new-timestamp" (type (eq 20)))
      (type (;22;) (enum "normal" "sequential" "random" "will-need" "dont-need" "no-reuse"))
      (export (;23;) "advice" (type (eq 22)))
      (alias outer 1 $input-stream (type (;24;)))
      (export (;25;) "input-stream" (type (eq 24)))
      (alias outer 1 $output-stream (type (;26;)))
      (export (;27;) "output-stream" (type (eq 26)))
      (alias outer 1 $"#type9 error" (type (;28;)))
      (export (;29;) "error" (type (eq 28)))
      (type (;30;) (borrow 0))
      (type (;31;) (own 25))
      (type (;32;) (result 31 (error 8)))
      (type (;33;) (func (param "self" 30) (param "offset" 14) (result 32)))
      (export (;0;) "[method]descriptor.read-via-stream" (func (type 33)))
      (type (;34;) (own 27))
      (type (;35;) (result 34 (error 8)))
      (type (;36;) (func (param "self" 30) (param "offset" 14) (result 35)))
      (export (;1;) "[method]descriptor.write-via-stream" (func (type 36)))
      (type (;37;) (func (param "self" 30) (result 35)))
      (export (;2;) "[method]descriptor.append-via-stream" (func (type 37)))
      (type (;38;) (result (error 8)))
      (type (;39;) (func (param "self" 30) (param "offset" 14) (param "length" 14) (param "advice" 23) (result 38)))
      (export (;3;) "[method]descriptor.advise" (func (type 39)))
      (type (;40;) (func (param "self" 30) (result 38)))
      (export (;4;) "[method]descriptor.sync-data" (func (type 40)))
      (type (;41;) (result 10 (error 8)))
      (type (;42;) (func (param "self" 30) (result 41)))
      (export (;5;) "[method]descriptor.get-type" (func (type 42)))
      (type (;43;) (func (param "self" 30) (param "size" 14) (result 38)))
      (export (;6;) "[method]descriptor.set-size" (func (type 43)))
      (type (;44;) (func (param "self" 30) (param "data-access-timestamp" 21) (param "data-modification-timestamp" 21) (result 38)))
      (export (;7;) "[method]descriptor.set-times" (func (type 44)))
      (type (;45;) (list u8))
      (type (;46;) (tuple 45 bool))
      (type (;47;) (result 46 (error 8)))
      (type (;48;) (func (param "self" 30) (param "length" 14) (param "offset" 14) (result 47)))
      (export (;8;) "[method]descriptor.read" (func (type 48)))
      (type (;49;) (result 14 (error 8)))
      (type (;50;) (func (param "self" 30) (param "buffer" 45) (param "offset" 14) (result 49)))
      (export (;9;) "[method]descriptor.write" (func (type 50)))
      (export (;10;) "[method]descriptor.sync" (func (type 40)))
      (type (;51;) (func (param "self" 30) (param "path" string) (result 38)))
      (export (;11;) "[method]descriptor.create-directory-at" (func (type 51)))
      (type (;52;) (result 19 (error 8)))
      (type (;53;) (func (param "self" 30) (param "path-flags" 2) (param "path" string) (result 52)))
      (export (;12;) "[method]descriptor.stat-at" (func (type 53)))
      (type (;54;) (func (param "self" 30) (param "path-flags" 2) (param "path" string) (param "data-access-timestamp" 21) (param "data-modification-timestamp" 21) (result 38)))
      (export (;13;) "[method]descriptor.set-times-at" (func (type 54)))
      (type (;55;) (func (param "self" 30) (param "old-path-flags" 2) (param "old-path" string) (param "new-descriptor" 30) (param "new-path" string) (result 38)))
      (export (;14;) "[method]descriptor.link-at" (func (type 55)))
      (type (;56;) (own 0))
      (type (;57;) (result 56 (error 8)))
      (type (;58;) (func (param "self" 30) (param "path-flags" 2) (param "path" string) (param "open-flags" 4) (param "flags" 6) (result 57)))
      (export (;15;) "[method]descriptor.open-at" (func (type 58)))
      (type (;59;) (result string (error 8)))
      (type (;60;) (func (param "self" 30) (param "path" string) (result 59)))
      (export (;16;) "[method]descriptor.readlink-at" (func (type 60)))
      (export (;17;) "[method]descriptor.remove-directory-at" (func (type 51)))
      (type (;61;) (func (param "self" 30) (param "old-path" string) (param "new-descriptor" 30) (param "new-path" string) (result 38)))
      (export (;18;) "[method]descriptor.rename-at" (func (type 61)))
      (type (;62;) (func (param "self" 30) (param "old-path" string) (param "new-path" string) (result 38)))
      (export (;19;) "[method]descriptor.symlink-at" (func (type 62)))
      (export (;20;) "[method]descriptor.unlink-file-at" (func (type 51)))
      (type (;63;) (func (param "self" 30) (param "other" 30) (result bool)))
      (export (;21;) "[method]descriptor.is-same-object" (func (type 63)))
      (type (;64;) (borrow 29))
      (type (;65;) (option 8))
      (type (;66;) (func (param "err" 64) (result 65)))
      (export (;22;) "filesystem-error-code" (func (type 66)))
    )
  )
  (import "wasi:filesystem/types@0.2.12" (instance $wasi:filesystem/types@0.2.12 (;4;) (type $ty-wasi:filesystem/types@0.2.12)))
  (alias export $wasi:filesystem/types@0.2.12 "descriptor" (type $descriptor (;11;)))
  (type $ty-wasi:filesystem/preopens@0.2.12 (;12;)
    (instance
      (alias outer 1 $descriptor (type (;0;)))
      (export (;1;) "descriptor" (type (eq 0)))
      (type (;2;) (own 1))
      (type (;3;) (tuple 2 string))
      (type (;4;) (list 3))
      (type (;5;) (func (result 4)))
      (export (;0;) "get-directories" (func (type 5)))
    )
  )
  (import "wasi:filesystem/preopens@0.2.12" (instance $wasi:filesystem/preopens@0.2.12 (;5;) (type $ty-wasi:filesystem/preopens@0.2.12)))
  (core module $main (;0;)
    (type (;0;) (func (param i32)))
    (type (;1;) (func (param i32 i32 i32 i32 i32 i32 i32)))
    (type (;2;) (func (param i32 i32 i32 i32)))
    (type (;3;) (func (param i32 i32 i32 i32 i32 i32 i32 i32)))
    (type (;4;) (func (param i32 i32 i32 i32 i32 i32)))
    (type (;5;) (func (param i32 i32 i32 i32 i32)))
    (type (;6;) (func (param i32 i32 i32 i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;7;) (func (param i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;8;) (func (param i32 i32)))
    (type (;9;) (func (param i32 i64 i32)))
    (type (;10;) (func (param i32 i64 i64 i32 i32)))
    (type (;11;) (func (param i32 i64 i64 i32)))
    (type (;12;) (func (param i32 i32 i32 i64 i32)))
    (type (;13;) (func (param i32 i32) (result i32)))
    (type (;14;) (func (param i32) (result i32)))
    (type (;15;) (func (param i32 i32 i32)))
    (type (;16;) (func (param i32 i32 i64 i32)))
    (type (;17;) (func (param i32 i32 i32 i32) (result i32)))
    (type (;18;) (func (param i64)))
    (type (;19;) (func))
    (type (;20;) (func (result i32)))
    (type (;21;) (func (param i32 i32 i32 i32 i32 i32) (result i32)))
    (type (;22;) (func (param i32 i32 i32 i32 i32 i64)))
    (type (;23;) (func (param i32 i32 i64)))
    (type (;24;) (func (param i32 i64)))
    (type (;25;) (func (param i32 i64 i64)))
    (type (;26;) (func (param i32 i32 i32 i64)))
    (type (;27;) (func (param i32 i64) (result i32)))
    (import "wasi:filesystem/preopens@0.2.12" "get-directories" (func $directories (;0;) (type 0)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.open-at" (func $open-at (;1;) (type 1)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.create-directory-at" (func $mkdir-at (;2;) (type 2)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.remove-directory-at" (func $rmdir-at (;3;) (type 2)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.unlink-file-at" (func $unlink-at (;4;) (type 2)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.rename-at" (func $rename-at (;5;) (type 1)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.link-at" (func $link-at (;6;) (type 3)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.symlink-at" (func $symlink-at (;7;) (type 4)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.readlink-at" (func $readlink-at (;8;) (type 2)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.stat-at" (func $stat-at (;9;) (type 5)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.set-times-at" (func $set-times-at (;10;) (type 6)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.set-times" (func $set-times (;11;) (type 7)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.get-type" (func $get-type (;12;) (type 8)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.set-size" (func $set-size (;13;) (type 9)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.sync" (func $sync (;14;) (type 8)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.sync-data" (func $sync-data (;15;) (type 8)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.advise" (func $advise (;16;) (type 10)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.read" (func $read (;17;) (type 11)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.write" (func $write (;18;) (type 12)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.is-same-object" (func $same (;19;) (type 13)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.read-via-stream" (func $read-via (;20;) (type 9)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.write-via-stream" (func $write-via (;21;) (type 9)))
    (import "wasi:filesystem/types@0.2.12" "[method]descriptor.append-via-stream" (func $append-via (;22;) (type 8)))
    (import "wasi:filesystem/types@0.2.12" "filesystem-error-code" (func $filesystem-code (;23;) (type 8)))
    (import "wasi:io/error@0.2.12" "[method]error.to-debug-string" (func $debug-string (;24;) (type 8)))
    (import "wasi:io/error@0.2.12" "[resource-drop]error" (func $drop-error (;25;) (type 0)))
    (import "wasi:io/poll@0.2.12" "[method]pollable.ready" (func $ready (;26;) (type 14)))
    (import "wasi:io/poll@0.2.12" "[method]pollable.block" (func $block (;27;) (type 0)))
    (import "wasi:io/poll@0.2.12" "poll" (func $poll (;28;) (type 15)))
    (import "wasi:io/poll@0.2.12" "[resource-drop]pollable" (func $drop-pollable (;29;) (type 0)))
    (import "wasi:io/streams@0.2.12" "[method]input-stream.read" (func $in-read (;30;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]input-stream.blocking-read" (func $in-blocking-read (;31;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]input-stream.skip" (func $in-skip (;32;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]input-stream.blocking-skip" (func $in-blocking-skip (;33;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]input-stream.subscribe" (func $in-subscribe (;34;) (type 14)))
    (import "wasi:io/streams@0.2.12" "[resource-drop]input-stream" (func $drop-input (;35;) (type 0)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.check-write" (func $check-write (;36;) (type 8)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.write" (func $out-write (;37;) (type 2)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.blocking-write-and-flush" (func $write-flush (;38;) (type 2)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.flush" (func $flush (;39;) (type 8)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.blocking-flush" (func $blocking-flush (;40;) (type 8)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.subscribe" (func $out-subscribe (;41;) (type 14)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.write-zeroes" (func $zeroes (;42;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.blocking-write-zeroes-and-flush" (func $zeroes-flush (;43;) (type 9)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.splice" (func $splice (;44;) (type 16)))
    (import "wasi:io/streams@0.2.12" "[method]output-stream.blocking-splice" (func $blocking-splice (;45;) (type 16)))
    (import "wasi:io/streams@0.2.12" "[resource-drop]output-stream" (func $drop-output (;46;) (type 0)))
    (memory (;0;) 4)
    (global $R (;0;) i32 i32.const 1024)
    (global $E (;1;) i32 i32.const 1280)
    (global $length (;2;) (mut i32) i32.const 0)
    (global $heap (;3;) (mut i32) i32.const 131072)
    (global $in (;4;) (mut i32) i32.const 0)
    (global $out (;5;) (mut i32) i32.const 0)
    (export "memory" (memory 0))
    (export "cabi_realloc" (func 47))
    (export "run" (func 101))
    (export "denied" (func 102))
    (export "trap" (func 103))
    (func (;47;) (type 17) (param $old i32) (param $old-size i32) (param $align i32) (param $size i32) (result i32)
      (local $at i32)
      global.get $heap
      i32.const 7
      i32.add
      i32.const -8
      i32.and
      local.set $at
      local.get $at
      local.get $size
      i32.add
      global.set $heap
      local.get $at
    )
    (func $put (;48;) (type 0) (param $c i32)
      i32.const 65536
      global.get $length
      i32.add
      local.get $c
      i32.store8
      global.get $length
      i32.const 1
      i32.add
      global.set $length
    )
    (func $byte (;49;) (type 0) (param $c i32)
      local.get $c
      i32.const 95
      local.get $c
      select
      call $put
    )
    (func $bytes (;50;) (type 8) (param $at i32) (param $count i32)
      block $done
        loop $next
          local.get $count
          i32.eqz
          br_if $done
          local.get $at
          i32.load8_u
          call $byte
          local.get $at
          i32.const 1
          i32.add
          local.set $at
          local.get $count
          i32.const 1
          i32.sub
          local.set $count
          br $next
        end
      end
    )
    (func $number (;51;) (type 18) (param $n i64)
      local.get $n
      i64.const 10
      i64.ge_u
      if ;; label = @1
        local.get $n
        i64.const 10
        i64.div_u
        call $number
      end
      i32.const 48
      local.get $n
      i64.const 10
      i64.rem_u
      i32.wrap_i64
      i32.add
      call $put
    )
    (func $section (;52;) (type 0) (param $c i32)
      i32.const 10
      call $put
      local.get $c
      call $put
      i32.const 58
      call $put
    )
    (func $code (;53;) (type 0) (param $c i32)
      local.get $c
      i32.const 26
      i32.lt_u
      if ;; label = @1
        i32.const 97
        local.get $c
        i32.add
        call $put
      else
        i32.const 39
        local.get $c
        i32.add
        call $put
      end
    )
    (func $outcome (;54;) (type 14) (param $at i32) (result i32)
      global.get $R
      i32.load8_u
      if ;; label = @1
        global.get $R
        local.get $at
        i32.add
        i32.load8_u
        call $code
        i32.const 0
        return
      end
      i32.const 1
    )
    (func $unit (;55;) (type 19)
      i32.const 1
      call $outcome
      if ;; label = @1
        i32.const 46
        call $put
      end
    )
    (func $handle (;56;) (type 20) (result i32)
      i32.const 4
      call $outcome
      if ;; label = @1
        i32.const 46
        call $put
        global.get $R
        i32.const 4
        i32.add
        i32.load
        return
      end
      i32.const -1
    )
    (func $open (;57;) (type 21) (param $d i32) (param $follow i32) (param $p i32) (param $l i32) (param $how i32) (param $flags i32) (result i32)
      local.get $d
      local.get $follow
      local.get $p
      local.get $l
      local.get $how
      local.get $flags
      global.get $R
      call $open-at
      call $handle
    )
    (func $mkdir (;58;) (type 15) (param $d i32) (param $p i32) (param $l i32)
      local.get $d
      local.get $p
      local.get $l
      global.get $R
      call $mkdir-at
      call $unit
    )
    (func $rmdir (;59;) (type 15) (param $d i32) (param $p i32) (param $l i32)
      local.get $d
      local.get $p
      local.get $l
      global.get $R
      call $rmdir-at
      call $unit
    )
    (func $unlink (;60;) (type 15) (param $d i32) (param $p i32) (param $l i32)
      local.get $d
      local.get $p
      local.get $l
      global.get $R
      call $unlink-at
      call $unit
    )
    (func $rename (;61;) (type 4) (param $d i32) (param $p i32) (param $l i32) (param $to i32) (param $q i32) (param $m i32)
      local.get $d
      local.get $p
      local.get $l
      local.get $to
      local.get $q
      local.get $m
      global.get $R
      call $rename-at
      call $unit
    )
    (func $link (;62;) (type 1) (param $d i32) (param $follow i32) (param $p i32) (param $l i32) (param $to i32) (param $q i32) (param $m i32)
      local.get $d
      local.get $follow
      local.get $p
      local.get $l
      local.get $to
      local.get $q
      local.get $m
      global.get $R
      call $link-at
      call $unit
    )
    (func $symlink (;63;) (type 5) (param $d i32) (param $p i32) (param $l i32) (param $q i32) (param $m i32)
      local.get $d
      local.get $p
      local.get $l
      local.get $q
      local.get $m
      global.get $R
      call $symlink-at
      call $unit
    )
    (func $readlink (;64;) (type 15) (param $d i32) (param $p i32) (param $l i32)
      local.get $d
      local.get $p
      local.get $l
      global.get $R
      call $readlink-at
      i32.const 4
      call $outcome
      if ;; label = @1
        i32.const 60
        call $put
        global.get $R
        i32.const 4
        i32.add
        i32.load
        global.get $R
        i32.const 8
        i32.add
        i32.load
        call $bytes
        i32.const 62
        call $put
      end
    )
    (func $look (;65;) (type 2) (param $d i32) (param $follow i32) (param $p i32) (param $l i32)
      local.get $d
      local.get $follow
      local.get $p
      local.get $l
      global.get $R
      call $stat-at
      i32.const 8
      call $outcome
      if ;; label = @1
        global.get $R
        i32.const 8
        i32.add
        i32.load8_u
        call $code
        global.get $R
        i32.const 8
        i32.add
        i32.load8_u
        i32.const 6
        i32.eq
        if ;; label = @2
          global.get $R
          i32.const 24
          i32.add
          i64.load
          call $number
        end
      end
    )
    (func $touch-at (;66;) (type 22) (param $d i32) (param $follow i32) (param $p i32) (param $l i32) (param $kind i32) (param $seconds i64)
      local.get $d
      local.get $follow
      local.get $p
      local.get $l
      local.get $kind
      local.get $seconds
      i32.const 5
      i32.const 2
      i64.const 2000
      i32.const 0
      global.get $R
      call $set-times-at
      call $unit
    )
    (func $touch (;67;) (type 23) (param $d i32) (param $kind i32) (param $seconds i64)
      local.get $d
      local.get $kind
      local.get $seconds
      i32.const 5
      i32.const 1
      i64.const 0
      i32.const 0
      global.get $R
      call $set-times
      call $unit
    )
    (func $type (;68;) (type 0) (param $d i32)
      local.get $d
      global.get $R
      call $get-type
      i32.const 1
      call $outcome
      if ;; label = @1
        global.get $R
        i32.const 1
        i32.add
        i32.load8_u
        call $code
      end
    )
    (func $resize (;69;) (type 24) (param $d i32) (param $size i64)
      local.get $d
      local.get $size
      global.get $R
      call $set-size
      call $unit
    )
    (func $flush-file (;70;) (type 0) (param $d i32)
      local.get $d
      global.get $R
      call $sync
      call $unit
      local.get $d
      global.get $R
      call $sync-data
      call $unit
    )
    (func $hint (;71;) (type 8) (param $d i32) (param $advice i32)
      local.get $d
      i64.const 0
      i64.const 0
      local.get $advice
      global.get $R
      call $advise
      call $unit
    )
    (func $pread (;72;) (type 25) (param $d i32) (param $count i64) (param $from i64)
      local.get $d
      local.get $count
      local.get $from
      global.get $R
      call $read
      i32.const 4
      call $outcome
      if ;; label = @1
        i32.const 40
        call $put
        global.get $R
        i32.const 4
        i32.add
        i32.load
        global.get $R
        i32.const 8
        i32.add
        i32.load
        call $bytes
        i32.const 41
        call $put
        global.get $R
        i32.const 12
        i32.add
        i32.load8_u
        if ;; label = @2
          i32.const 36
          call $put
        end
      end
    )
    (func $pwrite (;73;) (type 26) (param $d i32) (param $p i32) (param $l i32) (param $from i64)
      local.get $d
      local.get $p
      local.get $l
      local.get $from
      global.get $R
      call $write
      i32.const 8
      call $outcome
      if ;; label = @1
        global.get $R
        i32.const 8
        i32.add
        i64.load
        call $number
      end
    )
    (func $reading (;74;) (type 27) (param $d i32) (param $from i64) (result i32)
      local.get $d
      local.get $from
      global.get $R
      call $read-via
      call $handle
    )
    (func $writing (;75;) (type 27) (param $d i32) (param $from i64) (result i32)
      local.get $d
      local.get $from
      global.get $R
      call $write-via
      call $handle
    )
    (func $appending (;76;) (type 14) (param $d i32) (result i32)
      local.get $d
      global.get $R
      call $append-via
      call $handle
    )
    (func $broke (;77;) (type 0) (param $at i32)
      (local $error i32)
      local.get $at
      i32.load8_u
      if ;; label = @1
        i32.const 120
        call $put
      else
        i32.const 121
        call $put
        local.get $at
        i32.const 4
        i32.add
        i32.load
        local.set $error
        local.get $error
        global.get $E
        call $filesystem-code
        global.get $E
        i32.load8_u
        if ;; label = @2
          global.get $E
          i32.const 1
          i32.add
          i32.load8_u
          call $code
        else
          i32.const 45
          call $put
        end
        local.get $error
        global.get $E
        call $debug-string
        global.get $E
        i32.const 4
        i32.add
        i32.load
        if ;; label = @2
          i32.const 109
          call $put
        end
        local.get $error
        call $drop-error
      end
    )
    (func $got (;78;) (type 19)
      global.get $R
      i32.load8_u
      if ;; label = @1
        global.get $R
        i32.const 4
        i32.add
        call $broke
      else
        i32.const 91
        call $put
        global.get $R
        i32.const 4
        i32.add
        i32.load
        global.get $R
        i32.const 8
        i32.add
        i32.load
        call $bytes
        i32.const 93
        call $put
      end
    )
    (func $counted (;79;) (type 19)
      global.get $R
      i32.load8_u
      if ;; label = @1
        global.get $R
        i32.const 8
        i32.add
        call $broke
      else
        global.get $R
        i32.const 8
        i32.add
        i64.load
        call $number
        i32.const 44
        call $put
      end
    )
    (func $done (;80;) (type 19)
      global.get $R
      i32.load8_u
      if ;; label = @1
        global.get $R
        i32.const 4
        i32.add
        call $broke
      else
        i32.const 46
        call $put
      end
    )
    (func $take (;81;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $in-read
      call $got
    )
    (func $take-waiting (;82;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $in-blocking-read
      call $got
    )
    (func $pass (;83;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $in-skip
      call $counted
    )
    (func $pass-waiting (;84;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $in-blocking-skip
      call $counted
    )
    (func $wait (;85;) (type 0) (param $p i32)
      local.get $p
      call $block
      i32.const 114
      i32.const 110
      local.get $p
      call $ready
      select
      call $put
      local.get $p
      call $drop-pollable
    )
    (func $wait-input (;86;) (type 0) (param $s i32)
      local.get $s
      call $in-subscribe
      call $wait
    )
    (func $wait-output (;87;) (type 0) (param $s i32)
      local.get $s
      call $out-subscribe
      call $wait
    )
    (func $permit (;88;) (type 0) (param $s i32)
      local.get $s
      global.get $R
      call $check-write
      call $counted
    )
    (func $give (;89;) (type 15) (param $s i32) (param $p i32) (param $l i32)
      local.get $s
      local.get $p
      local.get $l
      global.get $R
      call $out-write
      call $done
    )
    (func $give-flushed (;90;) (type 15) (param $s i32) (param $p i32) (param $l i32)
      local.get $s
      local.get $p
      local.get $l
      global.get $R
      call $write-flush
      call $done
    )
    (func $push (;91;) (type 0) (param $s i32)
      local.get $s
      global.get $R
      call $flush
      call $done
      local.get $s
      global.get $R
      call $blocking-flush
      call $done
    )
    (func $blank (;92;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $zeroes
      call $done
    )
    (func $blank-flushed (;93;) (type 24) (param $s i32) (param $count i64)
      local.get $s
      local.get $count
      global.get $R
      call $zeroes-flush
      call $done
    )
    (func $move (;94;) (type 23) (param $to i32) (param $from i32) (param $count i64)
      local.get $to
      local.get $from
      local.get $count
      global.get $R
      call $splice
      call $counted
    )
    (func $move-waiting (;95;) (type 23) (param $to i32) (param $from i32) (param $count i64)
      local.get $to
      local.get $from
      local.get $count
      global.get $R
      call $blocking-splice
      call $counted
    )
    (func $preopened (;96;) (type 19)
      (local $list i32)
      global.get $R
      call $directories
      global.get $R
      i32.load
      local.set $list
      local.get $list
      i32.load
      global.set $in
      local.get $list
      i32.const 12
      i32.add
      i32.load
      global.set $out
    )
    (func $answer (;97;) (type 20) (result i32)
      global.get $R
      i32.const 65536
      i32.store
      global.get $R
      i32.const 4
      i32.add
      global.get $length
      i32.store
      global.get $R
    )
    (func $names (;98;) (type 19)
      (local $o i32)
      global.get $out
      local.set $o
      i32.const 65
      call $section
      local.get $o
      i32.const 4096
      i32.const 1
      call $mkdir
      local.get $o
      i32.const 4096
      i32.const 1
      call $mkdir
      local.get $o
      i32.const 4098
      i32.const 5
      call $mkdir
      local.get $o
      i32.const 4104
      i32.const 9
      call $mkdir
      local.get $o
      i32.const 4114
      i32.const 9
      call $mkdir
      local.get $o
      i32.const 4124
      i32.const 4
      call $mkdir
      local.get $o
      i32.const 4129
      i32.const 0
      call $mkdir
      local.get $o
      i32.const 4130
      i32.const 3
      call $mkdir
      local.get $o
      i32.const 4134
      i32.const 4
      call $mkdir
      local.get $o
      i32.const 4139
      i32.const 2
      call $mkdir
      local.get $o
      i32.const 4142
      i32.const 1
      call $mkdir
      local.get $o
      i32.const 4144
      i32.const 13
      call $mkdir
      local.get $o
      i32.const 1
      i32.const 4158
      i32.const 3
      i32.const 1
      i32.const 3
      call $open
      drop
      local.get $o
      i32.const 4162
      i32.const 5
      call $mkdir
      i32.const 66
      call $section
      local.get $o
      i32.const 4168
      i32.const 1
      i32.const 4170
      i32.const 3
      call $symlink
      local.get $o
      i32.const 4174
      i32.const 1
      i32.const 4170
      i32.const 3
      call $symlink
      local.get $o
      i32.const 4124
      i32.const 4
      i32.const 4176
      i32.const 3
      call $symlink
      local.get $o
      i32.const 4180
      i32.const 13
      i32.const 4194
      i32.const 3
      call $symlink
      local.get $o
      i32.const 4168
      i32.const 1
      i32.const 4198
      i32.const 4
      call $symlink
      local.get $o
      i32.const 4129
      i32.const 0
      i32.const 4203
      i32.const 3
      call $symlink
      local.get $o
      i32.const 4170
      i32.const 3
      call $readlink
      local.get $o
      i32.const 4194
      i32.const 3
      call $readlink
      local.get $o
      i32.const 4158
      i32.const 3
      call $readlink
      local.get $o
      i32.const 4207
      i32.const 9
      call $readlink
      local.get $o
      i32.const 4217
      i32.const 4
      call $readlink
      local.get $o
      i32.const 4222
      i32.const 13
      call $readlink
      local.get $o
      i32.const 4236
      i32.const 11
      call $readlink
      local.get $o
      i32.const 1
      i32.const 4194
      i32.const 3
      i32.const 0
      i32.const 1
      call $open
      drop
      local.get $o
      i32.const 0
      i32.const 4170
      i32.const 3
      call $look
      local.get $o
      i32.const 1
      i32.const 4170
      i32.const 3
      call $look
      i32.const 67
      call $section
      local.get $o
      i32.const 0
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4248
      i32.const 6
      call $link
      local.get $o
      i32.const 0
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4248
      i32.const 6
      call $link
      local.get $o
      i32.const 0
      i32.const 4096
      i32.const 1
      local.get $o
      i32.const 4255
      i32.const 2
      call $link
      local.get $o
      i32.const 1
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4258
      i32.const 4
      call $link
      local.get $o
      i32.const 0
      i32.const 4207
      i32.const 9
      local.get $o
      i32.const 4263
      i32.const 4
      call $link
      local.get $o
      i32.const 0
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4268
      i32.const 5
      call $link
      local.get $o
      i32.const 0
      i32.const 4274
      i32.const 4
      local.get $o
      i32.const 4279
      i32.const 4
      call $link
      local.get $o
      i32.const 0
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4284
      i32.const 5
      call $link
      local.get $o
      i32.const 0
      i32.const 4248
      i32.const 6
      call $look
      i32.const 68
      call $section
      local.get $o
      i32.const 4248
      i32.const 6
      local.get $o
      i32.const 4290
      i32.const 7
      call $rename
      local.get $o
      i32.const 4248
      i32.const 6
      local.get $o
      i32.const 4298
      i32.const 3
      call $rename
      local.get $o
      i32.const 4302
      i32.const 8
      local.get $o
      i32.const 4311
      i32.const 3
      call $rename
      local.get $o
      i32.const 4290
      i32.const 7
      local.get $o
      i32.const 4315
      i32.const 4
      call $rename
      local.get $o
      i32.const 4320
      i32.const 4
      local.get $o
      i32.const 4325
      i32.const 3
      call $rename
      local.get $o
      i32.const 4255
      i32.const 2
      local.get $o
      i32.const 4329
      i32.const 9
      call $rename
      local.get $o
      i32.const 4096
      i32.const 1
      local.get $o
      i32.const 4158
      i32.const 3
      call $rename
      local.get $o
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4255
      i32.const 2
      call $rename
      local.get $o
      i32.const 4255
      i32.const 2
      local.get $o
      i32.const 4158
      i32.const 3
      call $rename
      local.get $o
      i32.const 4158
      i32.const 3
      local.get $o
      i32.const 4339
      i32.const 4
      call $rename
      local.get $o
      i32.const 4339
      i32.const 4
      local.get $o
      i32.const 4298
      i32.const 3
      call $rename
      local.get $o
      i32.const 4142
      i32.const 1
      local.get $o
      i32.const 4298
      i32.const 3
      call $rename
      i32.const 69
      call $section
      local.get $o
      i32.const 4255
      i32.const 2
      call $unlink
      local.get $o
      i32.const 4207
      i32.const 9
      call $unlink
      local.get $o
      i32.const 4274
      i32.const 4
      call $unlink
      local.get $o
      i32.const 4170
      i32.const 3
      call $unlink
      local.get $o
      i32.const 4194
      i32.const 3
      call $unlink
      local.get $o
      i32.const 4139
      i32.const 2
      call $unlink
      local.get $o
      i32.const 4096
      i32.const 1
      call $rmdir
      local.get $o
      i32.const 4158
      i32.const 3
      call $rmdir
      local.get $o
      i32.const 4274
      i32.const 4
      call $rmdir
      local.get $o
      i32.const 4207
      i32.const 9
      call $rmdir
      local.get $o
      i32.const 4142
      i32.const 1
      call $rmdir
      local.get $o
      i32.const 4134
      i32.const 4
      call $rmdir
      local.get $o
      i32.const 4344
      i32.const 4
      call $rmdir
      local.get $o
      i32.const 4349
      i32.const 5
      i32.const 4355
      i32.const 7
      call $symlink
      local.get $o
      i32.const 4363
      i32.const 8
      call $rmdir
      local.get $o
      i32.const 4355
      i32.const 7
      call $rmdir
      local.get $o
      i32.const 4372
      i32.const 4
      call $rmdir
      local.get $o
      i32.const 0
      i32.const 4255
      i32.const 2
      call $look
    )
    (func $files (;99;) (type 19)
      (local $o i32) (local $f i32) (local $r i32) (local $d i32)
      global.get $out
      local.set $o
      i32.const 70
      call $section
      local.get $o
      i32.const 1
      i32.const 4377
      i32.const 3
      i32.const 1
      i32.const 3
      call $open
      local.set $f
      local.get $o
      i32.const 1
      i32.const 4096
      i32.const 1
      i32.const 2
      i32.const 33
      call $open
      local.set $d
      local.get $f
      i32.const 4381
      i32.const 5
      i64.const 0
      call $pwrite
      local.get $f
      i32.const 4387
      i32.const 2
      i64.const 2
      call $pwrite
      local.get $f
      i64.const 100
      i64.const 0
      call $pread
      local.get $f
      i64.const 100
      i64.const 5
      call $pread
      local.get $f
      i64.const 0
      i64.const 0
      call $pread
      local.get $f
      i64.const 2
      i64.const 1
      call $pread
      local.get $d
      i64.const 2
      i64.const 0
      call $pread
      local.get $d
      i32.const 4390
      i32.const 2
      i64.const 0
      call $pwrite
      local.get $f
      call $type
      local.get $d
      call $type
      i32.const 71
      call $section
      local.get $f
      i64.const 2
      call $resize
      local.get $f
      i64.const 100
      i64.const 0
      call $pread
      local.get $f
      i64.const 6
      call $resize
      local.get $f
      i64.const 100
      i64.const 0
      call $pread
      local.get $d
      i64.const 0
      call $resize
      local.get $f
      call $flush-file
      local.get $d
      call $flush-file
      local.get $f
      i32.const 0
      call $hint
      local.get $f
      i32.const 1
      call $hint
      local.get $f
      i32.const 2
      call $hint
      local.get $f
      i32.const 3
      call $hint
      local.get $f
      i32.const 4
      call $hint
      local.get $f
      i32.const 5
      call $hint
      local.get $d
      i32.const 0
      call $hint
      i32.const 72
      call $section
      local.get $f
      i32.const 1
      i64.const 0
      call $touch
      local.get $f
      i32.const 2
      i64.const 1000
      call $touch
      local.get $f
      i32.const 2
      i64.const -1
      call $touch
      local.get $d
      i32.const 1
      i64.const 0
      call $touch
      local.get $o
      i32.const 1
      i32.const 4377
      i32.const 3
      i32.const 2
      i64.const 1000
      call $touch-at
      local.get $o
      i32.const 0
      i32.const 4377
      i32.const 3
      i32.const 0
      i64.const 0
      call $touch-at
      local.get $o
      i32.const 1
      i32.const 4207
      i32.const 9
      i32.const 1
      i64.const 0
      call $touch-at
      local.get $o
      i32.const 1
      i32.const 4393
      i32.const 4
      i32.const 1
      i64.const 0
      call $touch-at
      local.get $o
      i32.const 0
      i32.const 4339
      i32.const 4
      i32.const 1
      i64.const 0
      call $touch-at
      local.get $o
      i32.const 1
      i32.const 4236
      i32.const 11
      i32.const 1
      i64.const 0
      call $touch-at
      local.get $o
      i32.const 0
      i32.const 4236
      i32.const 11
      i32.const 2
      i64.const 1000
      call $touch-at
      local.get $o
      i32.const 1
      i32.const 4377
      i32.const 3
      i32.const 2
      i64.const -1
      call $touch-at
      i32.const 73
      call $section
      local.get $o
      i32.const 1
      i32.const 4377
      i32.const 3
      i32.const 0
      i32.const 1
      call $open
      local.set $r
      local.get $r
      i32.const 4390
      i32.const 2
      i64.const 0
      call $pwrite
      local.get $r
      i64.const 0
      call $resize
      i32.const 48
      local.get $f
      local.get $r
      call $same
      i32.add
      call $put
      i32.const 48
      local.get $f
      local.get $d
      call $same
      i32.add
      call $put
      i32.const 48
      local.get $d
      local.get $d
      call $same
      i32.add
      call $put
      local.get $r
      i64.const 100
      i64.const 0
      call $pread
    )
    (func $streams (;100;) (type 19)
      (local $o i32) (local $f i32) (local $c i32) (local $s i32) (local $t i32)
      global.get $out
      local.set $o
      local.get $o
      i32.const 1
      i32.const 4398
      i32.const 8
      i32.const 1
      i32.const 3
      call $open
      local.set $f
      i32.const 74
      call $section
      local.get $f
      i64.const 0
      call $writing
      local.set $t
      local.get $t
      i32.const 4407
      i32.const 10
      call $give-flushed
      local.get $t
      call $permit
      local.get $t
      i64.const 3
      call $blank
      local.get $t
      call $permit
      local.get $t
      i32.const 4129
      i32.const 0
      call $give
      local.get $t
      call $wait-output
      local.get $t
      i64.const 2
      call $blank-flushed
      local.get $t
      i32.const 4418
      i32.const 2
      call $give
      local.get $t
      call $push
      local.get $t
      call $permit
      local.get $t
      call $drop-output
      local.get $f
      i64.const 100
      i64.const 0
      call $pread
      i32.const 75
      call $section
      local.get $f
      i64.const 0
      call $reading
      local.set $s
      local.get $s
      i64.const 0
      call $take
      local.get $s
      i64.const 3
      call $take-waiting
      local.get $s
      i64.const 2
      call $pass
      local.get $s
      call $wait-input
      local.get $s
      i64.const 2
      call $pass
      local.get $s
      i64.const 1
      call $pass-waiting
      local.get $s
      i64.const 0
      call $take-waiting
      local.get $s
      i64.const 2
      call $take
      local.get $s
      call $wait-input
      local.get $s
      i64.const 1
      call $take
      local.get $s
      i64.const 100
      call $take
      local.get $s
      i64.const 100
      call $take-waiting
      local.get $s
      i64.const 100
      call $take-waiting
      local.get $s
      i64.const 1
      call $take-waiting
      local.get $s
      i64.const 1
      call $pass-waiting
      local.get $s
      i64.const 1
      call $pass
      local.get $s
      i64.const 1
      call $take
      local.get $s
      call $drop-input
      local.get $f
      i64.const 4
      call $reading
      local.set $s
      local.get $s
      call $wait-input
      local.get $s
      i64.const 100
      call $take
      local.get $s
      call $drop-input
      i32.const 76
      call $section
      local.get $o
      i32.const 1
      i32.const 4421
      i32.const 6
      i32.const 1
      i32.const 3
      call $open
      local.set $c
      local.get $f
      i64.const 0
      call $reading
      local.set $s
      local.get $c
      i64.const 0
      call $writing
      local.set $t
      local.get $t
      local.get $s
      i64.const 4
      call $move
      local.get $s
      call $wait-input
      local.get $t
      local.get $s
      i64.const 4
      call $move
      local.get $t
      local.get $s
      i64.const 4
      call $move
      local.get $t
      call $wait-output
      local.get $t
      local.get $s
      i64.const 0
      call $move-waiting
      local.get $t
      local.get $s
      i64.const 7
      call $move-waiting
      local.get $t
      local.get $s
      i64.const 100
      call $move-waiting
      local.get $t
      local.get $s
      i64.const 100
      call $move-waiting
      local.get $t
      local.get $s
      i64.const 100
      call $move-waiting
      local.get $t
      local.get $s
      i64.const 1
      call $move
      local.get $s
      call $drop-input
      local.get $t
      call $drop-output
      local.get $c
      i64.const 100
      i64.const 0
      call $pread
      local.get $c
      call $appending
      local.set $t
      local.get $t
      i32.const 4428
      i32.const 2
      call $give-flushed
      local.get $t
      call $drop-output
      local.get $c
      i64.const 100
      i64.const 0
      call $pread
      i32.const 77
      call $section
      local.get $o
      i32.const 1
      i32.const 4421
      i32.const 6
      i32.const 0
      i32.const 1
      call $open
      local.set $c
      local.get $c
      i64.const 0
      call $writing
      local.set $t
      local.get $t
      i32.const 4431
      i32.const 1
      call $give-flushed
      local.get $t
      i32.const 4431
      i32.const 1
      call $give-flushed
      local.get $t
      call $permit
      local.get $t
      call $push
      local.get $t
      call $drop-output
      local.get $c
      i64.const 0
      call $writing
      local.set $t
      local.get $t
      i32.const 4431
      i32.const 1
      call $give
      local.get $t
      call $wait-output
      local.get $t
      call $permit
      local.get $t
      call $permit
      local.get $t
      call $drop-output
      local.get $c
      i64.const 0
      call $writing
      local.set $t
      local.get $t
      i32.const 4431
      i32.const 1
      call $give
      local.get $t
      call $push
      local.get $t
      call $drop-output
    )
    (func (;101;) (type 20) (result i32)
      call $preopened
      call $names
      call $files
      call $streams
      call $answer
    )
    (func (;102;) (type 20) (result i32)
      (local $i i32) (local $o i32) (local $f i32)
      call $preopened
      global.get $in
      local.set $i
      global.get $out
      local.set $o
      i32.const 78
      call $section
      local.get $i
      i32.const 4433
      i32.const 1
      call $mkdir
      local.get $i
      i32.const 4435
      i32.const 3
      call $rmdir
      local.get $i
      i32.const 4439
      i32.const 10
      call $unlink
      local.get $i
      i32.const 4439
      i32.const 10
      local.get $i
      i32.const 4433
      i32.const 1
      call $rename
      local.get $i
      i32.const 4439
      i32.const 10
      local.get $o
      i32.const 4433
      i32.const 1
      call $rename
      local.get $o
      i32.const 4433
      i32.const 1
      local.get $i
      i32.const 4433
      i32.const 1
      call $rename
      local.get $i
      i32.const 0
      i32.const 4439
      i32.const 10
      local.get $o
      i32.const 4433
      i32.const 1
      call $link
      local.get $o
      i32.const 0
      i32.const 4433
      i32.const 1
      local.get $i
      i32.const 4433
      i32.const 1
      call $link
      local.get $i
      i32.const 4439
      i32.const 10
      i32.const 4433
      i32.const 1
      call $symlink
      local.get $i
      i32.const 1
      i32.const 4439
      i32.const 10
      i32.const 1
      i64.const 0
      call $touch-at
      local.get $i
      i32.const 4450
      i32.const 11
      call $readlink
      i32.const 79
      call $section
      local.get $i
      i32.const 1
      i32.const 4433
      i32.const 1
      i32.const 1
      i32.const 3
      call $open
      drop
      local.get $i
      i32.const 1
      i32.const 4439
      i32.const 10
      i32.const 8
      i32.const 1
      call $open
      drop
      local.get $i
      i32.const 1
      i32.const 4439
      i32.const 10
      i32.const 0
      i32.const 3
      call $open
      drop
      local.get $i
      i32.const 1
      i32.const 4439
      i32.const 10
      i32.const 0
      i32.const 1
      call $open
      local.set $f
      local.get $f
      i64.const 0
      call $resize
      local.get $f
      i32.const 4390
      i32.const 2
      i64.const 0
      call $pwrite
      local.get $f
      i32.const 1
      i64.const 0
      call $touch
      local.get $f
      i64.const 0
      call $writing
      drop
      local.get $f
      call $appending
      drop
      local.get $i
      i32.const 1
      i64.const 0
      call $touch
      local.get $f
      call $flush-file
      local.get $f
      i64.const 5
      i64.const 0
      call $pread
      call $answer
    )
    (func (;103;) (type 14) (param $which i32) (result i32)
      (local $f i32) (local $t i32)
      call $preopened
      global.get $out
      i32.const 1
      i32.const 4462
      i32.const 4
      i32.const 1
      i32.const 3
      call $open
      local.set $f
      local.get $f
      i64.const 0
      call $writing
      local.set $t
      local.get $which
      i32.const 0
      i32.eq
      if ;; label = @1
        global.get $R
        i32.const 0
        global.get $E
        call $poll
      end
      local.get $which
      i32.const 1
      i32.eq
      if ;; label = @1
        local.get $t
        i32.const 131072
        i32.const 4097
        call $give-flushed
      end
      local.get $which
      i32.const 2
      i32.eq
      if ;; label = @1
        local.get $t
        i64.const 65537
        call $blank
      end
      local.get $which
      i32.const 3
      i32.eq
      if ;; label = @1
        local.get $t
        i64.const 4097
        call $blank-flushed
      end
      local.get $which
      i32.const 4
      i32.eq
      if ;; label = @1
        local.get $t
        i32.const 4467
        i32.const 1
        call $give
        local.get $t
        i32.const 4469
        i32.const 1
        call $give
      end
      call $answer
    )
    (data (;0;) (i32.const 4096) "d")
    (data (;1;) (i32.const 4098) "d/e//")
    (data (;2;) (i32.const 4104) "missing/x")
    (data (;3;) (i32.const 4114) "../escape")
    (data (;4;) (i32.const 4124) "/abs")
    (data (;5;) (i32.const 4129) "")
    (data (;6;) (i32.const 4130) "d/.")
    (data (;7;) (i32.const 4134) "d/..")
    (data (;8;) (i32.const 4139) "..")
    (data (;9;) (i32.const 4142) ".")
    (data (;10;) (i32.const 4144) "link-escape/x")
    (data (;11;) (i32.const 4158) "d/g")
    (data (;12;) (i32.const 4162) "d/g/x")
    (data (;13;) (i32.const 4168) "g")
    (data (;14;) (i32.const 4170) "d/s")
    (data (;15;) (i32.const 4174) "x")
    (data (;16;) (i32.const 4176) "d/t")
    (data (;17;) (i32.const 4180) "../../outside")
    (data (;18;) (i32.const 4194) "d/u")
    (data (;19;) (i32.const 4198) "../s")
    (data (;20;) (i32.const 4203) "d/v")
    (data (;21;) (i32.const 4207) "d/missing")
    (data (;22;) (i32.const 4217) "d/s/")
    (data (;23;) (i32.const 4222) "link-absolute")
    (data (;24;) (i32.const 4236) "link-escape")
    (data (;25;) (i32.const 4248) "d/hard")
    (data (;26;) (i32.const 4255) "d2")
    (data (;27;) (i32.const 4258) "d/h2")
    (data (;28;) (i32.const 4263) "d/h3")
    (data (;29;) (i32.const 4268) "d/h4/")
    (data (;30;) (i32.const 4274) "d/g/")
    (data (;31;) (i32.const 4279) "d/h5")
    (data (;32;) (i32.const 4284) "../h6")
    (data (;33;) (i32.const 4290) "d/moved")
    (data (;34;) (i32.const 4298) "d/x")
    (data (;35;) (i32.const 4302) "d/moved/")
    (data (;36;) (i32.const 4311) "d/y")
    (data (;37;) (i32.const 4315) "d/y/")
    (data (;38;) (i32.const 4320) "d/e/")
    (data (;39;) (i32.const 4325) "d2/")
    (data (;40;) (i32.const 4329) "d2/inside")
    (data (;41;) (i32.const 4339) "../x")
    (data (;42;) (i32.const 4344) "../d")
    (data (;43;) (i32.const 4349) "../d2")
    (data (;44;) (i32.const 4355) "d/to-d2")
    (data (;45;) (i32.const 4363) "d/to-d2/")
    (data (;46;) (i32.const 4372) "d2//")
    (data (;47;) (i32.const 4377) "d/f")
    (data (;48;) (i32.const 4381) "hello")
    (data (;49;) (i32.const 4387) "XY")
    (data (;50;) (i32.const 4390) "no")
    (data (;51;) (i32.const 4393) "d/f/")
    (data (;52;) (i32.const 4398) "d/stream")
    (data (;53;) (i32.const 4407) "abcdefghij")
    (data (;54;) (i32.const 4418) "kl")
    (data (;55;) (i32.const 4421) "d/copy")
    (data (;56;) (i32.const 4428) "!!")
    (data (;57;) (i32.const 4431) "z")
    (data (;58;) (i32.const 4433) "n")
    (data (;59;) (i32.const 4435) "sub")
    (data (;60;) (i32.const 4439) "schema.txt")
    (data (;61;) (i32.const 4450) "link-inside")
    (data (;62;) (i32.const 4462) "trap")
    (data (;63;) (i32.const 4467) "a")
    (data (;64;) (i32.const 4469) "b")
    (@producers
      (processed-by "wit-component" "0.245.1")
    )
  )
  (core module $wit-component-shim-module (;1;)
    (type (;0;) (func (param i32)))
    (type (;1;) (func (param i32 i32 i32 i32 i32 i32 i32)))
    (type (;2;) (func (param i32 i32 i32 i32)))
    (type (;3;) (func (param i32 i32 i32 i32 i32 i32 i32)))
    (type (;4;) (func (param i32 i32 i32 i32 i32 i32 i32 i32)))
    (type (;5;) (func (param i32 i32 i32 i32 i32 i32)))
    (type (;6;) (func (param i32 i32 i32 i32 i32)))
    (type (;7;) (func (param i32 i32 i32 i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;8;) (func (param i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;9;) (func (param i32 i32)))
    (type (;10;) (func (param i32 i64 i32)))
    (type (;11;) (func (param i32 i64 i64 i32 i32)))
    (type (;12;) (func (param i32 i64 i64 i32)))
    (type (;13;) (func (param i32 i32 i32 i64 i32)))
    (type (;14;) (func (param i32 i32 i32)))
    (type (;15;) (func (param i32 i32 i64 i32)))
    (table (;0;) 38 38 funcref)
    (export "0" (func 0))
    (export "1" (func 1))
    (export "2" (func 2))
    (export "3" (func 3))
    (export "4" (func 4))
    (export "5" (func 5))
    (export "6" (func 6))
    (export "7" (func 7))
    (export "8" (func 8))
    (export "9" (func 9))
    (export "10" (func 10))
    (export "11" (func 11))
    (export "12" (func 12))
    (export "13" (func 13))
    (export "14" (func 14))
    (export "15" (func 15))
    (export "16" (func 16))
    (export "17" (func 17))
    (export "18" (func 18))
    (export "19" (func 19))
    (export "20" (func 20))
    (export "21" (func 21))
    (export "22" (func 22))
    (export "23" (func 23))
    (export "24" (func 24))
    (export "25" (func 25))
    (export "26" (func 26))
    (export "27" (func 27))
    (export "28" (func 28))
    (export "29" (func 29))
    (export "30" (func 30))
    (export "31" (func 31))
    (export "32" (func 32))
    (export "33" (func 33))
    (export "34" (func 34))
    (export "35" (func 35))
    (export "36" (func 36))
    (export "37" (func 37))
    (export "$imports" (table 0))
    (func (;0;) (type 0) (param i32)
      local.get 0
      i32.const 0
      call_indirect (type 0)
    )
    (func (;1;) (type 1) (param i32 i32 i32 i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      i32.const 1
      call_indirect (type 1)
    )
    (func (;2;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 2
      call_indirect (type 2)
    )
    (func (;3;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 3
      call_indirect (type 2)
    )
    (func (;4;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 4
      call_indirect (type 2)
    )
    (func (;5;) (type 3) (param i32 i32 i32 i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      i32.const 5
      call_indirect (type 3)
    )
    (func (;6;) (type 4) (param i32 i32 i32 i32 i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      local.get 7
      i32.const 6
      call_indirect (type 4)
    )
    (func (;7;) (type 5) (param i32 i32 i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      i32.const 7
      call_indirect (type 5)
    )
    (func (;8;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 8
      call_indirect (type 2)
    )
    (func (;9;) (type 6) (param i32 i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      i32.const 9
      call_indirect (type 6)
    )
    (func (;10;) (type 7) (param i32 i32 i32 i32 i32 i64 i32 i32 i64 i32 i32)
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
      i32.const 10
      call_indirect (type 7)
    )
    (func (;11;) (type 8) (param i32 i32 i64 i32 i32 i64 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      local.get 5
      local.get 6
      local.get 7
      i32.const 11
      call_indirect (type 8)
    )
    (func (;12;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 12
      call_indirect (type 9)
    )
    (func (;13;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 13
      call_indirect (type 10)
    )
    (func (;14;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 14
      call_indirect (type 9)
    )
    (func (;15;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 15
      call_indirect (type 9)
    )
    (func (;16;) (type 11) (param i32 i64 i64 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      i32.const 16
      call_indirect (type 11)
    )
    (func (;17;) (type 12) (param i32 i64 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 17
      call_indirect (type 12)
    )
    (func (;18;) (type 13) (param i32 i32 i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      local.get 4
      i32.const 18
      call_indirect (type 13)
    )
    (func (;19;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 19
      call_indirect (type 10)
    )
    (func (;20;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 20
      call_indirect (type 10)
    )
    (func (;21;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 21
      call_indirect (type 9)
    )
    (func (;22;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 22
      call_indirect (type 9)
    )
    (func (;23;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 23
      call_indirect (type 9)
    )
    (func (;24;) (type 14) (param i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 24
      call_indirect (type 14)
    )
    (func (;25;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 25
      call_indirect (type 10)
    )
    (func (;26;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 26
      call_indirect (type 10)
    )
    (func (;27;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 27
      call_indirect (type 10)
    )
    (func (;28;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 28
      call_indirect (type 10)
    )
    (func (;29;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 29
      call_indirect (type 9)
    )
    (func (;30;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 30
      call_indirect (type 2)
    )
    (func (;31;) (type 2) (param i32 i32 i32 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 31
      call_indirect (type 2)
    )
    (func (;32;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 32
      call_indirect (type 9)
    )
    (func (;33;) (type 9) (param i32 i32)
      local.get 0
      local.get 1
      i32.const 33
      call_indirect (type 9)
    )
    (func (;34;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 34
      call_indirect (type 10)
    )
    (func (;35;) (type 10) (param i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      i32.const 35
      call_indirect (type 10)
    )
    (func (;36;) (type 15) (param i32 i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 36
      call_indirect (type 15)
    )
    (func (;37;) (type 15) (param i32 i32 i64 i32)
      local.get 0
      local.get 1
      local.get 2
      local.get 3
      i32.const 37
      call_indirect (type 15)
    )
    (@producers
      (processed-by "wit-component" "0.245.1")
    )
  )
  (core module $wit-component-fixup (;2;)
    (type (;0;) (func (param i32)))
    (type (;1;) (func (param i32 i32 i32 i32 i32 i32 i32)))
    (type (;2;) (func (param i32 i32 i32 i32)))
    (type (;3;) (func (param i32 i32 i32 i32 i32 i32 i32)))
    (type (;4;) (func (param i32 i32 i32 i32 i32 i32 i32 i32)))
    (type (;5;) (func (param i32 i32 i32 i32 i32 i32)))
    (type (;6;) (func (param i32 i32 i32 i32 i32)))
    (type (;7;) (func (param i32 i32 i32 i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;8;) (func (param i32 i32 i64 i32 i32 i64 i32 i32)))
    (type (;9;) (func (param i32 i32)))
    (type (;10;) (func (param i32 i64 i32)))
    (type (;11;) (func (param i32 i64 i64 i32 i32)))
    (type (;12;) (func (param i32 i64 i64 i32)))
    (type (;13;) (func (param i32 i32 i32 i64 i32)))
    (type (;14;) (func (param i32 i32 i32)))
    (type (;15;) (func (param i32 i32 i64 i32)))
    (import "" "0" (func (;0;) (type 0)))
    (import "" "1" (func (;1;) (type 1)))
    (import "" "2" (func (;2;) (type 2)))
    (import "" "3" (func (;3;) (type 2)))
    (import "" "4" (func (;4;) (type 2)))
    (import "" "5" (func (;5;) (type 3)))
    (import "" "6" (func (;6;) (type 4)))
    (import "" "7" (func (;7;) (type 5)))
    (import "" "8" (func (;8;) (type 2)))
    (import "" "9" (func (;9;) (type 6)))
    (import "" "10" (func (;10;) (type 7)))
    (import "" "11" (func (;11;) (type 8)))
    (import "" "12" (func (;12;) (type 9)))
    (import "" "13" (func (;13;) (type 10)))
    (import "" "14" (func (;14;) (type 9)))
    (import "" "15" (func (;15;) (type 9)))
    (import "" "16" (func (;16;) (type 11)))
    (import "" "17" (func (;17;) (type 12)))
    (import "" "18" (func (;18;) (type 13)))
    (import "" "19" (func (;19;) (type 10)))
    (import "" "20" (func (;20;) (type 10)))
    (import "" "21" (func (;21;) (type 9)))
    (import "" "22" (func (;22;) (type 9)))
    (import "" "23" (func (;23;) (type 9)))
    (import "" "24" (func (;24;) (type 14)))
    (import "" "25" (func (;25;) (type 10)))
    (import "" "26" (func (;26;) (type 10)))
    (import "" "27" (func (;27;) (type 10)))
    (import "" "28" (func (;28;) (type 10)))
    (import "" "29" (func (;29;) (type 9)))
    (import "" "30" (func (;30;) (type 2)))
    (import "" "31" (func (;31;) (type 2)))
    (import "" "32" (func (;32;) (type 9)))
    (import "" "33" (func (;33;) (type 9)))
    (import "" "34" (func (;34;) (type 10)))
    (import "" "35" (func (;35;) (type 10)))
    (import "" "36" (func (;36;) (type 15)))
    (import "" "37" (func (;37;) (type 15)))
    (import "" "$imports" (table (;0;) 38 38 funcref))
    (elem (;0;) (i32.const 0) func 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37)
    (@producers
      (processed-by "wit-component" "0.245.1")
    )
  )
  (core instance $wit-component-shim-instance (;0;) (instantiate $wit-component-shim-module))
  (alias core export $wit-component-shim-instance "0" (core func $indirect-wasi:filesystem/preopens@0.2.12-get-directories (;0;)))
  (core instance $wasi:filesystem/preopens@0.2.12 (;1;)
    (export "get-directories" (func $indirect-wasi:filesystem/preopens@0.2.12-get-directories))
  )
  (alias core export $wit-component-shim-instance "1" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.open-at" (;1;)))
  (alias core export $wit-component-shim-instance "2" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.create-directory-at" (;2;)))
  (alias core export $wit-component-shim-instance "3" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.remove-directory-at" (;3;)))
  (alias core export $wit-component-shim-instance "4" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.unlink-file-at" (;4;)))
  (alias core export $wit-component-shim-instance "5" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.rename-at" (;5;)))
  (alias core export $wit-component-shim-instance "6" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.link-at" (;6;)))
  (alias core export $wit-component-shim-instance "7" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.symlink-at" (;7;)))
  (alias core export $wit-component-shim-instance "8" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.readlink-at" (;8;)))
  (alias core export $wit-component-shim-instance "9" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.stat-at" (;9;)))
  (alias core export $wit-component-shim-instance "10" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times-at" (;10;)))
  (alias core export $wit-component-shim-instance "11" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times" (;11;)))
  (alias core export $wit-component-shim-instance "12" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.get-type" (;12;)))
  (alias core export $wit-component-shim-instance "13" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-size" (;13;)))
  (alias core export $wit-component-shim-instance "14" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync" (;14;)))
  (alias core export $wit-component-shim-instance "15" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync-data" (;15;)))
  (alias core export $wit-component-shim-instance "16" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.advise" (;16;)))
  (alias core export $wit-component-shim-instance "17" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read" (;17;)))
  (alias core export $wit-component-shim-instance "18" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write" (;18;)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.is-same-object" (func $"[method]descriptor.is-same-object" (;0;)))
  (core func $"[method]descriptor.is-same-object" (;19;) (canon lower (func $"[method]descriptor.is-same-object")))
  (alias core export $wit-component-shim-instance "19" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read-via-stream" (;20;)))
  (alias core export $wit-component-shim-instance "20" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write-via-stream" (;21;)))
  (alias core export $wit-component-shim-instance "21" (core func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.append-via-stream" (;22;)))
  (alias core export $wit-component-shim-instance "22" (core func $indirect-wasi:filesystem/types@0.2.12-filesystem-error-code (;23;)))
  (core instance $wasi:filesystem/types@0.2.12 (;2;)
    (export "[method]descriptor.open-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.open-at"))
    (export "[method]descriptor.create-directory-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.create-directory-at"))
    (export "[method]descriptor.remove-directory-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.remove-directory-at"))
    (export "[method]descriptor.unlink-file-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.unlink-file-at"))
    (export "[method]descriptor.rename-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.rename-at"))
    (export "[method]descriptor.link-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.link-at"))
    (export "[method]descriptor.symlink-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.symlink-at"))
    (export "[method]descriptor.readlink-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.readlink-at"))
    (export "[method]descriptor.stat-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.stat-at"))
    (export "[method]descriptor.set-times-at" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times-at"))
    (export "[method]descriptor.set-times" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times"))
    (export "[method]descriptor.get-type" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.get-type"))
    (export "[method]descriptor.set-size" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-size"))
    (export "[method]descriptor.sync" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync"))
    (export "[method]descriptor.sync-data" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync-data"))
    (export "[method]descriptor.advise" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.advise"))
    (export "[method]descriptor.read" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read"))
    (export "[method]descriptor.write" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write"))
    (export "[method]descriptor.is-same-object" (func $"[method]descriptor.is-same-object"))
    (export "[method]descriptor.read-via-stream" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read-via-stream"))
    (export "[method]descriptor.write-via-stream" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write-via-stream"))
    (export "[method]descriptor.append-via-stream" (func $"indirect-wasi:filesystem/types@0.2.12-[method]descriptor.append-via-stream"))
    (export "filesystem-error-code" (func $indirect-wasi:filesystem/types@0.2.12-filesystem-error-code))
  )
  (alias core export $wit-component-shim-instance "23" (core func $"indirect-wasi:io/error@0.2.12-[method]error.to-debug-string" (;24;)))
  (alias export $wasi:io/error@0.2.12 "error" (type $"#type13 error" (@name "error") (;13;)))
  (core func $resource.drop (;25;) (canon resource.drop $"#type13 error"))
  (core instance $wasi:io/error@0.2.12 (;3;)
    (export "[method]error.to-debug-string" (func $"indirect-wasi:io/error@0.2.12-[method]error.to-debug-string"))
    (export "[resource-drop]error" (func $resource.drop))
  )
  (alias export $wasi:io/poll@0.2.12 "[method]pollable.ready" (func $"[method]pollable.ready" (;1;)))
  (core func $"[method]pollable.ready" (;26;) (canon lower (func $"[method]pollable.ready")))
  (alias export $wasi:io/poll@0.2.12 "[method]pollable.block" (func $"[method]pollable.block" (;2;)))
  (core func $"[method]pollable.block" (;27;) (canon lower (func $"[method]pollable.block")))
  (alias core export $wit-component-shim-instance "24" (core func $indirect-wasi:io/poll@0.2.12-poll (;28;)))
  (alias export $wasi:io/poll@0.2.12 "pollable" (type $"#type14 pollable" (@name "pollable") (;14;)))
  (core func $"#core-func29 resource.drop" (@name "resource.drop") (;29;) (canon resource.drop $"#type14 pollable"))
  (core instance $wasi:io/poll@0.2.12 (;4;)
    (export "[method]pollable.ready" (func $"[method]pollable.ready"))
    (export "[method]pollable.block" (func $"[method]pollable.block"))
    (export "poll" (func $indirect-wasi:io/poll@0.2.12-poll))
    (export "[resource-drop]pollable" (func $"#core-func29 resource.drop"))
  )
  (alias core export $wit-component-shim-instance "25" (core func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.read" (;30;)))
  (alias core export $wit-component-shim-instance "26" (core func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-read" (;31;)))
  (alias core export $wit-component-shim-instance "27" (core func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.skip" (;32;)))
  (alias core export $wit-component-shim-instance "28" (core func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-skip" (;33;)))
  (alias export $wasi:io/streams@0.2.12 "[method]input-stream.subscribe" (func $"[method]input-stream.subscribe" (;3;)))
  (core func $"[method]input-stream.subscribe" (;34;) (canon lower (func $"[method]input-stream.subscribe")))
  (alias export $wasi:io/streams@0.2.12 "input-stream" (type $"#type15 input-stream" (@name "input-stream") (;15;)))
  (core func $"#core-func35 resource.drop" (@name "resource.drop") (;35;) (canon resource.drop $"#type15 input-stream"))
  (alias core export $wit-component-shim-instance "29" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.check-write" (;36;)))
  (alias core export $wit-component-shim-instance "30" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.write" (;37;)))
  (alias core export $wit-component-shim-instance "31" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-and-flush" (;38;)))
  (alias core export $wit-component-shim-instance "32" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.flush" (;39;)))
  (alias core export $wit-component-shim-instance "33" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-flush" (;40;)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.subscribe" (func $"[method]output-stream.subscribe" (;4;)))
  (core func $"[method]output-stream.subscribe" (;41;) (canon lower (func $"[method]output-stream.subscribe")))
  (alias core export $wit-component-shim-instance "34" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.write-zeroes" (;42;)))
  (alias core export $wit-component-shim-instance "35" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-zeroes-and-flush" (;43;)))
  (alias core export $wit-component-shim-instance "36" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.splice" (;44;)))
  (alias core export $wit-component-shim-instance "37" (core func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-splice" (;45;)))
  (alias export $wasi:io/streams@0.2.12 "output-stream" (type $"#type16 output-stream" (@name "output-stream") (;16;)))
  (core func $"#core-func46 resource.drop" (@name "resource.drop") (;46;) (canon resource.drop $"#type16 output-stream"))
  (core instance $wasi:io/streams@0.2.12 (;5;)
    (export "[method]input-stream.read" (func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.read"))
    (export "[method]input-stream.blocking-read" (func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-read"))
    (export "[method]input-stream.skip" (func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.skip"))
    (export "[method]input-stream.blocking-skip" (func $"indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-skip"))
    (export "[method]input-stream.subscribe" (func $"[method]input-stream.subscribe"))
    (export "[resource-drop]input-stream" (func $"#core-func35 resource.drop"))
    (export "[method]output-stream.check-write" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.check-write"))
    (export "[method]output-stream.write" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.write"))
    (export "[method]output-stream.blocking-write-and-flush" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-and-flush"))
    (export "[method]output-stream.flush" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.flush"))
    (export "[method]output-stream.blocking-flush" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-flush"))
    (export "[method]output-stream.subscribe" (func $"[method]output-stream.subscribe"))
    (export "[method]output-stream.write-zeroes" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.write-zeroes"))
    (export "[method]output-stream.blocking-write-zeroes-and-flush" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-zeroes-and-flush"))
    (export "[method]output-stream.splice" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.splice"))
    (export "[method]output-stream.blocking-splice" (func $"indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-splice"))
    (export "[resource-drop]output-stream" (func $"#core-func46 resource.drop"))
  )
  (core instance $main (;6;) (instantiate $main
      (with "wasi:filesystem/preopens@0.2.12" (instance $wasi:filesystem/preopens@0.2.12))
      (with "wasi:filesystem/types@0.2.12" (instance $wasi:filesystem/types@0.2.12))
      (with "wasi:io/error@0.2.12" (instance $wasi:io/error@0.2.12))
      (with "wasi:io/poll@0.2.12" (instance $wasi:io/poll@0.2.12))
      (with "wasi:io/streams@0.2.12" (instance $wasi:io/streams@0.2.12))
    )
  )
  (alias core export $main "memory" (core memory $memory (;0;)))
  (alias core export $wit-component-shim-instance "$imports" (core table $"shim table" (;0;)))
  (alias export $wasi:filesystem/preopens@0.2.12 "get-directories" (func $get-directories (;5;)))
  (alias core export $main "cabi_realloc" (core func $realloc (;47;)))
  (core func $"#core-func48 indirect-wasi:filesystem/preopens@0.2.12-get-directories" (@name "indirect-wasi:filesystem/preopens@0.2.12-get-directories") (;48;) (canon lower (func $get-directories) (memory $memory) (realloc $realloc) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.open-at" (func $"[method]descriptor.open-at" (;6;)))
  (core func $"#core-func49 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.open-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.open-at") (;49;) (canon lower (func $"[method]descriptor.open-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.create-directory-at" (func $"[method]descriptor.create-directory-at" (;7;)))
  (core func $"#core-func50 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.create-directory-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.create-directory-at") (;50;) (canon lower (func $"[method]descriptor.create-directory-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.remove-directory-at" (func $"[method]descriptor.remove-directory-at" (;8;)))
  (core func $"#core-func51 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.remove-directory-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.remove-directory-at") (;51;) (canon lower (func $"[method]descriptor.remove-directory-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.unlink-file-at" (func $"[method]descriptor.unlink-file-at" (;9;)))
  (core func $"#core-func52 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.unlink-file-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.unlink-file-at") (;52;) (canon lower (func $"[method]descriptor.unlink-file-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.rename-at" (func $"[method]descriptor.rename-at" (;10;)))
  (core func $"#core-func53 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.rename-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.rename-at") (;53;) (canon lower (func $"[method]descriptor.rename-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.link-at" (func $"[method]descriptor.link-at" (;11;)))
  (core func $"#core-func54 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.link-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.link-at") (;54;) (canon lower (func $"[method]descriptor.link-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.symlink-at" (func $"[method]descriptor.symlink-at" (;12;)))
  (core func $"#core-func55 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.symlink-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.symlink-at") (;55;) (canon lower (func $"[method]descriptor.symlink-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.readlink-at" (func $"[method]descriptor.readlink-at" (;13;)))
  (core func $"#core-func56 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.readlink-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.readlink-at") (;56;) (canon lower (func $"[method]descriptor.readlink-at") (memory $memory) (realloc $realloc) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.stat-at" (func $"[method]descriptor.stat-at" (;14;)))
  (core func $"#core-func57 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.stat-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.stat-at") (;57;) (canon lower (func $"[method]descriptor.stat-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.set-times-at" (func $"[method]descriptor.set-times-at" (;15;)))
  (core func $"#core-func58 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times-at" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times-at") (;58;) (canon lower (func $"[method]descriptor.set-times-at") (memory $memory) string-encoding=utf8))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.set-times" (func $"[method]descriptor.set-times" (;16;)))
  (core func $"#core-func59 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times") (;59;) (canon lower (func $"[method]descriptor.set-times") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.get-type" (func $"[method]descriptor.get-type" (;17;)))
  (core func $"#core-func60 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.get-type" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.get-type") (;60;) (canon lower (func $"[method]descriptor.get-type") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.set-size" (func $"[method]descriptor.set-size" (;18;)))
  (core func $"#core-func61 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-size" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-size") (;61;) (canon lower (func $"[method]descriptor.set-size") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.sync" (func $"[method]descriptor.sync" (;19;)))
  (core func $"#core-func62 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync") (;62;) (canon lower (func $"[method]descriptor.sync") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.sync-data" (func $"[method]descriptor.sync-data" (;20;)))
  (core func $"#core-func63 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync-data" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync-data") (;63;) (canon lower (func $"[method]descriptor.sync-data") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.advise" (func $"[method]descriptor.advise" (;21;)))
  (core func $"#core-func64 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.advise" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.advise") (;64;) (canon lower (func $"[method]descriptor.advise") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.read" (func $"[method]descriptor.read" (;22;)))
  (core func $"#core-func65 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read") (;65;) (canon lower (func $"[method]descriptor.read") (memory $memory) (realloc $realloc)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.write" (func $"[method]descriptor.write" (;23;)))
  (core func $"#core-func66 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write") (;66;) (canon lower (func $"[method]descriptor.write") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.read-via-stream" (func $"[method]descriptor.read-via-stream" (;24;)))
  (core func $"#core-func67 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read-via-stream" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read-via-stream") (;67;) (canon lower (func $"[method]descriptor.read-via-stream") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.write-via-stream" (func $"[method]descriptor.write-via-stream" (;25;)))
  (core func $"#core-func68 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write-via-stream" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write-via-stream") (;68;) (canon lower (func $"[method]descriptor.write-via-stream") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "[method]descriptor.append-via-stream" (func $"[method]descriptor.append-via-stream" (;26;)))
  (core func $"#core-func69 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.append-via-stream" (@name "indirect-wasi:filesystem/types@0.2.12-[method]descriptor.append-via-stream") (;69;) (canon lower (func $"[method]descriptor.append-via-stream") (memory $memory)))
  (alias export $wasi:filesystem/types@0.2.12 "filesystem-error-code" (func $filesystem-error-code (;27;)))
  (core func $"#core-func70 indirect-wasi:filesystem/types@0.2.12-filesystem-error-code" (@name "indirect-wasi:filesystem/types@0.2.12-filesystem-error-code") (;70;) (canon lower (func $filesystem-error-code) (memory $memory)))
  (alias export $wasi:io/error@0.2.12 "[method]error.to-debug-string" (func $"[method]error.to-debug-string" (;28;)))
  (core func $"#core-func71 indirect-wasi:io/error@0.2.12-[method]error.to-debug-string" (@name "indirect-wasi:io/error@0.2.12-[method]error.to-debug-string") (;71;) (canon lower (func $"[method]error.to-debug-string") (memory $memory) (realloc $realloc) string-encoding=utf8))
  (alias export $wasi:io/poll@0.2.12 "poll" (func $poll (;29;)))
  (core func $"#core-func72 indirect-wasi:io/poll@0.2.12-poll" (@name "indirect-wasi:io/poll@0.2.12-poll") (;72;) (canon lower (func $poll) (memory $memory) (realloc $realloc)))
  (alias export $wasi:io/streams@0.2.12 "[method]input-stream.read" (func $"[method]input-stream.read" (;30;)))
  (core func $"#core-func73 indirect-wasi:io/streams@0.2.12-[method]input-stream.read" (@name "indirect-wasi:io/streams@0.2.12-[method]input-stream.read") (;73;) (canon lower (func $"[method]input-stream.read") (memory $memory) (realloc $realloc)))
  (alias export $wasi:io/streams@0.2.12 "[method]input-stream.blocking-read" (func $"[method]input-stream.blocking-read" (;31;)))
  (core func $"#core-func74 indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-read" (@name "indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-read") (;74;) (canon lower (func $"[method]input-stream.blocking-read") (memory $memory) (realloc $realloc)))
  (alias export $wasi:io/streams@0.2.12 "[method]input-stream.skip" (func $"[method]input-stream.skip" (;32;)))
  (core func $"#core-func75 indirect-wasi:io/streams@0.2.12-[method]input-stream.skip" (@name "indirect-wasi:io/streams@0.2.12-[method]input-stream.skip") (;75;) (canon lower (func $"[method]input-stream.skip") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]input-stream.blocking-skip" (func $"[method]input-stream.blocking-skip" (;33;)))
  (core func $"#core-func76 indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-skip" (@name "indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-skip") (;76;) (canon lower (func $"[method]input-stream.blocking-skip") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.check-write" (func $"[method]output-stream.check-write" (;34;)))
  (core func $"#core-func77 indirect-wasi:io/streams@0.2.12-[method]output-stream.check-write" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.check-write") (;77;) (canon lower (func $"[method]output-stream.check-write") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.write" (func $"[method]output-stream.write" (;35;)))
  (core func $"#core-func78 indirect-wasi:io/streams@0.2.12-[method]output-stream.write" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.write") (;78;) (canon lower (func $"[method]output-stream.write") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.blocking-write-and-flush" (func $"[method]output-stream.blocking-write-and-flush" (;36;)))
  (core func $"#core-func79 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-and-flush" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-and-flush") (;79;) (canon lower (func $"[method]output-stream.blocking-write-and-flush") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.flush" (func $"[method]output-stream.flush" (;37;)))
  (core func $"#core-func80 indirect-wasi:io/streams@0.2.12-[method]output-stream.flush" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.flush") (;80;) (canon lower (func $"[method]output-stream.flush") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.blocking-flush" (func $"[method]output-stream.blocking-flush" (;38;)))
  (core func $"#core-func81 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-flush" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-flush") (;81;) (canon lower (func $"[method]output-stream.blocking-flush") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.write-zeroes" (func $"[method]output-stream.write-zeroes" (;39;)))
  (core func $"#core-func82 indirect-wasi:io/streams@0.2.12-[method]output-stream.write-zeroes" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.write-zeroes") (;82;) (canon lower (func $"[method]output-stream.write-zeroes") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.blocking-write-zeroes-and-flush" (func $"[method]output-stream.blocking-write-zeroes-and-flush" (;40;)))
  (core func $"#core-func83 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-zeroes-and-flush" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-zeroes-and-flush") (;83;) (canon lower (func $"[method]output-stream.blocking-write-zeroes-and-flush") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.splice" (func $"[method]output-stream.splice" (;41;)))
  (core func $"#core-func84 indirect-wasi:io/streams@0.2.12-[method]output-stream.splice" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.splice") (;84;) (canon lower (func $"[method]output-stream.splice") (memory $memory)))
  (alias export $wasi:io/streams@0.2.12 "[method]output-stream.blocking-splice" (func $"[method]output-stream.blocking-splice" (;42;)))
  (core func $"#core-func85 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-splice" (@name "indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-splice") (;85;) (canon lower (func $"[method]output-stream.blocking-splice") (memory $memory)))
  (core instance $fixup-args (;7;)
    (export "$imports" (table $"shim table"))
    (export "0" (func $"#core-func48 indirect-wasi:filesystem/preopens@0.2.12-get-directories"))
    (export "1" (func $"#core-func49 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.open-at"))
    (export "2" (func $"#core-func50 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.create-directory-at"))
    (export "3" (func $"#core-func51 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.remove-directory-at"))
    (export "4" (func $"#core-func52 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.unlink-file-at"))
    (export "5" (func $"#core-func53 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.rename-at"))
    (export "6" (func $"#core-func54 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.link-at"))
    (export "7" (func $"#core-func55 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.symlink-at"))
    (export "8" (func $"#core-func56 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.readlink-at"))
    (export "9" (func $"#core-func57 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.stat-at"))
    (export "10" (func $"#core-func58 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times-at"))
    (export "11" (func $"#core-func59 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-times"))
    (export "12" (func $"#core-func60 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.get-type"))
    (export "13" (func $"#core-func61 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.set-size"))
    (export "14" (func $"#core-func62 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync"))
    (export "15" (func $"#core-func63 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.sync-data"))
    (export "16" (func $"#core-func64 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.advise"))
    (export "17" (func $"#core-func65 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read"))
    (export "18" (func $"#core-func66 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write"))
    (export "19" (func $"#core-func67 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.read-via-stream"))
    (export "20" (func $"#core-func68 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.write-via-stream"))
    (export "21" (func $"#core-func69 indirect-wasi:filesystem/types@0.2.12-[method]descriptor.append-via-stream"))
    (export "22" (func $"#core-func70 indirect-wasi:filesystem/types@0.2.12-filesystem-error-code"))
    (export "23" (func $"#core-func71 indirect-wasi:io/error@0.2.12-[method]error.to-debug-string"))
    (export "24" (func $"#core-func72 indirect-wasi:io/poll@0.2.12-poll"))
    (export "25" (func $"#core-func73 indirect-wasi:io/streams@0.2.12-[method]input-stream.read"))
    (export "26" (func $"#core-func74 indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-read"))
    (export "27" (func $"#core-func75 indirect-wasi:io/streams@0.2.12-[method]input-stream.skip"))
    (export "28" (func $"#core-func76 indirect-wasi:io/streams@0.2.12-[method]input-stream.blocking-skip"))
    (export "29" (func $"#core-func77 indirect-wasi:io/streams@0.2.12-[method]output-stream.check-write"))
    (export "30" (func $"#core-func78 indirect-wasi:io/streams@0.2.12-[method]output-stream.write"))
    (export "31" (func $"#core-func79 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-and-flush"))
    (export "32" (func $"#core-func80 indirect-wasi:io/streams@0.2.12-[method]output-stream.flush"))
    (export "33" (func $"#core-func81 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-flush"))
    (export "34" (func $"#core-func82 indirect-wasi:io/streams@0.2.12-[method]output-stream.write-zeroes"))
    (export "35" (func $"#core-func83 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-write-zeroes-and-flush"))
    (export "36" (func $"#core-func84 indirect-wasi:io/streams@0.2.12-[method]output-stream.splice"))
    (export "37" (func $"#core-func85 indirect-wasi:io/streams@0.2.12-[method]output-stream.blocking-splice"))
  )
  (core instance $fixup (;8;) (instantiate $wit-component-fixup
      (with "" (instance $fixup-args))
    )
  )
  (type (;17;) (func (result string)))
  (alias core export $main "run" (core func $run (;86;)))
  (func $run (;43;) (type 17) (canon lift (core func $run) (memory $memory) string-encoding=utf8))
  (export $"#func44 run" (@name "run") (;44;) "run" (func $run))
  (alias core export $main "denied" (core func $denied (;87;)))
  (func $denied (;45;) (type 17) (canon lift (core func $denied) (memory $memory) string-encoding=utf8))
  (export $"#func46 denied" (@name "denied") (;46;) "denied" (func $denied))
  (type (;18;) (func (param "which" u32) (result string)))
  (alias core export $main "trap" (core func $trap (;88;)))
  (func $trap (;47;) (type 18) (canon lift (core func $trap) (memory $memory) string-encoding=utf8))
  (export $"#func48 trap" (@name "trap") (;48;) "trap" (func $trap))
  (@producers
    (processed-by "wit-component" "0.245.1")
  )
)
