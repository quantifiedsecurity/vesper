import ParserBuild

namespace Vesper.ParserDriverExecution

open ParserOwnership (Cursor Machine Run)

inductive Op where
  | openItem | parseItem | closeItem | issue | bump
  deriving DecidableEq

structure Point where
  machine : Machine
  cursor : Cursor
  pos : Int

structure Driver where
  parseOnEof : Bool
  item : List Op
  stalled : List Op
  advanced : List Op
  deriving DecidableEq

def checked : Driver := ⟨false, [.openItem, .parseItem, .closeItem], [.issue, .bump], []⟩

def stackEffect (op : Op) (old new : List Nat) : Prop :=
  match op with
  | .openItem => ∃ id, new = id :: old
  | .closeItem => new = old.tail
  | _ => new = old

-- These are local callees of parse_items. The package grammar gate checks
-- their cursor provenance, effects and balance on normal returns.
structure Calls (trivia eof : Nat → Bool) where
  call : Op → Point → Option Point
  trace : ∀ op p q, p.cursor ∈ p.machine.cursors → call op p = some q →
    Run trivia eof p.machine q.machine ∧ q.cursor ∈ q.machine.cursors ∧
      stackEffect op p.machine.stack q.machine.stack

noncomputable def sequence (call : Op → Point → Option Point) : List Op → Point → Option Point
  | [], p => some p
  | op :: rest, p => (call op p).bind (sequence call rest)

noncomputable def loop (driver : Driver) (eof : Nat → Bool) (call : Op → Point → Option Point) :
    Nat → Point → Option Point
  | 0, _ => none
  | fuel+1, p =>
    if eof p.cursor.index = driver.parseOnEof then do
      let q ← sequence call driver.item p
      let next ← sequence call (if q.pos = p.pos then driver.stalled else driver.advanced) q
      loop driver eof call fuel next
    else some p

private theorem join {t e s u v} (a : Run t e s u) (b : Run t e u v) : Run t e s v := by
  induction a with
  | done => exact b
  | next step _ ih => exact .next step (ih b)

private def balanced (t e : Nat → Bool) (p q : Point) :=
  Run t e p.machine q.machine ∧ q.cursor ∈ q.machine.cursors ∧ q.machine.stack = p.machine.stack

private theorem item_trace {t e} (c : Calls t e) {p q} (member : p.cursor ∈ p.machine.cursors)
    (r : sequence c.call [.openItem, .parseItem, .closeItem] p = some q) : balanced t e p q := by
  cases a : c.call .openItem p with
  | none => simp [sequence, a] at r
  | some opened =>
    obtain ⟨entry, mem, id, openedStack⟩ := c.trace _ _ _ member a
    cases b : c.call .parseItem opened with
    | none => simp [sequence, a, b] at r
    | some item =>
      obtain ⟨body, active, itemStack⟩ := c.trace _ _ _ mem b
      have close : c.call .closeItem item = some q := by simpa [sequence, a, b] using r
      obtain ⟨exit, endMem, endStack⟩ := c.trace _ _ _ active close
      exact ⟨join entry (join body exit), endMem, by
        change item.machine.stack = opened.machine.stack at itemStack
        change q.machine.stack = item.machine.stack.tail at endStack
        simp [endStack, itemStack, openedStack]⟩

private theorem stalled_trace {t e} (c : Calls t e) {p q} (member : p.cursor ∈ p.machine.cursors)
    (r : sequence c.call [.issue, .bump] p = some q) : balanced t e p q := by
  cases a : c.call .issue p with
  | none => simp [sequence, a] at r
  | some diagnosed =>
    obtain ⟨issued, mem, saved⟩ := c.trace _ _ _ member a
    have bumped : c.call .bump diagnosed = some q := by simpa [sequence, a] using r
    obtain ⟨step, out, restored⟩ := c.trace _ _ _ mem bumped
    exact ⟨join issued step, out, restored.trans saved⟩

theorem items_of_execution {t e} (c : Calls t e) {driver fuel p q}
    (actual : driver = checked) (member : p.cursor ∈ p.machine.cursors)
    (result : loop driver e c.call fuel p = some q) :
    ParserBuild.Items t e p.machine p.cursor q.machine q.cursor := by
  subst driver
  induction fuel generalizing p with
  | zero => simp [loop] at result
  | succ fuel ih =>
    cases h : e p.cursor.index with
    | true =>
      have same : p = q := by simpa [loop, checked, h] using result
      subst q
      exact .stop member h
    | false =>
      have active : e p.cursor.index = checked.parseOnEof := h
      simp only [loop, ite_eq_left active] at result
      cases body : sequence c.call checked.item p with
      | none => simp [body] at result
      | some next =>
        obtain ⟨ran, mem, stack⟩ := item_trace c member body
        by_cases stuck : next.pos = p.pos
        · cases recovery : sequence c.call checked.stalled next with
          | none => simp [body, stuck, recovery] at result
          | some resumed =>
            obtain ⟨bumped, active, saved⟩ := stalled_trace c mem recovery
            apply ParserBuild.Items.item h (join ran bumped) (saved.trans stack)
            apply ih active
            simpa [body, stuck, recovery] using result
        · apply ParserBuild.Items.item h ran stack
          apply ih mem
          have unchanged : sequence c.call checked.advanced next = some next := rfl
          simpa [body, stuck, unchanged] using result

-- A bounded program may branch on values read from the handler and may
-- abort. The state in a successful result includes every write through
-- the final read, so the theorem applies before syntax_run exits its region.
inductive Program (Addr α : Type) where
  | ret : α → Program Addr α
  | abort : Program Addr α
  | read : Addr → (Int64 → Program Addr α) → Program Addr α
  | write : Addr → Int64 → Program Addr α → Program Addr α

structure Handler (Page Addr : Type) where
  read : Page → Addr → Int64
  write : Page → Addr → Int64 → Page

noncomputable def Program.run (ops : Handler Page Addr) : Program Addr α → Page → Option (α × Page)
  | .ret val, p => some (val, p)
  | .abort, _ => none
  | .read i k, p => (k (ops.read p i)).run ops p
  | .write i val k, p => k.run ops (ops.write p i val)

def flat [DecidableEq Addr] : Handler (Addr → Int64) Addr :=
  ⟨fun m i => m i, fun m i val j => if j = i then val else m j⟩

theorem handler_refines [DecidableEq Addr] {ops : Handler Page Addr}
    (readWrite : ∀ p i j val, ops.read (ops.write p i val) j =
      if j = i then val else ops.read p j)
    (code : Program Addr α) (p : Page) :
    (code.run ops p).map (fun (v, endPage) => (v, ops.read endPage)) =
      code.run flat (ops.read p) := by
  induction code generalizing p with
  | ret => rfl
  | abort => rfl
  | read i k ih => exact ih _ _
  | write i val k ih =>
    have state : ops.read (ops.write p i val) = flat.write (ops.read p) i val :=
      funext fun j => readWrite p i j val
    simpa only [Program.run, ← state] using ih (ops.write p i val)

end Vesper.ParserDriverExecution
