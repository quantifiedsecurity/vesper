import GeneratorSource

namespace Vesper.Generator.Source

example : tokenize "x = = y : : z" = .ok ["x", "=", "=", "y", ":", ":", "z"] := by cbv
example : tokenize "x == y::z" = .ok ["x", "==", "y", "::", "z"] := by cbv
example : tokenize "n->i64// skip :\nvalue-" = .ok ["n", "->", "i64", "value", "-"] := by cbv
example : tokenize "value/" = .error "unsupported source character '/'" := by cbv

-- The local named in the update must be the same one that was yielded.
-- In particular a comment cannot supply a missing decrement or binding.
example : (parse "gen fn n(start:i64)->i64{let mut x=start;while 0<x{yield x;x=wrapping_add(x,-1);}}").toOption.map
    (fun p => match p.kind with | .counted l s => (l, s) | _ => (0, 0)) = some (0, -1) := by cbv

example : (parse "gen fn n(start:i64)->i64{let mut x=start;while 0<x{yield x;y=wrapping_add(x,-1);}}").isOk = false := by cbv
example : (parse "gen fn n(start:i64)->i64{let mut x=start;loop{yield x;// x=wrapping_add(x,1);\n}}").isOk = false := by cbv
example : (parse "gen fn n(enabled:bool,low:i64,high:i64)->i64{yield 1;} yield 2;").isOk = false := by cbv

end Vesper.Generator.Source
