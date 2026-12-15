
        pub struct Item { pub x: u32 }
        pub struct State { pub item: Item, pub y: u32 }
        pub fn write(s: &mut State) { let r = &mut (*s).item.x; *r = 1; }
        pub fn read(s: &mut State) { let _ = s.item.x + s.y; let _ = &s.item; }
        