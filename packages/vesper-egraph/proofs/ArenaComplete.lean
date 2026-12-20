namespace Resumption.Vesper.Session
open Transfer ResumeEquations

abbrev completedStatus : Int64 := 0
abbrev violationStatus : Int64 := 3

abbrev ExitCall := SessionBuilder → Value → Int32 → Int64 → UInt64 → Value → Bool → Placement
abbrev TrapCall := SessionBuilder → Block → Int64 → Sink
abbrev ConstantCall := SessionBuilder → Ty → Int64 → Binding

def selectedKind (scalar : Bool) (kind : UInt64) := if scalar then kind else wordPayload

def selectValue (lit : ConstantCall) (b : SessionBuilder) (scalar : Bool) (v : Value) :=
  if scalar then (v,b) else rawResult b (lit b ty_i64 0)

theorem complete_calls (exit : ExitCall) (lit : ConstantCall) (trap : TrapCall)
    (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) (target : Block) :
    openComplete (openExitV exit) lit (openViolationV trap) b ctx scalar kind v target =
      let word := selectValue lit b scalar v
      let done := rawResult word.2 (exit word.2 ctx failureOffset completedStatus (selectedKind scalar kind) word.1 false)
      rawResult done.2 (trap done.2 target violationStatus) := by
  cases scalar <;> rfl

-- The entry wrapper and its block, followed by the session API and its
-- block. The violation follows a join, one level deeper than the exit.
theorem complete_path (k : Nat) (b : SessionBuilder) (ctx : Value) (scalar : Bool)
    (kind : UInt64) (v : Value) (target : Block) (word : Binding) (done : Placement) (result : Sink)
    (chosen : if scalar then word = (v,b) else «ins_iconst$fuel» (k+4) b ty_i64 0 = some word)
    (exit : «emit_session_exit$fuel» (k+2) word.2 ctx failureOffset completedStatus
      (selectedKind scalar kind) word.1 false = some done)
    (trap : «emit_session_violation$fuel» (k+1) done.2 target violationStatus = some result) :
    «session_complete$fuel» (k+7) b ctx scalar kind v target = some result := by
  have mid := exit_frame exit
  have last : { done.2 with raw := result.2.raw } = result.2 := by
    simp only [«emit_session_violation$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
      Option.pure_def, Option.some.injEq] at trap
    grind
  unfold violationStatus at trap
  unfold failureOffset completedStatus selectedKind at exit
  cases scalar <;> simp only [Bool.false_eq_true,ite_false,ite_true,wordPayload] at chosen exit
  · have fst := ins_iconst_frame _ _ _ _ _ chosen
    have written := raw_chain fst mid
    simp only [«session_complete$fuel»,«$block_session_complete_0$fuel»,«$block_session_complete_2$fuel»,
      «$block_session_complete_3$fuel»,«session_exit_v2$fuel»,«$block_session_exit_v2_0$fuel»,
      «session_violation_v2$fuel»,«$block_session_violation_v2_0$fuel»,Bool.false_eq_true,ite_false,
      chosen,fst,exit,written,trap,Option.bind_eq_bind,Option.bind_some,Option.pure_def]
    rw [raw_chain written last]
  · subst word
    simp only [«session_complete$fuel»,«$block_session_complete_0$fuel»,«$block_session_complete_1$fuel»,
      «$block_session_complete_3$fuel»,«session_exit_v2$fuel»,«$block_session_exit_v2_0$fuel»,
      «session_violation_v2$fuel»,«$block_session_violation_v2_0$fuel»,ite_true,
      exit,mid,trap,Option.bind_eq_bind,Option.bind_some,Option.pure_def]
    rw [raw_chain mid last]

def selected (b : SessionBuilder) (scalar : Bool) (v : Value) : Binding :=
  if scalar then (v,b) else literal b 0

def completeExit (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) :=
  let word := selected b scalar v
  completion (finishedBody word.2 ctx failureOffset completedStatus (selectedKind scalar kind) word.1) false

