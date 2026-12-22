;; Imports a call that opens a file.
(module
  (import "wasi_snapshot_preview1" "path_open" (func))
  (func (export "_start")))
