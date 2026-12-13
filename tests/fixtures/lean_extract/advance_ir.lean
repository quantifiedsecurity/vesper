namespace VesperProofs.Lowering

-- Small interpreter for the emitted pure scalar fragment. A self-call is
-- suspended. A caller may forward it through a block argument and return
-- it, but cannot treat it as a word or branch on it.
inductive Instr where
  | counter (d : Nat)
  | accumulator (d : Nat)
  | literal (d : Nat) (word : UInt64)
  | add (d l r : Nat)
  | sub (d l r : Nat)
  | equal (d l r : Nat)
  | recur (d n a : Nat)

inductive Exit where
  | branch (cond yes no : Nat)
  | jump (target : Nat) (args : List Nat)
  | ret (id : Nat)

structure Block where
  params : List Nat
  instructions : List Instr
  exit : Exit

inductive Value where
  | word (w : UInt64)
  | flag (b : Bool)
  | call (n a : UInt64)

abbrev Values := Nat → Option Value

def set (env : Values) (dest : Nat) (v : Value) : Values :=
  fun i => if i == dest then some v else env i

def readWord (env : Values) (i : Nat) : Option UInt64 := do
  let .word w ← env i | none
  return w

def execute (n a : UInt64) (env : Values) (op : Instr) : Option Values := do
  match op with
  | .counter d => return set env d (.word n)
  | .accumulator d => return set env d (.word a)
  | .literal d v => return set env d (.word v)
  | .add d l r => return set env d (.word ((← readWord env l) + (← readWord env r)))
  | .sub d l r => return set env d (.word ((← readWord env l) - (← readWord env r)))
  | .equal d l r => return set env d (.flag ((← readWord env l) == (← readWord env r)))
  | .recur d l r => return set env d (.call (← readWord env l) (← readWord env r))

noncomputable def visit (blocks : List Block) (n a : UInt64) :
    Nat → Nat → Values → List Value → Option Value
  | 0, _, _, _ => none
  | fuel + 1, pc, env, args => do
    let block ← blocks[pc]?
    let bound ← match block.params, args with
      | [], [] => some env
      | [param], [value] => some (set env param value)
      | _, _ => none
    let values ← block.instructions.foldlM (execute n a) bound
    match block.exit with
    | .ret i => values i
    | .jump target [i] => visit blocks n a fuel target values [← values i]
    | .jump _ _ => none
    | .branch cond yes no =>
      let .flag b ← values cond | none
      visit blocks n a fuel (if b then yes else no) values []

noncomputable def iteration (blocks : List Block) (n a : UInt64) :=
  visit blocks n a blocks.length 0 (fun _ => none) []

-- Source rules for the guard, wrapping argument evaluation and return.
inductive Source : UInt64 → UInt64 → UInt64 → Prop where
  | stop (a) : Source 0 a a
  | next {n a r} : n ≠ 0 → Source (n - 1) (a + 1) r → Source n a r

inductive Returns (blocks : List Block) : UInt64 → UInt64 → UInt64 → Prop where
  | done {n a r} : iteration blocks n a = some (.word r) → Returns blocks n a r
  | tail {n a m b r} : iteration blocks n a = some (.call m b) →
      Returns blocks m b r → Returns blocks n a r
