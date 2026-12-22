;; An import the host does not serve fails the run, naming it.
(module
  (import "vesper:cranelift/vcl@0.1.0" "vcl-data-new" (func $new (result i64)))
  (func (export "run")))
