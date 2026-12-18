namespace Vesper.ArenaCorrespondence
open HandlerGrades

-- A different calling environment may be supplied at every allocation,
-- including after branches whose selection depends on earlier addresses.
inductive Caller where
  | arm (registers stack output : ArenaArm.Memory)
  | x86 (state : VesperProofs.ArenaX86.Caller)

abbrev Reply := Option (UInt64 × UInt64 × UInt64)

-- Outer none indicates a trap, bad status or invalid discriminant.
-- Inner none is the allocator's ordinary refusal.
def decodeReply (status tag address cursor work : UInt64) : Option Reply :=
  if status ≠ 0 then none
  else if tag = 0 then some none
  else if tag = 1 then some (some (address, cursor, work))
  else none

def armReply : Option ArenaArm.Return → Option Reply
  | some (status, tag, address, cursor, work) => decodeReply status tag address cursor work
  | none => none

def x86Reply : Option VesperProofs.ArenaX86.Observation → Option Reply
  | none => none
  | some obs =>
    match obs.status, obs.result with
    | .word status, ((_, .word tag), (_, .word address), (_, .word cursor), (_, .word work)) =>
      decodeReply status tag address cursor work
    | _, _ => none

def callLinked (p n lim al : UInt64) : Caller → Option Reply
  | .arm regs stack out =>
    armReply (ArenaArm.invoke allocator_dynamic_arm (ArenaArm.entry p n lim al regs stack out))
  | .x86 state =>
    x86Reply (VesperProofs.ArenaX86.run allocator_dynamic_x86 state p n lim al)

theorem linked_dispatch (p n lim al : UInt64) (caller : Caller) :
    callLinked p n lim al caller = some (dispatch_arena p n lim al) := by
  cases caller with
  | arm regs stack out =>
    refine (congrArg armReply (ArenaArm.emitted_result p n lim al regs stack out)).trans ?_
    cases dispatch_arena p n lim al with
    | none => rfl
    | some x => obtain ⟨_, _, _⟩ := x; rfl
  | x86 state =>
    refine (congrArg x86Reply (VesperProofs.ArenaX86.emitted_result state p n lim al)).trans ?_
    cases dispatch_arena p n lim al with
    | none => rfl
    | some x => obtain ⟨_, _, _⟩ := x; rfl

def linkedRun (s : Scope) (callers : List UInt64 → Caller) (history : List UInt64)
    (cursor : UInt64) : Schedule Program → Option Result
  | .done body =>
    some (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) cursor.toNat)
  | .alloc a next =>
    match callLinked cursor a.bytes s.limit a.alignment (callers history) with
    | none => none
    | some none => some ⟨(.value s.limit.toNat, cursor.toNat), 0⟩
    | some (some (address, state, work)) =>
      (linkedRun s callers (address :: history) state (next address.toNat)).map (charge work.toNat)

theorem linked_run (s : Scope) (callers : List UInt64 → Caller) (history : List UInt64)
    (cursor : UInt64) (jobs : Schedule Program) :
    linkedRun s callers history cursor jobs = some (runDynamic s cursor jobs) := by
  induction jobs generalizing cursor history with
  | done => rfl
  | alloc a next ih =>
    rw [linkedRun, linked_dispatch, runDynamic]
    cases dispatch_arena cursor a.bytes s.limit a.alignment with
    | none => rfl
    | some result =>
      obtain ⟨address, state, work⟩ := result
      simp only [ih, Option.map_some]

theorem linked_sequence (s : Scope) (callers : List UInt64 → Caller)
    (cursor : UInt64) (jobs : Schedule Program)
    (positive : along (fun _ a => a.alignment ≠ 0) cursor.toNat jobs) :
    linkedRun s callers [] cursor jobs =
      some (viaPrelude (arena s.limit.toNat) (dispatchAll cursor.toNat jobs)
        (finish (arena s.limit.toNat)) cursor.toNat) := by
  rw [linked_run, dynamic_sequence s cursor jobs positive]

/-- A first refusal records just the successful prefix and the request
that stopped it. The test uses unbounded arithmetic on the source words. -/
inductive FirstRefusal (s : Scope) :
    UInt64 → Schedule Program → List ArenaBump → UInt64 → Allocation → Prop where
  | here (reason : a.alignment = 0 ∨ s.limit.toNat < a.address p.toNat + a.bytes.toNat) :
      FirstRefusal s p (.alloc a next) [] p a
  | step (ok : check_arena_bump (s.request p a) b = true)
      (rest : FirstRefusal s b.next (next b.address.toNat) bs last denied) :
      FirstRefusal s p (.alloc a next) (b :: bs) last denied

