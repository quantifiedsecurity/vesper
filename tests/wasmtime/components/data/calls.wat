(component
  (core module $m
    (memory 1)
    (func (export "add") (param i32 i32) (result i32)
      local.get 0
      local.get 1
      i32.add)
    (func (export "spin")
      (loop $again
        br $again))
    (func (export "grow") (param i32) (result i32)
      local.get 0
      memory.grow))
  (core instance $i (instantiate $m))
  (func (export "add") (param "a" u32) (param "b" u32) (result u32)
    (canon lift (core func $i "add")))
  (func (export "spin")
    (canon lift (core func $i "spin")))
  (func (export "grow") (param "pages" u32) (result s32)
    (canon lift (core func $i "grow"))))
