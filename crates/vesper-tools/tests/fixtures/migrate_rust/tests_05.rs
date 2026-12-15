
        type Callback = fn();
        type Nothing = ();
        #[no_mangle] pub extern "C" fn direct() -> fn() { || {} }
        #[no_mangle] pub extern "C" fn indirect() -> Callback { || {} }
        #[no_mangle] pub extern "C" fn apply(f: Callback) { f(); }
        #[no_mangle] pub extern "C" fn hidden(a: Nothing) {}
        #[no_mangle] pub extern "C" fn explicit(a: ()) {}
        #[no_mangle] pub extern "C" fn noop() -> () {}
        #[no_mangle] pub extern "C" fn grouped(x: (u32)) -> (u32) { x }
        #[no_mangle] pub extern "C" fn tuple(x: (u32,)) -> (u32,) { x }