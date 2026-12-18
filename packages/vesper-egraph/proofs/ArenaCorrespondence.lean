import ArenaExtracted
import HandlerGrades

namespace Vesper.ArenaCorrespondence
open HandlerGrades

-- Compare the actual generated instance, including its sequencing operator,
-- with the model at every state, answer and base monad.
theorem emitted_instance (S O : Type) (m : Type → Type) [Monad m] :
    (Vesper.instMonadHandlerCPS : Monad (Vesper.HandlerCPS S O m)) =
      (EffectPlaces.instMonadHandlerCPS : Monad (EffectPlaces.HandlerCPS S O m)) := rfl

-- Both aliases unfold to the same function type. Explicitly select the
-- generated dictionary for the proofs below, regardless of import order.
attribute [local instance high] Vesper.instMonadHandlerCPS

theorem emitted_lift {S O A B : Type} {m : Type → Type} [Monad m] [LawfulMonad m]
    (action : m A) (next : A → m B) :
    (liftAction (action >>= next) : Vesper.HandlerCPS S O m B) =
      (liftAction action >>= fun a => liftAction (next a)) := by
  funext k s
  change ((action >>= next) >>= fun b => k b s) =
    (action >>= fun a => next a >>= fun b => k b s)
  exact bind_assoc action next _

-- Interpret body costs via the emitted lift and compose with the emitted
-- bind. Operation dispatch still has the semantics of HandlerGrades.
def viaPrelude (h : Handler) : Program → Vesper.HandlerCPS Nat (Outcome × Nat) Cost Nat
  | .ret n => pure n
  | .spend work body =>
    liftAction (⟨(), work⟩ : Cost Unit) >>= fun _ => viaPrelude h body
  | .request arg next => do
    let value ← (operation h arg : Vesper.HandlerCPS Nat (Outcome × Nat) Cost Nat)
    viaPrelude h (next value)
  | .abort => fun _ state => ⟨(.aborted, state), 0⟩

theorem emitted_cps (h : Handler) (p : Program) :
    viaPrelude h p = extract h p := by
  induction p with
  | ret n => rfl
  | abort => rfl
  | spend work body ih =>
    rw [viaPrelude, ih]
    rfl
  | request arg next ih =>
    rw [viaPrelude, funext ih]
    rfl

theorem emitted_evaluator (h : Handler) (p : Program) (s : Nat) :
    run h p s = viaPrelude h p (finish h) s := by
  rw [emitted_cps, evaluator_matches_cps]

def padding (cursor alignment : Nat) : Nat :=
  if cursor % alignment = 0 then 0 else alignment - cursor % alignment

private theorem checks (r : ArenaRequest) (b : ArenaBump) :
    check_arena_bump r b = true ↔ r.alignment ≠ 0 ∧ b.handler = r.handler ∧
      b.token = r.token ∧ b.address = (arena_candidate r).address ∧
      b.next = (arena_candidate r).next ∧ b.work = (arena_candidate r).work ∧
      r.cursor ≤ b.address ∧
      b.address ≤ b.next ∧ b.next ≤ r.limit := by
  simp [check_arena_bump, Id.run, pure]
  repeat' split
  all_goals simp_all <;> grind

private theorem candidate (r : ArenaRequest) (ha : r.alignment ≠ 0) :
    ∃ p : UInt64, p.toNat = padding r.cursor.toNat r.alignment.toNat ∧
      arena_candidate r = ⟨r.handler, r.token, r.cursor + p, r.cursor + p + r.bytes, p + r.bytes⟩ := by
  have pos : 0 < r.alignment.toNat := Nat.pos_of_ne_zero (fun h => ha (UInt64.toNat_inj.mp h))
  have lt := Nat.mod_lt r.cursor.toNat pos
  by_cases h : r.cursor % r.alignment = 0
  · exact ⟨0, by simp [padding, ← UInt64.toNat_mod, h], by simp [arena_candidate, ha, h]⟩
  · refine ⟨r.alignment - r.cursor % r.alignment, ?_, by simp [arena_candidate, ha, h]⟩
    have le : r.cursor % r.alignment ≤ r.alignment := by
      rw [UInt64.le_iff_toNat_le, UInt64.toNat_mod]
      omega
    rw [UInt64.toNat_sub_of_le _ _ le]
    have ne : (r.cursor % r.alignment).toNat ≠ 0 := fun eq => h (UInt64.toNat_inj.mp eq)
    simp [padding, ← UInt64.toNat_mod, ne]

private theorem exact_add (x y : UInt64) (h : x ≤ x + y) :
    (x + y).toNat = x.toNat + y.toNat := by
  rw [UInt64.le_iff_toNat_le, UInt64.toNat_add] at h
  have hx := x.toNat_lt
  have hy := y.toNat_lt
  rw [UInt64.toNat_add]
  by_cases small : x.toNat + y.toNat < 2 ^ 64
  · exact Nat.mod_eq_of_lt small
  rw [Nat.mod_eq_sub_mod (Nat.le_of_not_lt small), Nat.mod_eq_of_lt (by omega)] at h
  omega


def Valid (r : ArenaRequest) (b : ArenaBump) : Prop :=
  r.alignment ≠ 0 ∧ b.handler = r.handler ∧ b.token = r.token ∧
  b.address.toNat = r.cursor.toNat + padding r.cursor.toNat r.alignment.toNat ∧
  b.next.toNat = b.address.toNat + r.bytes.toNat ∧
  b.work.toNat = b.next.toNat - r.cursor.toNat ∧ b.next.toNat ≤ r.limit.toNat

theorem check_exact (r : ArenaRequest) (b : ArenaBump) :
    check_arena_bump r b = true ↔ Valid r b := by
  rw [checks]
  constructor
  · rintro ⟨ha, hh, ht, had, hn, hw, lo, mid, hi⟩
    obtain ⟨p, hp, eq⟩ := candidate r ha
    rw [eq] at had hn hw
    change b.address = r.cursor + p at had
    change b.next = r.cursor + p + r.bytes at hn
    rw [← had] at hn
    change b.work = p + r.bytes at hw
    have address := exact_add r.cursor p (had ▸ lo)
    have next := exact_add b.address r.bytes (hn ▸ mid)
    refine ⟨ha, hh, ht, ?_, ?_, ?_, UInt64.le_iff_toNat_le.mp hi⟩
    · rw [had, ← hp, exact_add _ _ (had ▸ lo)]
    · rw [hn, next]
    · rw [hw, UInt64.toNat_add, hn, next, had, address]
      have lt := b.next.toNat_lt
      rw [hn, next, had, address] at lt
      rw [Nat.mod_eq_of_lt (by omega)]
      omega
  · rintro ⟨ha, hh, ht, had, hn, hw, hi⟩
    obtain ⟨p, hp, eq⟩ := candidate r ha
    rw [eq]
    rw [← hp] at had
    have addr : b.address = r.cursor + p := by
      apply UInt64.toNat_inj.mp
      rw [UInt64.toNat_add, ← had, Nat.mod_eq_of_lt b.address.toNat_lt]
    refine ⟨ha, hh, ht, addr, ?_, ?_, UInt64.le_iff_toNat_le.mpr (by omega),
      UInt64.le_iff_toNat_le.mpr (by omega), UInt64.le_iff_toNat_le.mpr hi⟩
    · change b.next = r.cursor + p + r.bytes
      apply UInt64.toNat_inj.mp
      rw [← addr, UInt64.toNat_add, ← hn, Nat.mod_eq_of_lt b.next.toNat_lt]
    · change b.work = p + r.bytes
      apply UInt64.toNat_inj.mp
      have eq : b.work.toNat = p.toNat + r.bytes.toNat := by omega
      rw [UInt64.toNat_add, ← eq, Nat.mod_eq_of_lt b.work.toNat_lt]

