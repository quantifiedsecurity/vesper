;; The `vesper:run/foreign` provider that allows nothing (#8174).
;;
;; A wasm32-wasip2 Vesper CLI imports vesper:run/foreign@0.1.0 so that
;; `vesper jit` can reach the native libraries a package's .vsys files import.
;; Composing this component into the CLI (wac plug) satisfies the import for
;; hosts that provide no such interface, such as the stock wasmtime CLI. Its
;; every reply to `hello` says "allowed 0", so the CLI declines a .vsys run
;; with the refusal text it always had. The gate that checks those runs builds
;; the CLI without this plug and runs it under vesper-wasi-host.
;;
;; The reply to hello is nine bytes: status u32 0, version u32 1, allowed u8 0.
(component
  (core module $denied
    (memory (export "memory") 1)
    (global $served (mut i32) (i32.const 0))
    ;; The wire protocol of packages/vesper-tool-wasi-host/src/foreign.ves.
    (global $reply-bytes i32 (i32.const 9))
    (global $hello-first-word i64 (i64.const 0x100000000))
    (global $no-more-words i64 (i64.const 0))
    (func (export "exchange") (param i32 i32) (result i32)
      (global.set $served (i32.const 0))
      (global.get $reply-bytes))
    (func (export "next") (result i64)
      (if (result i64) (global.get $served)
        (then (global.get $no-more-words))
        (else
          (global.set $served (i32.const 1))
          (global.get $hello-first-word))))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (i32.const 0)))
  (core instance $d (instantiate $denied))
  (alias core export $d "memory" (core memory $mem))
  (alias core export $d "realloc" (core func $realloc))
  (alias core export $d "exchange" (core func $exchange-core))
  (alias core export $d "next" (core func $next-core))
  (func $exchange (param "request" (list u8)) (result u32)
    (canon lift (core func $exchange-core) (memory $mem) (realloc $realloc)))
  (func $next (result u64)
    (canon lift (core func $next-core)))
  (instance $foreign
    (export "exchange" (func $exchange))
    (export "next" (func $next)))
  (export "vesper:run/foreign@0.1.0" (instance $foreign)))
