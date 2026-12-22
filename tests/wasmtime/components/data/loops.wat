(component
  (core module $m
    (func (export "count") (param $wanted i32) (result i32)
      (local $done i32)
      (block $out
        (loop $again
          local.get $done
          local.get $wanted
          i32.ge_u
          br_if $out
          local.get $done
          i32.const 1
          i32.add
          local.set $done
          br $again))
      local.get $done))
  (core instance $i (instantiate $m))
  (func (export "count") (param "wanted" u32) (result u32)
    (canon lift (core func $i "count"))))