-- The optimizer's own proposal succeeds exactly for requests that fit,
-- even when the addresses or the charged amount would wrap in UInt64.
theorem candidate_exact (r : ArenaRequest) :
    check_arena_bump r (arena_candidate r) = true ↔
      r.alignment ≠ 0 ∧ r.cursor.toNat + padding r.cursor.toNat r.alignment.toNat +
        r.bytes.toNat ≤ r.limit.toNat := by
  rw [check_exact]
  constructor
  · rintro ⟨ha, _, _, haddr, hnext, _, hi⟩
    exact ⟨ha, by rw [← haddr, ← hnext]; exact hi⟩
  · rintro ⟨ha, fits⟩
    obtain ⟨p, hp, eq⟩ := candidate r ha
    rw [← hp] at fits
    have bound := r.limit.toNat_lt
    have add : (r.cursor + p).toNat = r.cursor.toNat + p.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    have final : (r.cursor + p + r.bytes).toNat =
        r.cursor.toNat + p.toNat + r.bytes.toNat := by
      rw [UInt64.toNat_add, add, Nat.mod_eq_of_lt (by omega)]
    have work : (p + r.bytes).toNat = p.toNat + r.bytes.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    rw [eq]
    unfold Valid
    simp only [← hp, add, final, work]
    exact ⟨ha, trivial, trivial, trivial, trivial, by omega, fits⟩

theorem aligned (r : ArenaRequest) (b : ArenaBump) (ok : check_arena_bump r b = true) :
    b.address.toNat % r.alignment.toNat = 0 ∧
    b.address.toNat < r.cursor.toNat + r.alignment.toNat := by
  obtain ⟨ha, _, _, had, _, _⟩ := (check_exact r b).mp ok
  have pos : 0 < r.alignment.toNat := Nat.pos_of_ne_zero (fun h => ha (UInt64.toNat_inj.mp h))
  have lt := Nat.mod_lt r.cursor.toNat pos
  rw [had, padding]
  split
  · simp_all
  · constructor
    · rw [Nat.add_mod, Nat.mod_eq_of_lt (show r.alignment.toNat -
          r.cursor.toNat % r.alignment.toNat < r.alignment.toNat by omega),
          Nat.add_sub_of_le (Nat.le_of_lt lt), Nat.mod_self]
    · omega


-- The arena charges every reserved byte, including the alignment gap.
-- The operation supplies the aligned address to the body. It tail-resumes
-- with the advanced cursor. The continuation may abort or do arbitrary work.
def dispatch (r : ArenaRequest) (k : Nat → Program) : Program :=
  let gap := padding r.cursor.toNat r.alignment.toNat
  .request (gap + r.bytes.toNat) (fun start => k (start + gap))

def execute (r : ArenaRequest) (b : ArenaBump) (k : Nat → Program) : Result :=
  charge b.work.toNat
    (extract (arena r.limit.toNat) (k b.address.toNat) (finish (arena r.limit.toNat)) b.next.toNat)

theorem emitted_fusion (r : ArenaRequest) (b : ArenaBump)
    (ok : check_arena_bump r b = true) (k : Nat → Program) :
    extract (arena r.limit.toNat) (dispatch r k) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b k := by
  obtain ⟨_, _, _, had, hn, hw, hi⟩ := (check_exact r b).mp ok
  let gap := padding r.cursor.toNat r.alignment.toNat
  have next : r.cursor.toNat + (gap + r.bytes.toNat) = b.next.toNat := by
    rw [hn, had, Nat.add_assoc]
  have action : (arena r.limit.toNat).operation (gap + r.bytes.toNat) r.cursor.toNat =
      .resume r.cursor.toNat b.next.toNat (gap + r.bytes.toNat) 0 := by
    simp [arena, next, hi]
  have cost : b.work.toNat = gap + r.bytes.toNat := by omega
  unfold execute dispatch
  rw [← evaluator_matches_cps, run, action, cost, ← evaluator_matches_cps]
  simp only [← had]
  cases run (arena r.limit.toNat) (k b.address.toNat) b.next.toNat with
  | mk pair work =>
    rcases pair with ⟨outcome, state⟩
    cases outcome <;> simp [resumed, charge]

theorem prelude_fusion (r : ArenaRequest) (b : ArenaBump)
    (ok : check_arena_bump r b = true) (k : Nat → Program) :
    let h := arena r.limit.toNat
    viaPrelude h (dispatch r k) (finish h) r.cursor.toNat =
      charge b.work.toNat (viaPrelude h (k b.address.toNat) (finish h) b.next.toNat) := by
  dsimp only
  rw [emitted_cps, emitted_cps]
  exact emitted_fusion r b ok k

theorem rejected_exhaustion (r : ArenaRequest) (ha : r.alignment ≠ 0)
    (reject : check_arena_bump r (arena_candidate r) = false) (k : Nat → Program) :
    extract (arena r.limit.toNat) (dispatch r k) (finish (arena r.limit.toNat)) r.cursor.toNat =
      ⟨(.value r.limit.toNat, r.cursor.toNat), 0⟩ := by
  have exhausted : ¬ (r.cursor.toNat +
      (padding r.cursor.toNat r.alignment.toNat + r.bytes.toNat) ≤ r.limit.toNat) := by
    intro fits
    have ok := (candidate_exact r).mpr ⟨ha, by rwa [Nat.add_assoc]⟩
    simp [reject] at ok
  rw [← evaluator_matches_cps, dispatch, run]
  simp [arena, exhausted]

-- For the byte-aligned source clause, account for the actual wrapping
-- addition and the observed guard. No hypothesis is needed on either
-- branch's answer, including an effectful answer represented by a function.
theorem selected_clause {Answer : Type} (r : ArenaRequest) (b : ArenaBump)
    (byte : r.alignment = 1) (ok : check_arena_bump r b = true)
    (resume : UInt64 → UInt64 → Answer) (otherwise : Answer) :
    (if r.cursor + r.bytes ≤ r.limit then resume r.cursor (r.cursor + r.bytes)
      else otherwise) = resume b.address b.next ∧ b.work = r.bytes := by
  obtain ⟨_, _, _, had, hn, hw, hi⟩ := (check_exact r b).mp ok
  have address : b.address = r.cursor := by
    apply UInt64.toNat_inj.mp
    simp [had, byte, padding, Nat.mod_one]
  rw [address] at hn
  have next : b.next = r.cursor + r.bytes := by
    apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_add, ← hn, Nat.mod_eq_of_lt b.next.toNat_lt]
  have fits : r.cursor + r.bytes ≤ r.limit := next ▸ UInt64.le_iff_toNat_le.mpr hi
  rw [ite_eq_left fits, address, next]
  exact ⟨rfl, UInt64.toNat_inj.mp (by omega)⟩