theorem linked_refusal (s : Scope) (p : UInt64) (a : Allocation) (caller : Caller) :
    callLinked p a.bytes s.limit a.alignment caller = some none ↔
      a.alignment = 0 ∨ s.limit.toNat < a.address p.toNat + a.bytes.toNat := by
  let r := s.request p a
  rw [linked_dispatch]
  change some (dispatch_arena r.cursor r.bytes r.limit r.alignment) = _ ↔ _
  rw [dispatch_exact]
  simp only [candidate_exact, Scope.request, r, Allocation.address]
  by_cases zero : a.alignment = 0
  · simp [zero]
  · simp only [zero, false_or]
    split <;> simp_all <;> omega

theorem prefix_layout {s : Scope} {p last : UInt64} {jobs : Schedule Program}
    {bs : List ArenaBump} {denied : Allocation}
    (halt : FirstRefusal s p jobs bs last denied) :
    p.toNat + (bs.map fun b => b.work.toNat).sum = last.toNat ∧
    (∀ b ∈ bs, p ≤ b.address ∧ b.address ≤ b.next ∧ b.next ≤ s.limit) ∧
    bs.Pairwise (fun first second => first.next ≤ second.address) ∧
    (∀ caller, callLinked last denied.bytes s.limit denied.alignment caller = some none) := by
  induction halt with
  | here reason => simp [linked_refusal s, reason]
  | @step p a b next bs last denied ok rest ih =>
    obtain ⟨work, bounds, apart, refusal⟩ := ih
    obtain ⟨_, _, _, addr, state, cost, limit⟩ := (check_exact _ _).mp ok
    simp only [Scope.request] at addr state cost limit
    have lo : p ≤ b.address := UInt64.le_iff_toNat_le.mpr (by omega)
    have hi : b.address ≤ b.next := UInt64.le_iff_toNat_le.mpr (by omega)
    refine ⟨?_, ?_, List.pairwise_cons.mpr ⟨?_, apart⟩, refusal⟩
    · simp only [List.map_cons, List.sum_cons]
      omega
    · intro x hx
      rcases List.mem_cons.mp hx with rfl | h
      · exact ⟨lo, hi, UInt64.le_iff_toNat_le.mpr limit⟩
      · obtain ⟨later, inside⟩ := bounds x h
        exact ⟨UInt64.le_iff_toNat_le.mpr (Nat.le_trans (UInt64.le_iff_toNat_le.mp lo)
          (Nat.le_trans (UInt64.le_iff_toNat_le.mp hi) (UInt64.le_iff_toNat_le.mp later))), inside⟩
    · exact fun x hx => (bounds x hx).1

theorem linked_total (s : Scope) (callers : List UInt64 → Caller) (history : List UInt64)
    (p : UInt64) (jobs : Schedule Program) :
    ∃ bs last,
      (∃ body, Selected s p jobs bs last body ∧
        linkedRun s callers history p jobs =
          some (charge (bs.map fun b => b.work.toNat).sum
            (viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) last.toNat))) ∨
      (∃ denied, FirstRefusal s p jobs bs last denied ∧
        linkedRun s callers history p jobs =
          some ⟨(.value s.limit.toNat, last.toNat), (bs.map fun b => b.work.toNat).sum⟩) := by
  induction jobs generalizing p history with
  | done body => exact ⟨[], p, .inl ⟨body, .done, by simp [linkedRun, charge]⟩⟩
  | alloc a next ih =>
    let r := s.request p a
    let b := arena_candidate r
    have reply := (linked_dispatch p a.bytes s.limit a.alignment (callers history)).trans
      (congrArg some (dispatch_exact r))
    by_cases accept : check_arena_bump r b = true
    · rw [ite_eq_left accept] at reply
      obtain ⟨bs, last, outcome⟩ := ih b.address.toNat (b.address :: history) b.next
      refine ⟨b :: bs, last, ?_⟩
      rcases outcome with ⟨body, selected, eq⟩ | ⟨denied, halt, eq⟩
      · left
        refine ⟨body, .step accept selected, ?_⟩
        rw [linkedRun, reply]
        simp only [b] at eq
        simp [eq, b, charge, Nat.add_assoc]
      · right
        refine ⟨denied, .step accept halt, ?_⟩
        rw [linkedRun, reply]
        simp only [b] at eq
        simp [eq, b, charge]
    · rw [ite_eq_right accept] at reply
      refine ⟨[], p, .inr ⟨a, .here ((linked_refusal s p a _).mp reply), ?_⟩⟩
      rw [linkedRun, reply]
      rfl

end Vesper.ArenaCorrespondence
