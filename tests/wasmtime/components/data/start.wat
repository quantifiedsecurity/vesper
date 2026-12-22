(module
  (func $forever
    (loop $again
      br $again))
  (start $forever))