def runComplete (seed : ArithmeticSeeds) (base : Declare) (k : Nat) :=
  openComplete (openExitV (runExit seed base k)) (nativeAt seed base k).calls.lit
    (openViolationV (runViolation seed base k))

def Inputs (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) :=
  if scalar then Capacity b.raw ctx.id (conversions kind) ∧ InRange v.id b.raw.f.vals.size
  else Capacity b.raw ctx.id 2

theorem completed_input (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value)
    (ok : Inputs b ctx scalar kind v) :
    let word := selected b scalar v
    Capacity word.2.raw ctx.id (conversions (selectedKind scalar kind)) ∧
      InRange word.1.id word.2.raw.f.vals.size := by
  cases scalar
  · have cap : Capacity b.raw ctx.id 2 := ok
    obtain ⟨h,room⟩ := tag_room b.raw ctx.id 0 cap
    exact ⟨slack room,h.valid⟩
  · exact ok

theorem completed_choice (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (ctx : Value)
    (scalar : Bool) (kind : UInt64) (v : Value) (ok : Inputs b ctx scalar kind v) :
    ∃ bound, ∀ k ≥ bound,
      selectValue (nativeAt seed base k).calls.lit b scalar v = selected b scalar v ∧
      (if scalar then selected b scalar v = (v,b)
       else «ins_iconst$fuel» (k+4) b ty_i64 0 = some (selected b scalar v)) := by
  cases scalar
  · have cap : Capacity b.raw ctx.id 2 := ok
    have room : Room b.raw 0 := { cap.space.toRoom with args := by have := cap.args; omega }
    obtain ⟨a,lit⟩ := literal_exact seed base b 0 room
    refine ⟨a,fun k h => ⟨?_,(lit (k+4) (by omega)).2⟩⟩
    simp only [selectValue, Bool.false_eq_true, ite_false, (lit k h).1]
    rfl
  · exact ⟨0,fun _ _ => ⟨rfl,rfl⟩⟩

theorem complete_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) (target : UInt32)
    (ok : Inputs b ctx scalar kind v)
    (small : (completeExit b ctx scalar kind v).2.raw.f.blocks.size < 2^64)
    (room : ViolationRoom { (completeExit b ctx scalar kind v).2.raw with position := target }) :
    Stable (fun k => runComplete seed base k b ctx scalar kind v ⟨target⟩)
      (fun k => «session_complete$fuel» (k+7) b ctx scalar kind v ⟨target⟩)
      (violationBody (completeExit b ctx scalar kind v).2 target violationStatus) := by
  let word := selected b scalar v
  let done := completeExit b ctx scalar kind v
  obtain ⟨a,choose⟩ := completed_choice seed base b ctx scalar kind v ok
  obtain ⟨cap,valid⟩ := completed_input b ctx scalar kind v ok
  obtain ⟨d,exit⟩ := exit_exact seed base word.2 ctx failureOffset completedStatus
    (selectedKind scalar kind) word.1 false cap valid (by simp)
  obtain ⟨e,trap⟩ := violation_exact seed base done.2 target violationStatus small room
  refine ⟨max a (max d e),?_⟩
  intro k h
  obtain ⟨lit,chosen⟩ := choose k (by omega)
  have mid : runExit seed base k word.2 ctx failureOffset completedStatus
      (selectedKind scalar kind) word.1 false = done := (exit k (by omega)).1
  constructor
  · unfold runComplete
    dsimp only
    refine (complete_calls (runExit seed base k) (nativeAt seed base k).calls.lit
      (runViolation seed base k) b ctx scalar kind v ⟨target⟩).trans ?_
    simp only [word] at mid
    have frame : rawResult word.2 done = done :=
      Prod.ext rfl (exit_frame (exit (k+1) (by omega)).2)
    simp only [word] at frame
    simp only [lit,mid,frame,(trap k (by omega)).1]
    rfl
  · exact complete_path k b ctx scalar kind v ⟨target⟩ word done _ chosen
      (exit (k+1) (by omega)).2 (trap k (by omega)).2

end Resumption.Vesper.Session