-- Symbol identities are read from the typed AST before rewriting. The
-- pattern check is the production matcher on these symbols. Each binder
-- has its own role, even when a surrounding scope uses the same names.
def Matches (p : ArenaPattern) : Prop :=
  p.label = p.receiver ∧ p.operation = p.clause ∧
  p.amount ≠ p.position ∧ p.amount ≠ p.continuation ∧ p.position ≠ p.continuation ∧
  p.le ≠ p.add ∧ p.comparison = p.le ∧ p.guard_op = p.add ∧
  p.guard_left = p.position ∧ p.guard_right = p.amount ∧
  p.callee = p.continuation ∧ p.answer = p.position ∧
  p.update_op = p.add ∧ p.update_left = p.position ∧ p.update_right = p.amount

theorem pattern_exact (p : ArenaPattern) :
    check_arena_pattern p = true ↔ Matches p := by
  simp [Matches, check_arena_pattern, Id.run, pure]
  grind

theorem install_exact (r : ArenaRequest) (b : ArenaBump) (address state : UInt64) :
    check_arena_install r b address state = true ↔
      r.alignment = 1 ∧ Valid r b ∧ address = b.address ∧ state = b.next := by
  rw [← check_exact]
  simp [check_arena_install, Id.run, pure]
  grind

-- The reader has established the expression shapes. Interpret the recorded
-- sites through their own symbols, allowing arbitrary values for free
-- names and arbitrary behavior for a different clause or operator.
def readName (p : ArenaPattern) (r : ArenaRequest) (env : UInt32 → UInt64)
    (name : UInt32) : UInt64 :=
  if name = p.amount then r.bytes else if name = p.position then r.cursor else env name

def sourceClause {α : Type} (p : ArenaPattern) (r : ArenaRequest)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) : α :=
  let read := readName p r env
  if p.receiver = p.label ∧ p.operation = p.clause ∧
      p.comparison = p.le ∧ p.guard_op = p.add then
    if read p.guard_left + read p.guard_right ≤ r.limit then
      if p.callee = p.continuation ∧ p.update_op = p.add then
        resume (read p.answer) (read p.update_left + read p.update_right)
      else other
    else exhausted
  else other

theorem matched_source {α : Type} (p : ArenaPattern) (r : ArenaRequest)
    (matchOk : check_arena_pattern p = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    sourceClause p r env resume exhausted other =
      (if r.cursor + r.bytes ≤ r.limit then resume r.cursor (r.cursor + r.bytes)
       else exhausted) := by
  obtain ⟨label, op, distinct, _, _, _, cmp, guardOp, gl, gr, call, ans, updateOp, ul, ur⟩ :=
    (pattern_exact p).mp matchOk
  simp [sourceClause, readName, label, op, cmp, guardOp, gl, gr, call, ans,
    updateOp, ul, ur, Ne.symm distinct]

-- Quantify over both words read back from the new AST nodes. A check on
-- the e-graph candidate alone would leave either replacement unconstrained.
theorem installed_source {α : Type} (p : ArenaPattern) (r : ArenaRequest) (b : ArenaBump)
    (address state : UInt64) (matchOk : check_arena_pattern p = true)
    (installed : check_arena_install r b address state = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    sourceClause p r env resume exhausted other = resume address state ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨one, valid, rfl, rfl⟩ := (install_exact r b address state).mp installed
  rw [matched_source p r matchOk]
  have clause := selected_clause r b one ((check_exact r b).mpr valid) resume exhausted
  exact ⟨clause.1, clause.2, valid.2.1, valid.2.2.1⟩

theorem installed_work (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (installed : check_arena_install r b address state = true) (k : Nat → Program) :
    let h := arena r.limit.toNat
    viaPrelude h (dispatch r k) (finish h) r.cursor.toNat =
      charge r.bytes.toNat (viaPrelude h (k address.toNat) (finish h) state.toNat) := by
  obtain ⟨one, valid, rfl, rfl⟩ := (install_exact r b address state).mp installed
  have ok := (check_exact r b).mpr valid
  have work := (selected_clause r b one ok (fun _ _ => ()) ()).2
  simpa only [work] using prelude_fusion r b ok k

-- Follow expression edges from the clause roots. The expression store
-- need not be injective, acyclic or even well typed.
def treePattern (node : UInt32 → ArenaNode) (s : ArenaSites) : ArenaPattern :=
  let guard := node (node s.test).b
  let update := node s.update
  ⟨s.label, (node (node s.field).a).a, (node s.field).b, s.clause,
    s.amount, s.position, s.continuation, s.le, s.add, (node s.test).a,
    guard.a, (node guard.b).a, (node guard.c).a, (node (node s.resume).a).a,
    (node s.answer).a, update.a, (node update.b).a, (node update.c).a⟩

def Shapes (node : UInt32 → ArenaNode) (s : ArenaSites) : Prop :=
  let guard := node (node s.test).b
  let update := node s.update
  (node s.test).kind = s.binary_kind ∧ guard.kind = s.binary_kind ∧
  update.kind = s.binary_kind ∧ (node (node s.field).a).kind = s.name_kind ∧
  (node guard.b).kind = s.name_kind ∧ (node guard.c).kind = s.name_kind ∧
  (node (node s.resume).a).kind = s.name_kind ∧ (node s.answer).kind = s.name_kind ∧
  (node update.b).kind = s.name_kind ∧ (node update.c).kind = s.name_kind

theorem reader_exact (node : UInt32 → ArenaNode) (s : ArenaSites) :
    (read_arena_clause node s).accepted = true ↔
      Shapes node s ∧ Matches (treePattern node s) ∧
      (read_arena_clause node s).limit = (node s.test).c := by
  rw [← pattern_exact]
  simp [Shapes, treePattern, read_arena_clause, arena_pattern_result, Id.run, pure]
  grind

theorem installed_tree {α : Type} (node : UInt32 → ArenaNode) (s : ArenaSites)
    (r : ArenaRequest) (b : ArenaBump) (address state : UInt64)
    (accepted : (read_arena_clause node s).accepted = true)
    (installed : check_arena_install r b address state = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    Shapes node s ∧ (read_arena_clause node s).limit = (node s.test).c ∧
      sourceClause (treePattern node s) r env resume exhausted other = resume address state ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨shapes, matched, limit⟩ := (reader_exact node s).mp accepted
  exact ⟨shapes, limit, installed_source _ r b address state ((pattern_exact _).mpr matched)
    installed env resume exhausted other⟩

abbrev NodeAt := UInt32 → ArenaNode
abbrev LengthAt := UInt32 → UInt64
abbrev EntryAt := UInt32 → UInt64 → UInt32

def clauseRoots (node : NodeAt) (binding argument : EntryAt) (c : ArenaClause) : ArenaSites :=
  let branch := node c.body
  let call := (node branch.b).b
  let args := (node call).c
  ⟨c.label, c.field, c.name, binding c.pats 0, binding c.pats 1, binding c.pats 2,
    c.le, c.add, branch.a, call, argument args 0, argument args 1, c.binary_kind, c.name_kind⟩

def IsTail (node : NodeAt) (len : LengthAt) (binding argument : EntryAt)
    (c : ArenaClause) : Prop :=
  let branch := node c.body
  let block := node branch.b
  let call := node block.b
  len c.pats = 3 ∧ binding c.pats 0 ≠ c.absent ∧ binding c.pats 1 ≠ c.absent ∧
    binding c.pats 2 ≠ c.absent ∧ branch.kind = c.if_kind ∧ branch.c ≠ c.absent ∧
    block.kind = c.block_kind ∧ len block.a = 0 ∧ block.d = c.absent ∧
    block.b ≠ c.absent ∧ call.kind = c.call_kind ∧ len call.b = 0 ∧ len call.c = 2 ∧
    argument call.c 0 ≠ c.absent ∧ argument call.c 1 ≠ c.absent

theorem sites_exact (node : NodeAt) (len : LengthAt) (binding argument : EntryAt)
    (c : ArenaClause) :
    (arena_sites node len binding argument c).2 = true ↔
      IsTail node len binding argument c ∧
      (arena_sites node len binding argument c).1 = clauseRoots node binding argument c := by
  simp [IsTail, clauseRoots, arena_sites, Id.run, pure]
  grind

theorem installed_clause {α : Type} (node : NodeAt) (len : LengthAt)
    (binding argument : EntryAt) (c : ArenaClause) (r : ArenaRequest) (b : ArenaBump)
    (address state : UInt64)
    (valid : (arena_sites node len binding argument c).2 = true)
    (accepted : (read_arena_clause node (arena_sites node len binding argument c).1).accepted = true)
    (installed : check_arena_install r b address state = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let roots := clauseRoots node binding argument c
    IsTail node len binding argument c ∧ Shapes node roots ∧
      (read_arena_clause node roots).limit = (node (node c.body).a).c ∧
      sourceClause (treePattern node roots) r env resume exhausted other = resume address state ∧
      b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨tail, eq⟩ := (sites_exact node len binding argument c).mp valid
  rw [eq] at accepted
  exact ⟨tail, installed_tree node _ r b address state accepted installed env resume exhausted other⟩

abbrev TypeAt := UInt32 → UInt32 → UInt8
abbrev LiteralAt := UInt32 → ArenaLiteral

def callRoots (node : NodeAt) (entry argument : EntryAt) (id : UInt32) : ArenaCall :=
  let handler := node id
  let call := node (node handler.d).b
  ⟨handler.a, handler.b, handler.c, call.a, entry handler.e 1, argument call.c 0⟩

def CallShape (node : NodeAt) (len : LengthAt) (argument : EntryAt)
    (ty : TypeAt) (tags : ArenaSyntax) (id : UInt32) : Prop :=
  let handler := node id
  let block := node handler.d
  let call := node block.b
  let field := node call.a
  len handler.e = 2 ∧ block.kind = tags.block_kind ∧ len block.a = 0 ∧
    block.d = tags.absent ∧ block.b ≠ tags.absent ∧ call.kind = tags.call_kind ∧
    len call.b = 0 ∧ len call.c = 1 ∧ field.kind = tags.field_kind ∧
    field.c = tags.absent ∧ ty call.start call.end = tags.word_type ∧
    argument call.c 0 ≠ tags.absent

theorem call_exact (node : NodeAt) (len : LengthAt) (entry argument : EntryAt)
    (ty : TypeAt) (tags : ArenaSyntax) (id : UInt32) :
    (arena_call node len entry argument ty tags id).2 = true ↔
      CallShape node len argument ty tags id ∧
      (arena_call node len entry argument ty tags id).1 = callRoots node entry argument id := by
  simp [CallShape, callRoots, arena_call, Id.run, pure]
  grind

def WordAt (node : NodeAt) (lit : LiteralAt) (ty : TypeAt) (tags : ArenaSyntax)
    (id : UInt32) (word : UInt64) : Prop :=
  let suffix := node id
  let value := lit (node suffix.b).a
  ty suffix.start suffix.end = tags.word_type ∧ value.kind = tags.integer_kind ∧
    value.neg = false ∧ value.hi = 0 ∧ value.bits = word

theorem word_exact (node : NodeAt) (lit : LiteralAt) (ty : TypeAt) (tags : ArenaSyntax)
    (id : UInt32) (word : UInt64) :
    arena_word node lit ty tags id = (word, true) ↔ WordAt node lit ty tags id word := by
  simp [WordAt, arena_word, arena_bits, Id.run, pure]
  grind

theorem request_exact (id : UInt32) (call : ArenaCall) (cursor limit bytes : UInt64) :
    arena_request id call cursor limit bytes =
      ⟨id.toUInt64, call.token.toUInt64, cursor, limit, 1, bytes⟩ := by
  have hid := id.toNat_lt
  have htok := call.token.toNat_lt
  simp [arena_request, Id.run, pure, ← UInt64.toNat_inj, UInt64.ofInt]
  <;> omega

-- Chain the successful reads exactly as in request_for and specialize.
-- The accessor for an operation takes the selected clause index and field.
-- Invalid syntax, failed lookup and false guards need no trust in a proposed bump.
theorem installed_request {α : Type} (node : NodeAt) (len : LengthAt)
    (entry binding argument : EntryAt) (ty : TypeAt) (lit : LiteralAt)
    (tags : ArenaSyntax) (op : UInt32 → UInt32 → ArenaClause)
    (id : UInt32) (call : ArenaCall) (sites : ArenaSites) (limitId : UInt32)
    (cursor limit bytes address state : UInt64) (b : ArenaBump)
    (chosen : arena_call node len entry argument ty tags id = (call, true))
    (shape : arena_sites node len binding argument (op call.operation call.field) = (sites, true))
    (accepted : read_arena_clause node sites = ⟨true, limitId⟩)
    (initial : arena_word node lit ty tags call.cursor = (cursor, true))
    (capacity : arena_word node lit ty tags limitId = (limit, true))
    (payload : arena_word node lit ty tags call.amount = (bytes, true))
    (installed : check_arena_install (arena_request id call cursor limit bytes) b address state = true)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let roots := callRoots node entry argument id
    let clause := op roots.operation roots.field
    let pattern := treePattern node (clauseRoots node binding argument clause)
    let r : ArenaRequest := ⟨id.toUInt64, (node id).b.toUInt64, cursor, limit, 1, bytes⟩
    CallShape node len argument ty tags id ∧ IsTail node len binding argument clause ∧
      WordAt node lit ty tags (node id).c cursor ∧
      WordAt node lit ty tags (node (node clause.body).a).c limit ∧
      WordAt node lit ty tags roots.amount bytes ∧
      sourceClause pattern r env resume exhausted other = resume address state ∧
      b.work = bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  have facts := (call_exact node len entry argument ty tags id).mp (by rw [chosen])
  rw [chosen] at facts
  change CallShape _ _ _ _ _ _ ∧ call = _ at facts
  obtain ⟨callOk, rfl⟩ := facts
  let roots := callRoots node entry argument id
  let clause := op roots.operation roots.field
  have valid : (arena_sites node len binding argument clause).2 = true := by rw [shape]
  have read : (read_arena_clause node (arena_sites node len binding argument clause).1).accepted =
      true := by rw [shape]; exact congrArg ArenaRead.accepted accepted
  obtain ⟨tail, _, index, result⟩ := installed_clause node len binding argument clause _ b
    address state valid read installed env resume exhausted other
  have eq := ((sites_exact node len binding argument clause).mp valid).2
  rw [shape] at eq
  rw [← eq] at index
  change (read_arena_clause node sites).limit = _ at index
  rw [accepted] at index
  change limitId = _ at index
  rw [index] at capacity
  rw [request_exact] at result
  exact ⟨callOk, tail, (word_exact ..).mp initial, (word_exact ..).mp capacity,
    (word_exact ..).mp payload, result⟩

-- The source linear operation is extracted with its handler, including
-- the exhaustion continuation. No assumptions about fitting or alignment.
theorem dispatch_exact (r : ArenaRequest) :
    let b := arena_candidate r
    dispatch_arena r.cursor r.bytes r.limit r.alignment =
      if check_arena_bump r b then some (b.address, b.next, b.work) else none := by
  dsimp only
  simp only [checks]
  by_cases ha : r.alignment = 0
  · simp [ha, dispatch_arena, Id.run, pure, bind]
  have cancel (x y : UInt64) : x + y - x = y := by
    rw [UInt64.add_comm, UInt64.add_sub_cancel]
  by_cases hz : r.cursor % r.alignment = 0 <;>
    simp [ha, hz, dispatch_arena, arena_candidate, Id.run, pure, bind,
      UInt64.add_assoc, and_assoc] <;> split <;> simp_all

theorem dispatched_bump (r : ArenaRequest) (b : ArenaBump)
    (ok : check_arena_bump r b = true) :
    dispatch_arena r.cursor r.bytes r.limit r.alignment = some (b.address, b.next, b.work) ∧
      b.address.toNat % r.alignment.toNat = 0 ∧
      b.work.toNat = b.next.toNat - r.cursor.toNat := by
  obtain ⟨ha, _, _, addr, next, cost, _, _, _⟩ := (checks r b).mp ok
  have valid := (check_exact r b).mp ok
  have accepted : check_arena_bump r (arena_candidate r) = true :=
    (candidate_exact r).mpr ⟨ha, by
      obtain ⟨_, _, _, had, hn, _, bound⟩ := valid
      rwa [← had, ← hn]⟩
  refine ⟨?_, (aligned r b ok).1, valid.2.2.2.2.2.1⟩
  simp only [dispatch_exact, accepted, ite_true, addr, next, cost]

-- A finite schedule may branch on every address returned so far. Its leaves
-- can be arbitrary programs, including aborts and further handled requests.
-- Only the selected path needs to fit. Compute the layout in Nat independently
-- of the proposed machine words.
structure Scope where
  handler : UInt64
  token : UInt64
  limit : UInt64

structure Allocation where
  alignment : UInt64
  bytes : UInt64

def Scope.request (s : Scope) (cursor : UInt64) (a : Allocation) : ArenaRequest :=
  ⟨s.handler, s.token, cursor, s.limit, a.alignment, a.bytes⟩

def Allocation.address (a : Allocation) (cursor : Nat) : Nat :=
  cursor + padding cursor a.alignment.toNat

inductive Schedule (α : Type) where
  | done (answer : α)
  | alloc (a : Allocation) (next : Nat → Schedule α)

def requiredBytes (cursor : Nat) : Schedule α → Nat
  | .done _ => 0
  | .alloc a next =>
    let address := a.address cursor
    padding cursor a.alignment.toNat + a.bytes.toNat +
      requiredBytes (address + a.bytes.toNat) (next address)

def along (p : Nat → Allocation → Prop) (cursor : Nat) : Schedule α → Prop
  | .done _ => True
  | .alloc a next =>
    let address := a.address cursor
    p cursor a ∧ along p (address + a.bytes.toNat) (next address)

-- A certificate contains arbitrary proposed bumps. The checker gets the
-- original scope and the previous output cursor, never a cursor supplied by
-- the next proposal. No correctness assumption on the proposer is needed.
inductive Selected (s : Scope) {α : Type} :
    UInt64 → Schedule α → List ArenaBump → UInt64 → α → Prop where
  | done : Selected s cursor (.done answer) [] cursor answer
  | step (ok : check_arena_bump (s.request cursor a) b = true)
      (rest : Selected s b.next (next b.address.toNat) bs last answer) :
      Selected s cursor (.alloc a next) (b :: bs) last answer

private theorem step_layout {s : Scope} {cursor : UInt64} {a : Allocation} {b : ArenaBump}
    (ok : check_arena_bump (s.request cursor a) b = true) :
    b.address.toNat = a.address cursor.toNat ∧
    b.next.toNat = b.address.toNat + a.bytes.toNat ∧
    b.work.toNat = padding cursor.toNat a.alignment.toNat + a.bytes.toNat ∧
    b.next ≤ s.limit := by
  obtain ⟨_, _, _, had, hn, hw, hi⟩ := (check_exact _ _).mp ok
  simp only [Scope.request] at had hn hw hi
  exact ⟨had, hn, by omega, UInt64.le_iff_toNat_le.mpr hi⟩

-- The reverse implication actually constructs every witness using the
-- emitted candidate, ruling out vacuous success on an empty set of plans.
theorem sequence_exact (s : Scope) (cursor : UInt64) (jobs : Schedule α)
    (inside : cursor ≤ s.limit) :
    (∃ bs last answer, Selected s cursor jobs bs last answer) ↔
      along (fun _ a => a.alignment ≠ 0) cursor.toNat jobs ∧
      cursor.toNat + requiredBytes cursor.toNat jobs ≤ s.limit.toNat := by
  induction jobs generalizing cursor with
  | done answer =>
    exact ⟨fun _ => ⟨trivial, UInt64.le_iff_toNat_le.mp inside⟩,
      fun _ => ⟨[], cursor, answer, .done⟩⟩
  | alloc a next ih =>
    rw [along, requiredBytes]
    constructor
    · rintro ⟨_, last, answer, chosen⟩
      cases chosen with | step ok rest =>
        obtain ⟨had, hn, _, hi⟩ := step_layout ok
        have ha := ((check_exact _ _).mp ok).1
        obtain ⟨valid, room⟩ := (ih _ _ hi).mp ⟨_, last, answer, rest⟩
        rw [hn, had] at valid room
        refine ⟨⟨ha, valid⟩, ?_⟩
        unfold Allocation.address at room ⊢
        omega
    · rintro ⟨⟨ha, valid⟩, room⟩
      let r := s.request cursor a
      have ok : check_arena_bump r (arena_candidate r) = true := by
        apply (candidate_exact r).mpr
        exact ⟨ha, by dsimp [r, Scope.request]; omega⟩
      obtain ⟨had, hn, _, hi⟩ := step_layout ok
      have suffix := (ih (arena_candidate r).address.toNat _ hi).mpr
      rw [hn, had] at suffix
      obtain ⟨bs, last, answer, rest⟩ := suffix ⟨valid, by
        unfold Allocation.address at room ⊢
        omega⟩
      rw [← had] at rest
      exact ⟨_, last, answer, .step ok rest⟩

-- Half-open reservations are pairwise disjoint, even when a request
-- reserves padding for a zero-byte payload.
theorem sequence_layout {s : Scope} {cursor last : UInt64} {jobs : Schedule α}
    {bs : List ArenaBump} {answer : α} (selected : Selected s cursor jobs bs last answer) :
    along (fun pos a => a.address pos % a.alignment.toNat = 0 ∧
      a.address pos < pos + a.alignment.toNat) cursor.toNat jobs ∧
    (∀ b ∈ bs, b.handler = s.handler ∧ b.token = s.token ∧ cursor ≤ b.address ∧
      b.address ≤ b.next ∧ b.next ≤ s.limit) ∧
    bs.Pairwise (fun first second => first.next ≤ second.address) := by
  induction selected with
  | done => simp [along]
  | @step cursor a b next bs last answer ok rest ih =>
    obtain ⟨had, hn, _, hi⟩ := step_layout ok
    obtain ⟨_, handler, token, _⟩ := (check_exact _ _).mp ok
    have lo : cursor ≤ b.address := by
      rw [UInt64.le_iff_toNat_le, had, Allocation.address]
      omega
    have mid : b.address ≤ b.next := by
      rw [UInt64.le_iff_toNat_le, hn]
      omega
    obtain ⟨alignments, bounds, pairs⟩ := ih
    rw [along, ← had, ← hn, List.pairwise_cons]
    refine ⟨⟨aligned _ _ ok, alignments⟩, ?_, ?_, pairs⟩
    · intro later mem
      rcases List.mem_cons.mp mem with rfl | tail
      · exact ⟨handler, token, lo, mid, hi⟩
      · obtain ⟨h, t, before, after⟩ := bounds later tail
        exact ⟨h, t, UInt64.le_trans lo (UInt64.le_trans mid before), after⟩
    · exact fun later mem => (bounds later mem).2.2.1

-- Even the sum of all machine charges fits in one word. The final cursor
-- and this sum account for the padding of every individual allocation.
theorem sequence_work {s : Scope} {cursor last : UInt64} {jobs : Schedule α}
    {bs : List ArenaBump} {answer : α} (selected : Selected s cursor jobs bs last answer) :
    let total := (bs.map fun b => b.work.toNat).sum
    total = requiredBytes cursor.toNat jobs ∧
    last.toNat = cursor.toNat + total ∧ total < 2 ^ 64 := by
  induction selected with
  | done => simp [requiredBytes]
  | @step cursor a b next bs last answer ok rest ih =>
    obtain ⟨had, hn, hw, _⟩ := step_layout ok
    simp only [requiredBytes, List.map_cons, List.sum_cons]
    obtain ⟨cost, final, _⟩ := ih
    refine ⟨?_, ?_, ?_⟩
    · rw [← had, ← hn, hw, cost]
    · unfold Allocation.address at had
      omega
    · have := last.toNat_lt
      unfold Allocation.address at had
      omega

def dispatchAll (cursor : Nat) : Schedule Program → Program
  | .done body => body
  | .alloc a next =>
    let gap := padding cursor a.alignment.toNat
    .request (gap + a.bytes.toNat) fun old =>
      let address := old + gap
      dispatchAll (address + a.bytes.toNat) (next address)

-- Fold the emitted handler over address-dependent calls. A failed
-- operation leaves the cursor untouched and contributes no work.
def runDynamic (s : Scope) (cursor : UInt64) : Schedule Program → Result
  | .done body =>
    viaPrelude (arena s.limit.toNat) body (finish (arena s.limit.toNat)) cursor.toNat
  | .alloc a next =>
    match dispatch_arena cursor a.bytes s.limit a.alignment with
    | none => ⟨(.value s.limit.toNat, cursor.toNat), 0⟩
    | some (address, state, work) =>
      charge work.toNat (runDynamic s state (next address.toNat))

theorem dynamic_sequence (s : Scope) (cursor : UInt64) (jobs : Schedule Program)
    (positive : along (fun _ a => a.alignment ≠ 0) cursor.toNat jobs) :
    runDynamic s cursor jobs =
      viaPrelude (arena s.limit.toNat) (dispatchAll cursor.toNat jobs)
        (finish (arena s.limit.toNat)) cursor.toNat := by
  induction jobs generalizing cursor with
  | done => rfl
  | alloc a next ih =>
    rw [along] at positive
    obtain ⟨ha, more⟩ := positive
    let r := s.request cursor a
    let b := arena_candidate r
    let k := fun address => dispatchAll (address + a.bytes.toNat) (next address)
    have emitted := dispatch_exact r
    change dispatch_arena cursor a.bytes s.limit a.alignment =
      (if check_arena_bump r b then some (b.address, b.next, b.work) else none) at emitted
    rw [runDynamic, emitted, dispatchAll]
    cases ok : check_arena_bump r b with
    | false =>
      rw [emitted_cps]
      exact (rejected_exhaustion r ha ok k).symm
    | true =>
      obtain ⟨had, hn, _⟩ := step_layout ok
      rw [← had, ← hn] at more
      have fold := ih b.address.toNat b.next more
      have step := prelude_fusion r b ok k
      dsimp only [k, r, Scope.request] at step
      rw [← hn, ← fold] at step
      exact step.symm

theorem sequence_fusion {s : Scope} {cursor last : UInt64} {jobs : Schedule Program}
    {bs : List ArenaBump} {body : Program} (selected : Selected s cursor jobs bs last body) :
    let h := arena s.limit.toNat
    viaPrelude h (dispatchAll cursor.toNat jobs) (finish h) cursor.toNat =
      charge (bs.map fun b => b.work.toNat).sum (viaPrelude h body (finish h) last.toNat) := by
  induction selected with
  | done => simp [dispatchAll, charge]
  | @step cursor a b next bs last body ok rest ih =>
    have hn := (step_layout ok).2.1
    have step := prelude_fusion _ _ ok
      (fun address => dispatchAll (address + a.bytes.toNat) (next address))
    dsimp only [Scope.request] at step
    rw [← hn, ih] at step
    rw [dispatchAll]
    simpa only [dispatch, List.map_cons, List.sum_cons, charge, Nat.add_assoc] using step

-- The source byte clause uses a wrapping addition in its guard. When the
-- emitted check accepts every step, that guard selects the resumption every
-- time. The success and failure answers may have any type.
def byteClauses (limit : UInt64) (finishBody : α → UInt64 → β)
    (otherwise : Allocation → UInt64 → β) (cursor : UInt64) : Schedule α → β
  | .done answer => finishBody answer cursor
  | .alloc a next =>
    if cursor + a.bytes ≤ limit then
      byteClauses limit finishBody otherwise (cursor + a.bytes) (next cursor.toNat)
    else otherwise a cursor

theorem sequence_clauses {β : Type} {s : Scope} {cursor last : UInt64} {jobs : Schedule α}
    {bs : List ArenaBump} {answer : α} (selected : Selected s cursor jobs bs last answer)
    (byte : along (fun _ a => a.alignment = 1) cursor.toNat jobs)
    (finishBody : α → UInt64 → β) (otherwise : Allocation → UInt64 → β) :
    byteClauses s.limit finishBody otherwise cursor jobs = finishBody answer last := by
  induction selected with
  | done => rfl
  | @step cursor a b next bs last answer ok rest ih =>
    obtain ⟨had, hn, _⟩ := step_layout ok
    rw [along] at byte
    obtain ⟨one, more⟩ := byte
    rw [← had, ← hn] at more
    have step := selected_clause _ _ one ok
      (fun addr state => byteClauses s.limit finishBody otherwise state (next addr.toNat))
      (otherwise a cursor)
    exact step.1.trans (ih more)

-- Rejection by the emitted candidate at some reachable allocation stops
-- the source handler there. Only the successful prefix has been charged.
-- A bad proposal alone is not enough: no selection may pass the checker.
theorem sequence_exhaustion (s : Scope) (cursor : UInt64) (jobs : Schedule Program)
    (inside : cursor ≤ s.limit)
    (positive : along (fun _ a => a.alignment ≠ 0) cursor.toNat jobs)
    (rejected : ¬ ∃ bs last body, Selected s cursor jobs bs last body) :
    let h := arena s.limit.toNat
    ∃ spent, cursor.toNat + spent ≤ s.limit.toNat ∧
      viaPrelude h (dispatchAll cursor.toNat jobs) (finish h) cursor.toNat =
        ⟨(.value s.limit.toNat, cursor.toNat + spent), spent⟩ := by
  induction jobs generalizing cursor with
  | done body => exact (rejected ⟨[], cursor, body, .done⟩).elim
  | alloc a next ih =>
    rw [along] at positive
    obtain ⟨ha, more⟩ := positive
    let r := s.request cursor a
    let b := arena_candidate r
    let k := fun address => dispatchAll (address + a.bytes.toNat) (next address)
    cases ok : check_arena_bump r b with
    | false =>
      refine ⟨0, UInt64.le_iff_toNat_le.mp inside, ?_⟩
      rw [emitted_cps, dispatchAll]
      exact rejected_exhaustion r ha ok k
    | true =>
      obtain ⟨had, hn, hw, hi⟩ := step_layout ok
      rw [← had, ← hn] at more
      have blocked : ¬ ∃ bs last body, Selected s b.next (next b.address.toNat) bs last body := by
        rintro ⟨bs, last, body, suffix⟩
        exact rejected ⟨_, last, body, .step ok suffix⟩
      obtain ⟨spent, fits, stop⟩ := ih b.address.toNat _ hi more blocked
      have cursor_step : b.next.toNat = cursor.toNat + b.work.toNat := by
        unfold Allocation.address at had
        omega
      refine ⟨b.work.toNat + spent, by omega, ?_⟩
      have step := prelude_fusion r b ok k
      dsimp only [k, r, Scope.request] at step
      rw [← hn, stop, cursor_step, Nat.add_assoc] at step
      rw [dispatchAll]
      exact step

#print axioms sequence_exhaustion
#print axioms sequence_layout
#print axioms sequence_exact
#print axioms sequence_work
#print axioms sequence_fusion
#print axioms sequence_clauses

#print axioms selected_clause
#print axioms check_exact
#print axioms candidate_exact
#print axioms rejected_exhaustion
#print axioms aligned
#print axioms emitted_fusion

theorem isolated_dispatch :
    IsolatedAllocation.Vesper.dispatch_arena = dispatch_arena := by rfl

def Handles (node : UInt32 → ArenaNode) (pat : UInt32 → UInt8)
    (lookup : UInt32 → Option ArenaEffect) (len : UInt32 → UInt64)
    (handler binder : UInt8) (absent id : UInt32) (e : ArenaEffect) : Prop :=
  let h := node id
  h.kind = handler ∧ h.b ≠ absent ∧ pat h.b = binder ∧ lookup h.a = some e ∧
    e.name ≠ absent ∧ e.label ≠ absent ∧ len e.args = 0

theorem handler_exact (node : UInt32 → ArenaNode) (pat : UInt32 → UInt8)
    (lookup : UInt32 → Option ArenaEffect) (len : UInt32 → UInt64)
    (handler binder : UInt8) (absent id : UInt32) (e : ArenaEffect) :
    arena_handler node pat lookup len handler binder absent id = some e ↔
      Handles node pat lookup len handler binder absent id e := by
  cases h : lookup (node id).a <;>
    simp [arena_handler, Handles, Id.run, pure, h] <;> grind

def Signature (len : UInt32 → UInt64) (entry : UInt32 → UInt64 → UInt32)
    (op : UInt32 → Option ArenaOp) (param : UInt32 → Option UInt32)
    (word : UInt32 → Bool) (d : ArenaDecl) (name : UInt32) : Prop :=
  d.linear = true ∧ len d.generics = 0 ∧ len d.ops = 1 ∧
  ∃ f ty, op (entry d.ops 0) = some f ∧ f.name = name ∧ len f.generics = 0 ∧
    len f.params = 1 ∧ word f.result = true ∧ param (entry f.params 0) = some ty ∧ word ty = true

theorem signature_exact (len : UInt32 → UInt64) (entry : UInt32 → UInt64 → UInt32)
    (op : UInt32 → Option ArenaOp) (param : UInt32 → Option UInt32)
    (word : UInt32 → Bool) (d : ArenaDecl) (name : UInt32) :
    arena_signature len entry op param word d name = true ↔
      Signature len entry op param word d name := by
  cases h : op (entry d.ops 0) with
  | none => simp [arena_signature, Signature, Id.run, pure, h] <;> grind
  | some f =>
    cases hp : param (entry f.params 0) <;>
      simp [arena_signature, Signature, Id.run, pure, h, hp] <;> grind

theorem declaration_exact (sign : ArenaDecl → Bool) (name : UInt32) (seen : Bool)
    (d : ArenaDecl) :
    arena_declaration sign name seen (some d) =
      if d.name = name then
        if seen = false ∧ sign d = true then some true else none
      else some seen := by
  cases seen <;> simp [arena_declaration, Id.run, pure] <;> grind

-- A scan stops on a missing row, the second declaration of this
-- effect or a mismatching signature. Other effects may occur anywhere.
def scan (sign : ArenaDecl → Bool) (name : UInt32) :
    Bool → List (Option ArenaDecl) → Option Bool
  | seen, [] => some seen
  | seen, d :: ds => (arena_declaration sign name seen d).bind fun b => scan sign name b ds

def Other (name : UInt32) (d : Option ArenaDecl) : Prop :=
  ∃ e, d = some e ∧ e.name ≠ name

def Only (sign : ArenaDecl → Bool) (name : UInt32) (ds : List (Option ArenaDecl)) : Prop :=
  ∃ xs d ys, ds = xs ++ some d :: ys ∧ (∀ row ∈ xs, Other name row) ∧
    d.name = name ∧ sign d = true ∧ (∀ row ∈ ys, Other name row)

theorem scan_seen (sign : ArenaDecl → Bool) (name : UInt32) (ds : List (Option ArenaDecl)) :
    scan sign name true ds = some true ↔ (∀ row ∈ ds, Other name row) := by
  induction ds with
  | nil => simp [scan]
  | cons d ds ih =>
    cases d with
    | none => simp [scan, arena_declaration, Id.run, pure, Other]
    | some d =>
      by_cases h : d.name = name <;>
        simp [scan, declaration_exact, h, Other, ih]

theorem scan_exact (sign : ArenaDecl → Bool) (name : UInt32) (ds : List (Option ArenaDecl)) :
    scan sign name false ds = some true ↔ Only sign name ds := by
  induction ds with
  | nil => simp [scan, Only]
  | cons head ds ih =>
    have split : Only sign name (head :: ds) ↔
        (∃ d, head = some d ∧ d.name = name ∧ sign d = true ∧ (∀ row ∈ ds, Other name row)) ∨
        (Other name head ∧ Only sign name ds) := by
      constructor
      · rintro ⟨xs, d, ys, eq, before, same, valid, after⟩
        cases xs with
        | nil =>
          simp at eq
          exact .inl ⟨d, eq.1, same, valid, eq.2.symm ▸ after⟩
        | cons x xs =>
          simp at eq before
          exact .inr ⟨eq.1.symm ▸ before.1, xs, d, ys, eq.2, before.2, same, valid, after⟩
      · rintro (⟨d, rfl, same, valid, after⟩ | ⟨first, xs, d, ys, rfl, before, same, valid, after⟩)
        · exact ⟨[], d, ds, rfl, by simp, same, valid, after⟩
        · exact ⟨head :: xs, d, ys, rfl, by simpa [first] using before, same, valid, after⟩
    rw [split]
    cases head with
    | none => simp [scan, arena_declaration, Id.run, pure, Other]
    | some d =>
      by_cases h : d.name = name <;> cases ok : sign d <;>
        simp [scan, declaration_exact, h, ok, scan_seen, ih, Other]

-- The extracted scan visits one declaration per step, from left to
-- right. Its remaining count decreases on every successful read. The
-- initial call always satisfies the no-wrap condition, even at UInt64.max.
def declarationRows (get : UInt64 → Option ArenaDecl) (start count : Nat) :=
  (List.range' start count).map (fun i => get i.toUInt64)

theorem scan_rows (get : UInt64 → Option ArenaDecl) (sign : ArenaDecl → Bool)
    (name : UInt32) (i remaining : UInt64) (seen : Bool)
    (bound : i.toNat + remaining.toNat < 2^64) :
    arena_scan (fun k b => arena_declaration sign name b (get k)) i remaining seen =
      (scan sign name seen (declarationRows get i.toNat remaining.toNat)).getD false := by
  generalize hn : remaining.toNat = n
  induction n generalizing i remaining seen with
  | zero =>
    have zero := UInt64.toNat_inj.mp (show remaining.toNat = (0 : UInt64).toNat from hn)
    subst remaining
    rw [arena_scan]
    simp [Id.run, pure, bind, declarationRows, scan]
  | succ n ih =>
    have nz : remaining ≠ 0 := by intro e; simp [e] at hn
    have dec : (remaining - 1).toNat = n := by
      rw [UInt64.toNat_sub_of_le]
      · simp [hn]
      · simp [UInt64.le_iff_toNat_le, hn]
    have inc : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      · rfl
      · change i.toNat + 1 < 2^64
        omega
    have next : (i + 1).toNat + (remaining - 1).toNat < 2^64 := by omega
    have rows : declarationRows get i.toNat (n + 1) =
        get i :: declarationRows get (i + 1).toNat n := by
      simp [declarationRows, List.range'_succ, inc]
    rw [arena_scan, rows, scan]
    cases h : arena_declaration sign name seen (get i) with
    | none => simp [Id.run, pure, bind, nz, h]
    | some b =>
      simp [Id.run, pure, bind, nz, h]
      exact ih _ _ b next dec

theorem emitted_declarations (get : UInt64 → Option ArenaDecl) (sign : ArenaDecl → Bool)
    (name : UInt32) (count : UInt64) :
    arena_declarations get sign name count = true ↔
      scan sign name false (declarationRows get 0 count.toNat) = some true := by
  change arena_scan (fun k b => arena_declaration sign name b (get k)) 0 count false = true ↔ _
  rw [scan_rows get sign name 0 count false (by simpa using count.toBitVec.isLt)]
  change (scan sign name false (declarationRows get 0 count.toNat)).getD false = true ↔ _
  cases scan sign name false (declarationRows get 0 count.toNat) <;> simp

theorem allocator_unique (get : UInt64 → Option ArenaDecl) (sign : ArenaDecl → Bool)
    (name : UInt32) (count : UInt64) :
    arena_declarations get sign name count = true ↔
      Only sign name (declarationRows get 0 count.toNat) := by
  rw [emitted_declarations, scan_exact]

theorem resolved_handler (node : UInt32 → ArenaNode) (pat : UInt32 → UInt8)
    (lookup : UInt32 → Option ArenaEffect) (len : UInt32 → UInt64)
    (entry : UInt32 → UInt64 → UInt32) (op : UInt32 → Option ArenaOp)
    (param : UInt32 → Option UInt32) (word : UInt32 → Bool)
    (handler binder : UInt8) (absent id name : UInt32) (e : ArenaEffect)
    (get : UInt64 → Option ArenaDecl) (count : UInt64)
    (found : arena_handler node pat lookup len handler binder absent id = some e)
    (accepted : arena_declarations get (fun d => arena_signature len entry op param word d name)
      e.name count = true) :
    Handles node pat lookup len handler binder absent id e ∧
    ∃ xs d ys, declarationRows get 0 count.toNat = xs ++ some d :: ys ∧ d.name = e.name ∧
      Signature len entry op param word d name ∧
      ∀ row ∈ xs ++ ys, Other e.name row := by
  obtain ⟨xs, d, ys, eq, before, same, ok, after⟩ := (allocator_unique ..).mp accepted
  refine ⟨(handler_exact ..).mp found, xs, d, ys, eq, same, (signature_exact ..).mp ok, ?_⟩
  intro row h
  exact (List.mem_append.mp h).elim (before row) (after row)

end Vesper.ArenaCorrespondence
