import StrongUpdate
import TypedPlaceRefinements
import UpdateExtracted

/-!
Source contract calls and dependent heap updates. The scalar checks in
update_transfer.ves are emitted before replay. The argument and path
loops are transcribed from source_proof.ves. Product projections use
the resolved child ordinal, and locals use the slot chosen by lookup.
For a graph interpretation the permission table is an explicit input.
Producing that table, proving source refinements and proving equivalence
of the parser, solver and backend are separate obligations.
-/

namespace Vesper.UpdateCorrespondence
open Vesper.StrongUpdate.Graph

structure Version where
  kind : UInt64
  width : UInt64
  offset : UInt64

def sameVersion (old current : Version) :=
  update_same_version old.kind old.width old.offset current.kind current.width current.offset

theorem version_iff (old current : Version) :
    sameVersion old current = true ↔ old = current := by
  cases old
  cases current
  simp [sameVersion, update_same_version, Id.run, pure]
  repeat' split
  all_goals grind

structure Place where
  slot : UInt64
  path : List UInt64

structure Loan where
  place : Place
  writes : Bool
  saved : Version
  current : Version

def sameBranch : Bool → List UInt64 → List UInt64 → Bool
  | overlap, [], _ => overlap
  | overlap, _ :: _, [] => overlap
  | overlap, a :: left, b :: right =>
    if overlap then sameBranch (update_shared_prefix overlap a b) left right else false

def separates (prior next : Loan) :=
  let compete := update_competes prior.place.slot next.place.slot prior.writes next.writes
  !(sameBranch compete prior.place.path next.place.path)

def SharesLeaf (x y : Place) :=
  x.slot = y.slot ∧ ∃ leaf : List UInt64, x.path <+: leaf ∧ y.path <+: leaf

def Allowed (prior next : Loan) :=
  SharesLeaf prior.place next.place → prior.writes = false ∧ next.writes = false

private theorem competing (a b : UInt64) (x y : Bool) :
    update_competes a b x y = true ↔ a = b ∧ (x = true ∨ y = true) := by
  cases x <;> cases y <;> simp [update_competes, Id.run, pure] <;> split <;> grind

theorem prefix_check (overlap : Bool) (xs ys : List UInt64) :
    sameBranch overlap xs ys = true ↔
      overlap = true ∧ (xs <+: ys ∨ ys <+: xs) := by
  induction xs generalizing overlap ys with
  | nil => simp [sameBranch]
  | cons x xs ih =>
    cases ys with
    | nil => simp [sameBranch]
    | cons y ys =>
      cases overlap <;> simp [sameBranch, ih, update_shared_prefix, Id.run, pure] <;> grind

theorem separate_iff (prior next : Loan) :
    separates prior next = true ↔ Allowed prior next := by
  have common (xs ys : List UInt64) :
      (∃ leaf, xs <+: leaf ∧ ys <+: leaf) ↔ xs <+: ys ∨ ys <+: xs := by
    constructor
    · rintro ⟨_, left, right⟩
      exact List.prefix_or_prefix_of_prefix left right
    · rintro (h | h)
      · exact ⟨_, h, List.prefix_refl _⟩
      · exact ⟨_, List.prefix_refl _, h⟩
  simp only [separates, Bool.not_eq_true', ← Bool.not_eq_true, prefix_check, competing,
    Allowed, SharesLeaf, common]
  grind

def snapshot (loan : Loan) := !loan.writes || sameVersion loan.saved loan.current

-- Each new loan is compared to each prior position, so duplicate
-- arguments are checked even when all their fields coincide.
def checkFrom (prior : List Loan) : List Loan → Bool
  | [] => true
  | next :: rest =>
    snapshot next && prior.all (fun x => separates x next) && checkFrom (prior ++ [next]) rest

def checked (loans : List Loan) := checkFrom [] loans

def Fresh (loan : Loan) := loan.writes = true → loan.saved = loan.current

theorem check_iff (loans : List Loan) :
    checked loans = true ↔ (∀ x ∈ loans, Fresh x) ∧ loans.Pairwise Allowed := by
  have fresh (x : Loan) : snapshot x = true ↔ Fresh x := by
    simp [snapshot, Fresh, version_iff]
    grind
  have scan (xs ys : List Loan) :
      checkFrom xs ys = true ↔
        (∀ x ∈ ys, Fresh x) ∧ (∀ a ∈ xs, ∀ b ∈ ys, Allowed a b) ∧ ys.Pairwise Allowed := by
    induction ys generalizing xs with
    | nil => simp [checkFrom]
    | cons y ys ih =>
      simp only [checkFrom, Bool.and_eq_true, List.all_eq_true, separate_iff, fresh, ih,
        List.mem_append, List.mem_cons, List.pairwise_cons]
      grind
  simp [checked, scan]

-- A node in a product can be authorized by a local, or by a field
-- of another authorized node. The permission table is single-valued
-- even though the graph can have cycles and arbitrarily many incoming
-- references. Read-only nodes without an owner permit shared aliases.
inductive Parent where
  | local (slot : UInt64)
  | field (base : Nat) (key : UInt64)

structure Environment where
  root : UInt64 → Option Nat
  owner : Nat → Option Parent

inductive Walk (env : Environment) (h : Store) : Place → Nat → Prop where
  | root {slot loc} : env.root slot = some loc → Walk env h ⟨slot, []⟩ loc
  | field {p loc n key child} : Walk env h p loc → h loc = some n →
      n.field key.toNat = some child → Walk env h ⟨p.slot, p.path ++ [key]⟩ child

inductive Authorized (env : Environment) : Place → Nat → Prop where
  | root {slot loc} : env.owner loc = some (.local slot) →
      Authorized env ⟨slot, []⟩ loc
  | field {p loc key child} : Authorized env p loc →
      env.owner child = some (.field loc key) →
      Authorized env ⟨p.slot, p.path ++ [key]⟩ child

theorem authorized_unique {env : Environment} {p q : Place} {addr : Nat}
    (a : Authorized env p addr) (b : Authorized env q addr) : p = q := by
  induction a generalizing q with
  | root own => cases b <;> grind
  | field _ own ih =>
    cases b with
    | root => grind
    | field prior same =>
      rw [own] at same
      cases same
      rw [ih prior]

theorem has_owner {env : Environment} {p : Place} {addr : Nat}
    (a : Authorized env p addr) : env.owner addr ≠ none := by
  cases a <;> grind

abbrev Snapshot := List (Option Node)

-- The callee may compute any dependent result from the complete list
-- of original values. No output is computed from a preceding output.
structure Actual where
  loan : Loan
  address : Nat
  result : Snapshot → Node

def Licensed (env : Environment) (h : Store) (a : Actual) : Prop :=
  Walk env h a.loan.place a.address ∧ (∃ node, h a.address = some node) ∧
    (Authorized env a.loan.place a.address ∨
      (a.loan.writes = false ∧ env.owner a.address = none))

def originals (h : Store) (xs : List Actual) : Snapshot :=
  xs.map (fun x => h x.address)

def prepare (old : Snapshot) (a : Actual) : Argument :=
  ⟨a.address, if a.loan.writes then some (a.result old) else none⟩

def arguments (h : Store) (xs : List Actual) : List Argument :=
  xs.map (prepare (originals h xs))

theorem licensed_compatible {env : Environment} {h : Store} {a b : Actual}
    (left : Licensed env h a) (right : Licensed env h b)
    (allow : Allowed a.loan b.loan) (old : Snapshot) :
    Compatible (prepare old a) (prepare old b) := by
  intro same
  change a.address = b.address at same
  have both : a.loan.writes = false ∧ b.loan.writes = false := by
    rcases left.2.2 with ax | ⟨shared, free⟩ <;>
      rcases right.2.2 with bx | ⟨readOnly, unowned⟩
    · have eq := authorized_unique ax (same.symm ▸ bx)
      apply allow
      rw [eq]
      exact ⟨rfl, _, List.prefix_refl _, List.prefix_refl _⟩
    · exact (has_owner ax (same.symm ▸ unowned)).elim
    · exact (has_owner bx (same ▸ free)).elim
    · exact ⟨shared, readOnly⟩
  simp [prepare, both]

theorem call_permissions (env : Environment) (h : Store) (xs : List Actual)
    (live : ∀ a ∈ xs, Licensed env h a) (ok : checked (xs.map Actual.loan) = true) :
    (arguments h xs).Pairwise Compatible := by
  have safe := ((check_iff _).mp ok).2
  rw [List.pairwise_map] at safe
  rw [arguments, List.pairwise_map]
  generalize originals h xs = old
  induction xs with
  | nil => simp
  | cons x xs ih =>
    obtain ⟨sep, tail⟩ := List.pairwise_cons.mp safe
    have rest : ∀ a ∈ xs, Licensed env h a :=
      fun a m => live a (List.mem_cons_of_mem _ m)
    apply List.pairwise_cons.mpr
    exact ⟨fun y mem => licensed_compatible (live x List.mem_cons_self) (rest y mem)
      (sep y mem) old, ih rest (by simp [check_iff] at ok ⊢; grind) tail⟩

-- Source obligations are expressed solely in terms of the entry
-- graph and the callee's dependent results, before any publication.
def Writes (h : Store) (xs : List Actual) (i : Nat) (v : Node) : Prop :=
  ∃ a ∈ xs, a.address = i ∧ a.loan.writes = true ∧ a.result (originals h xs) = v

def Unchanged (h : Store) (xs : List Actual) (i : Nat) := ¬ ∃ v, Writes h xs i v

structure Obligations (rel : Relation) (h : Store) (xs : List Actual) : Prop where
  outside : ∀ i v, Writes h xs i v → ∀ k j, v.field k = some j → Unchanged h xs j →
    ∃ w, h j = some w ∧ rel v.payload k w.payload
  between : ∀ i v, Writes h xs i v → ∀ k j, v.field k = some j → ∀ w, Writes h xs j w →
    rel v.payload k w.payload
  incoming : ∀ i v, Unchanged h xs i → h i = some v → ∀ k j, v.field k = some j →
    ∀ w, Writes h xs j w → rel v.payload k w.payload

private theorem writes_iff (h : Store) (xs : List Actual) (i : Nat) (v : Node) :
    Writes h xs i v ↔ ∃ a ∈ arguments h xs, a.target = i ∧ a.replacement = some v := by
  simp only [Writes, arguments, List.mem_map]
  constructor
  · rintro ⟨a, mem, atLoc, write, result⟩
    exact ⟨_, ⟨a, mem, rfl⟩, atLoc, by simp [prepare, write, result]⟩
  · rintro ⟨_, ⟨a, mem, rfl⟩, atLoc, out⟩
    refine ⟨a, mem, atLoc, ?_⟩
    cases write : a.loan.writes <;> simp_all [prepare]

theorem unchanged_iff (h : Store) (xs : List Actual) (i : Nat) :
    Unchanged h xs i ↔ ¬ Changes (arguments h xs) i := by
  simp only [Unchanged, writes_iff, Changes]
  grind

theorem frame_preserved {h : Store} {xs : List Actual} {i : Nat}
    (keep : Unchanged h xs i) : publish h (arguments h xs) i = h i := by
  have stable := (unchanged_iff h xs i).mp keep
  generalize arguments h xs = args at stable ⊢
  induction args with
  | nil => rfl
  | cons a tail ih =>
    have rest : ¬ Changes tail i := by
      rintro ⟨b, mem, eq, out⟩
      exact stable ⟨b, List.mem_cons_of_mem _ mem, eq, out⟩
    cases value : a.replacement with
    | none => simp [publish, value, ih rest]
    | some v =>
      have ne : a.target ≠ i :=
        fun eq => stable ⟨a, List.mem_cons_self, eq, v, value⟩
      simp [publish, value, ne, ih rest]

theorem applied {h : Store} {xs : List Actual} {i : Nat} {v : Node}
    (loans : (arguments h xs).Pairwise Compatible) (write : Writes h xs i v) :
    publish h (arguments h xs) i = some v := by
  obtain ⟨a, mem, rfl, result⟩ := (writes_iff h xs i v).mp write
  rw [call_result loans mem, result]
  rfl

theorem obligations_iff (rel : Relation) (h : Store) (xs : List Actual)
    (loans : (arguments h xs).Pairwise Compatible) :
    CallChecks rel h (arguments h xs) ↔ Obligations rel h xs := by
  constructor
  · rintro ⟨out, incoming⟩
    constructor
    · intro i v write k j edge stable
      obtain ⟨a, mem, _, result⟩ := (writes_iff ..).mp write
      rw [← frame_preserved stable]
      exact out a mem v result k j edge
    · intro i v write k j edge w other
      obtain ⟨a, mem, _, result⟩ := (writes_iff ..).mp write
      obtain ⟨z, hit, ok⟩ := out a mem v result k j edge
      rw [applied loans other] at hit
      cases hit
      exact ok
    · intro i v fixed found k j edge w other
      have hit : Changes (arguments h xs) j :=
        by
          obtain ⟨a, mem, eq, result⟩ := (writes_iff ..).mp other
          exact ⟨a, mem, eq, w, result⟩
      obtain ⟨z, read, ok⟩ := incoming i ((unchanged_iff ..).mp fixed) v found k j edge hit
      rw [applied loans other] at read
      cases read
      exact ok
  · intro checks
    constructor
    · intro a mem v result k j edge
      have write := (writes_iff h xs a.target v).mpr ⟨a, mem, rfl, result⟩
      by_cases modified : ∃ w, Writes h xs j w
      · obtain ⟨w, other⟩ := modified
        exact ⟨w, applied loans other, checks.between _ v write k j edge w other⟩
      · rw [frame_preserved (show Unchanged h xs j from modified)]
        exact checks.outside _ v write k j edge modified
    · intro i stable v source k j edge changed
      obtain ⟨a, mem, loc, w, result⟩ := changed
      have write := (writes_iff h xs j w).mpr ⟨a, mem, loc, result⟩
      exact ⟨w, applied loans write,
        checks.incoming i v ((unchanged_iff ..).mpr stable) source k j edge w write⟩

theorem dependent_call (env : Environment) (h : Store) (xs : List Actual)
    (rel : Relation) (valid : Valid rel h)
    (live : ∀ a ∈ xs, Licensed env h a) (ok : checked (xs.map Actual.loan) = true) :
    let after := publish h (arguments h xs)
    (Valid rel after ↔ Obligations rel h xs) ∧
    (∀ i, Unchanged h xs i → after i = h i) ∧
    (∀ a ∈ xs, if a.loan.writes then
       a.loan.saved = a.loan.current ∧ after a.address = some (a.result (originals h xs))
      else after a.address = h a.address) := by
  have loans := call_permissions env h xs live ok
  refine ⟨(call_valid_iff valid loans).trans (obligations_iff rel h xs loans),
    fun _ fixed => frame_preserved fixed, ?_⟩
  intro a mem
  have result := call_result (h := h) loans (List.mem_map_of_mem mem)
  have fresh := ((check_iff _).mp ok).1 a.loan (List.mem_map_of_mem mem)
  cases write : a.loan.writes with
  | false => simpa [prepare, write, Option.or] using result
  | true =>
    simp only [ite_true]
    exact ⟨fresh write, by simpa [prepare, write, Option.or] using result⟩

-- A ContractLoan stores an offset and length in the append-only path
-- pool. The loop stops at the first differing word or the shorter path,
-- whichever comes first. Failed reads are rejected, as in separate_loans.
structure Slice where
  first : UInt64
  count : UInt64

def Stored (pool : List UInt64) (span : Slice) (xs : List UInt64) :=
  ∃ pre post, pool = (pre ++ xs) ++ post ∧ pre.length = span.first.toNat ∧
    xs.length = span.count.toNat ∧ pool.length ≤ UInt64.size

def poolRead (pool : List UInt64) (first : UInt64) (i : Nat) :=
  pool[(first + UInt64.ofNat i).toNat]?

theorem stored_word {pool : List UInt64} {span : Slice} {xs : List UInt64}
    (ok : Stored pool span xs) (i : Nat) (bound : i < xs.length) :
    poolRead pool span.first i = some xs[i] := by
  rcases ok with ⟨pre, post, rfl, offset, _, fits⟩
  have index : (span.first + UInt64.ofNat i).toNat = pre.length + i := by
    simp only [List.length_append, UInt64.size] at fits
    simp [UInt64.toNat_add]
    omega
  rw [poolRead, index, List.append_assoc, List.getElem?_append_right (by omega),
    Nat.add_sub_cancel_left, List.getElem?_append_left bound, List.getElem?_eq_getElem bound]

def scanPool (pool : List UInt64) (left right : UInt64) :
    Nat → Nat → Nat → Bool → Option Bool
  | _, 0, _, overlap => some overlap
  | _, _ + 1, 0, overlap => some overlap
  | i, n + 1, m + 1, overlap =>
    if !overlap then some overlap
    else do
      let x ← poolRead pool left i
      let y ← poolRead pool right i
      scanPool pool left right (i + 1) n m (update_shared_prefix overlap x y)

private theorem scan_words (pool : List UInt64) (left right : UInt64)
    (xs ys : List UInt64) (i : Nat) (overlap : Bool)
    (l : ∀ j (h : j < xs.length), poolRead pool left (i + j) = some xs[j])
    (r : ∀ j (h : j < ys.length), poolRead pool right (i + j) = some ys[j]) :
    scanPool pool left right i xs.length ys.length overlap = some (sameBranch overlap xs ys) := by
  induction xs generalizing i ys overlap with
  | nil => rfl
  | cons x xs ih =>
    cases ys with
    | nil => rfl
    | cons y ys =>
      cases overlap with
      | false => rfl
      | true =>
        have headL : poolRead pool left i = some x := l 0 (by simp)
        have headR : poolRead pool right i = some y := r 0 (by simp)
        simp only [List.length_cons, scanPool, headL, headR, sameBranch]
        apply ih
        · intro j h
          rw [Nat.add_right_comm]
          exact l (j + 1) (by simpa using h)
        · intro j h
          rw [Nat.add_right_comm]
          exact r (j + 1) (by simpa using h)

def separateSlices (pool : List UInt64) (left right : Slice) (prior next : Loan) :=
  let compete := update_competes prior.place.slot next.place.slot prior.writes next.writes
  scanPool pool left.first right.first 0 left.count.toNat right.count.toNat compete == some false

theorem pooled_check (pool : List UInt64) (left right : Slice) (prior next : Loan)
    (l : Stored pool left prior.place.path) (r : Stored pool right next.place.path) :
    separateSlices pool left right prior next = true ↔ Allowed prior next := by
  have length {span xs} (h : Stored pool span xs) : span.count.toNat = xs.length := by
    rcases h with ⟨_, _, _, _, e, _⟩
    exact e.symm
  rw [← separate_iff]
  have reads (overlap : Bool) := scan_words pool left.first right.first
    prior.place.path next.place.path 0 overlap
    (fun j h => by simpa using stored_word l j h)
    (fun j h => by simpa using stored_word r j h)
  simp [separateSlices, length l, length r, reads, separates]

abbrev Row := Slice × Actual

def checkSlices (pool : List UInt64) (prior : List Row) : List Row → Bool
  | [] => true
  | next :: rest =>
    snapshot next.2.loan &&
      prior.all (fun x => separateSlices pool x.1 next.1 x.2.loan next.2.loan) &&
      checkSlices pool (prior ++ [next]) rest

def storedRows (pool : List UInt64) (rows : List Row) :=
  ∀ x ∈ rows, Stored pool x.1 x.2.loan.place.path

theorem pooled_loans (pool : List UInt64) (rows : List Row)
    (stored : storedRows pool rows) :
    checkSlices pool [] rows = checked ((rows.map Prod.snd).map Actual.loan) := by
  let get := fun x : Row => x.2.loan
  suffices ∀ (xs ys : List Row), storedRows pool xs → storedRows pool ys →
      checkSlices pool xs ys = checkFrom (xs.map get) (ys.map get) by
    simpa [checked, List.map_map, get, Function.comp_def] using
      this [] rows (by simp [storedRows]) stored
  intro xs ys
  induction ys generalizing xs with
  | nil => intros; rfl
  | cons y ys ih =>
    intro prior rest
    have head := rest y List.mem_cons_self
    have tail : storedRows pool ys := fun x m => rest x (List.mem_cons_of_mem _ m)
    have extend : storedRows pool (xs ++ [y]) := by
      intro x m
      rcases List.mem_append.mp m with mem | mem
      · exact prior x mem
      · obtain rfl := List.mem_singleton.mp mem
        exact head
    have step : xs.all (fun x => separateSlices pool x.1 y.1 x.2.loan y.2.loan) =
        (xs.map get).all (fun x => separates x (get y)) := by
      apply Bool.eq_iff_iff.mpr
      simp only [List.all_map, List.all_eq_true, Function.comp_def, get, separate_iff]
      apply forall_congr'
      intro x
      apply forall_congr'
      intro mem
      exact pooled_check pool x.1 y.1 _ _ (prior x mem) head
    simp only [checkSlices, List.map_cons, checkFrom, ih _ extend tail, step,
      List.map_append, List.map_nil]
    rfl

-- The permission certificate is checked against graph edges, including
-- all intermediate targets. It is a heap-side obligation, not evidence
-- that the source prover already constructs this table.
abbrev Cursor := Option (Nat × Bool)

def firstCursor (env : Environment) (slot : UInt64) : Cursor := do
  let i ← env.root slot
  let first := match env.owner i with
    | some (.local key) => key == slot
    | _ => false
  return (i, first)

def advance (env : Environment) (h : Store) (cursor : Cursor) (key : UInt64) : Cursor := do
  let (loc, allowed) ← cursor
  let parent ← h loc
  let child ← parent.field key.toNat
  let own := match env.owner child with
    | some (.field src part) => src == loc && part == key
    | _ => false
  return (child, allowed && own)

def verifyPath (env : Environment) (h : Store) (p : Place) : Cursor :=
  p.path.foldl (advance env h) (firstCursor env p.slot)

def verifyLoan (env : Environment) (h : Store) (a : Actual) : Bool :=
  match verifyPath env h a.loan.place with
  | none => false
  | some (loc, allowed) =>
    loc == a.address && (h loc).isSome &&
      (allowed || (!a.loan.writes && (env.owner loc).isNone))

def Accurate (env : Environment) (h : Store) (p : Place) (cursor : Cursor) : Prop :=
  ∀ i tag, cursor = some (i, tag) →
    Walk env h p i ∧ (tag = true → Authorized env p i)

private theorem root_accurate (env : Environment) (h : Store) (slot : UInt64) :
    Accurate env h ⟨slot, []⟩ (firstCursor env slot) := by
  intro i tag hit
  cases e : env.root slot with
  | none => simp [firstCursor, e] at hit
  | some j =>
    simp [firstCursor, e] at hit
    obtain ⟨rfl, rfl⟩ := hit
    refine ⟨.root e, ?_⟩
    intro ok
    split at ok <;> simp_all
    exact .root (by assumption)

private theorem step_accurate (env : Environment) (h : Store) (p : Place) (cursor : Cursor)
    (key : UInt64) (ok : Accurate env h p cursor) :
    Accurate env h ⟨p.slot, p.path ++ [key]⟩ (advance env h cursor key) := by
  intro i tag hit
  rcases cursor with _ | ⟨loc, allowed⟩
  · cases hit
  obtain ⟨walk, authorized⟩ := ok _ _ rfl
  cases old : h loc with
  | none => simp [advance, old] at hit
  | some parent =>
    cases step : parent.field key.toNat with
    | none => simp [advance, old, step] at hit
    | some child =>
      simp [advance, old, step] at hit
      obtain ⟨rfl, rfl⟩ := hit
      refine ⟨.field walk old step, ?_⟩
      intro test
      obtain ⟨previous, now⟩ := Bool.and_eq_true _ _ |>.mp test
      apply Authorized.field (authorized previous)
      split at now <;> simp_all

theorem path_certificate (env : Environment) (h : Store) (p : Place) :
    Accurate env h p (verifyPath env h p) := by
  have fold (xs : List UInt64) (q : Place) (cur : Cursor) (start : Accurate env h q cur) :
      Accurate env h ⟨q.slot, q.path ++ xs⟩ (xs.foldl (advance env h) cur) := by
    induction xs generalizing q cur with
    | nil => simpa using start
    | cons x xs ih =>
      simpa using ih _ _ (step_accurate env h q cur x start)
  exact fold p.path _ _ (root_accurate env h p.slot)

theorem loan_certificate (env : Environment) (h : Store) (a : Actual)
    (ok : verifyLoan env h a = true) : Licensed env h a := by
  cases result : verifyPath env h a.loan.place with
  | none => simp [verifyLoan, result] at ok
  | some c =>
    obtain ⟨loc, tag⟩ := c
    have read := path_certificate env h a.loan.place loc tag result
    simp [verifyLoan, result, Option.isSome_iff_exists] at ok
    obtain ⟨⟨rfl, live⟩, authorized | free⟩ := ok
    · exact ⟨read.1, live, .inl (read.2 authorized)⟩
    · exact ⟨read.1, live, .inr free⟩

def certified (env : Environment) (h : Store) (pool : List UInt64) (rows : List Row) :=
  checkSlices pool [] rows && rows.all (fun row => verifyLoan env h row.2)

theorem checked_call (env : Environment) (h : Store) (pool : List UInt64)
    (rows : List Row) (rel : Relation) (valid : Valid rel h)
    (stored : storedRows pool rows) (certificate : certified env h pool rows = true) :
    let xs := rows.map Prod.snd
    let after := publish h (arguments h xs)
    (arguments h xs).Pairwise Compatible ∧
    (Valid rel after ↔ Obligations rel h xs) ∧
    (∀ i, Unchanged h xs i → after i = h i) ∧
    (∀ a ∈ xs, if a.loan.writes then
       a.loan.saved = a.loan.current ∧ after a.address = some (a.result (originals h xs))
      else after a.address = h a.address) := by
  simp only [certified, Bool.and_eq_true, pooled_loans pool rows stored,
    List.all_eq_true] at certificate
  have live : ∀ a ∈ rows.map Prod.snd, Licensed env h a := by
    intro a mem
    obtain ⟨row, member, rfl⟩ := List.mem_map.mp mem
    exact loan_certificate env h _ (certificate.2 row member)
  exact ⟨call_permissions env h _ live certificate.1,
    dependent_call env h _ rel valid live certificate.1⟩

-- Existentially snapshot the entire dependent context. Facts about
-- the old values cannot be used as facts about replacements. This
-- characterization mentions neither the publication order nor publish.
def PostCall (pre : Store → Prop) (xs : List Actual) (after : Store) :=
  ∃ old, pre old ∧ (∀ i, Unchanged old xs i → after i = old i) ∧
    (∀ i v, Writes old xs i v → after i = some v)

theorem snapshot_havoc (env : Environment) (pool : List UInt64) (rows : List Row)
    (stored : storedRows pool rows) (pre : Store → Prop)
    (evidence : ∀ old, pre old → certified env old pool rows = true) (after : Store) :
    let xs := rows.map Prod.snd
    PostCall pre xs after ↔ ∃ old, pre old ∧ after = publish old (arguments old xs) := by
  let xs := rows.map Prod.snd
  have permissions (old : Store) (h : pre old) : (arguments old xs).Pairwise Compatible := by
    have cert := evidence old h
    simp only [certified, Bool.and_eq_true, pooled_loans pool rows stored,
      List.all_eq_true] at cert
    apply call_permissions env old xs _ cert.1
    intro a mem
    obtain ⟨r, hr, rfl⟩ := List.mem_map.mp mem
    exact loan_certificate _ _ _ (cert.2 r hr)
  constructor
  · rintro ⟨old, known, keep, change⟩
    refine ⟨old, known, ?_⟩
    funext i
    by_cases changed : ∃ v, Writes old xs i v
    · obtain ⟨v, write⟩ := changed
      exact (change i v write).trans (applied (permissions old known) write).symm
    · exact (keep i changed).trans (frame_preserved (show Unchanged old xs i from changed)).symm
  · rintro ⟨old, known, rfl⟩
    exact ⟨old, known, fun _ keep => frame_preserved keep,
      fun _ _ write => applied (permissions old known) write⟩

theorem stale_alias_rejected (xs : List Actual) (pre : Store → Prop) (i : Nat)
    (oldValue : Node) (replaced : ∀ old, pre old → ∃ v, Writes old xs i v ∧ v ≠ oldValue)
    (after : Store) (post : PostCall pre xs after) :
    after i ≠ some oldValue := by
  obtain ⟨old, known, _, changed⟩ := post
  obtain ⟨v, write, different⟩ := replaced old known
  rw [changed i v write]
  exact fun eq => different (Option.some.inj eq)

theorem overlapping_write_rejected (a b : Loan) (rest : List Loan)
    (conflict : SharesLeaf a.place b.place) (writes : a.writes = true ∨ b.writes = true)
    (later : b ∈ rest) : checked (a :: rest) = false := by
  apply Bool.eq_false_iff.mpr
  intro h
  have both := (List.pairwise_cons.mp ((check_iff _).mp h).2).1 b later conflict
  grind

/-!
The typed mutable-place calculus uses binary products. Its field paths
encode the corresponding zero-based child ordinals. The following
bridge checks both the swap step in that calculus and agreement of the
two projected values with heap publication, allowing arbitrary linear
payloads and arbitrary surrounding heap dependencies.
-/
open Vesper.Metatheory.Places Vesper.TypedPlaceRefinements Vesper.StrongUpdate.Graph

def pathWords (p : Path) : List UInt64 :=
  p.map fun second => if second then 1 else 0

theorem path_prefix (p q : Path) : pathWords p <+: pathWords q ↔ Pre p q := by
  induction p generalizing q with
  | nil => simp [Pre, pathWords]
  | cons x p ih =>
    cases q with
    | nil => simp [Pre, pathWords]
    | cons y q =>
      cases x <;> cases y <;> simp [Pre, pathWords] at ih ⊢ <;> exact ih q

def swapLoan (slot : UInt64) (p : Path) (saved current : Version) : Loan :=
  ⟨⟨slot, pathWords p⟩, true, saved, current⟩

theorem typed_separation (slot : UInt64) (p q : Path) (ps pc qs qc : Version) :
    separates (swapLoan slot p ps pc) (swapLoan slot q qs qc) = true ↔ ¬ Ovl p q := by
  simp only [separates, Bool.not_eq_true', ← Bool.not_eq_true, prefix_check,
    swapLoan, path_prefix, Ovl]
  simp [update_competes, Id.run, pure]

-- This callback reads a positional entry value, irrespective of the
-- contents of the other output. A missing entry cannot pass verifyLoan.
def otherValue (index : Nat) (old : Snapshot) : Node :=
  ((old[index]?).getD none).getD ⟨0, fun _ => none⟩

def swapArgs (slot : UInt64) (p q : Path) (ps pc qs qc : Version) (i j : Nat)
    (left right : Slice) : List Row :=
  [(left, ⟨swapLoan slot p ps pc, i, otherValue 1⟩),
   (right, ⟨swapLoan slot q qs qc, j, otherValue 0⟩)]

theorem swap_permission (pool : List UInt64) (slot : UInt64) (p q : Path)
    (ps pc qs qc : Version) (i j : Nat) (left right : Slice)
    (packed : storedRows pool (swapArgs slot p q ps pc qs qc i j left right)) :
    checkSlices pool [] (swapArgs slot p q ps pc qs qc i j left right) = true ↔
      ps = pc ∧ qs = qc ∧ ¬ Ovl p q := by
  rw [pooled_loans pool _ packed]
  simp [swapArgs, checked, checkFrom, snapshot, version_iff, typed_separation]
  simp [swapLoan]

theorem checked_heap_swap {root field : Ty} (env : Environment)
    (h : StrongUpdate.Graph.Store) (rel : Relation) (valid : Valid rel h)
    (pool : List UInt64) (slot : UInt64) (p q : Path)
    (ps pc qs qc : Version) (i j : Nat) (left right : Slice)
    (packed : storedRows pool (swapArgs slot p q ps pc qs qc i j left right))
    (cert : certified env h pool (swapArgs slot p q ps pc qs qc i j left right) = true)
    (validP : root.at p = some field) (validQ : root.at q = some field)
    (P : TypedValue root → Prop) (before : TypedValue root) (pre : P before)
    (unique : ∀ resource, before.val.cnt resource ≤ 1) {next : Nat}
    (fresh : before.val.allLt next) (represent : Val → Node)
    (initP : h i = some (represent (before.val.at p)))
    (initQ : h j = some (represent (before.val.at q))) :
    let xs := (swapArgs slot p q ps pc qs qc i j left right).map Prod.snd
    let after := publish h (arguments h xs)
    let value := swapValues p q validP validQ before
    (Valid rel after ↔ Obligations rel h xs) ∧
      after i = some (represent (value.val.at p)) ∧
      after j = some (represent (value.val.at q)) ∧
      (∀ k, k ≠ i → k ≠ j → after k = h k) ∧
      RefinementPlaces.Post (pairedLens p q validP validQ)
        (fun w => ((valueLens q validQ).1 w, (valueLens p validP).1 w)) P value ∧
      (∀ resource, value.val.cnt resource ≤ 1 ∧
        value.val.cnt resource = before.val.cnt resource) ∧ value.val.allLt next := by
  have checkedPaths := (Bool.and_eq_true _ _).mp cert |>.1
  have apart := ((swap_permission pool slot p q ps pc qs qc i j left right packed).mp checkedPaths).2.2
  obtain ⟨_, graph, frame, returned⟩ := checked_call env h pool _ rel valid packed cert
  obtain ⟨post, balance, fresh'⟩ :=
    swap_refinement_and_ownership p q validP validQ apart P before pre unique fresh
  have pair := (paired_lens_lawful p q validP validQ apart).1 before
    ((valueLens q validQ).1 before, (valueLens p validP).1 before)
  have fst : (swapValues p q validP validQ before).val.at p = before.val.at q :=
    congrArg (fun x => x.1.val) pair
  have snd : (swapValues p q validP validQ before).val.at q = before.val.at p :=
    congrArg (fun x => x.2.val) pair
  refine ⟨graph, ?_, ?_, ?_, post, fun resource =>
    ⟨balance resource, swap_preserves_every_identity p q validP validQ apart before resource⟩, fresh'⟩
  · rw [fst]
    have leftHit := returned ⟨swapLoan slot p ps pc, i, otherValue 1⟩ (by simp [swapArgs])
    simpa [swapLoan, originals, swapArgs, otherValue, initQ] using leftHit.2
  · rw [snd]
    have rightHit := returned ⟨swapLoan slot q qs qc, j, otherValue 0⟩ (by simp [swapArgs])
    simpa [swapLoan, originals, swapArgs, otherValue, initP] using rightHit.2
  · intro k neI neJ
    apply frame k
    simp [Unchanged, Writes, swapArgs, neI.symm, neJ.symm]

theorem checked_swap_step {root field : Ty}
    (pool : List UInt64) (slot : UInt64) (p q : Path)
    (ps pc qs qc : Version) (i j : Nat) (left right : Slice)
    (packed : storedRows pool (swapArgs slot p q ps pc qs qc i j left right))
    (ok : checkSlices pool [] (swapArgs slot p q ps pc qs qc i j left right) = true)
    (validP : root.at p = some field) (validQ : root.at q = some field)
    (before : TypedValue root) (program : Prog) (fiber : Fiber)
    (store : Metatheory.Places.Store) (older : List Frame) (frame : Frame) (rest : List Stmt)
    (running : fiber.susp = false) (stack : fiber.stack = older ++ [frame])
    (code : frame.code = .swap ⟨.own slot.toNat, p⟩ ⟨.own slot.toNat, q⟩ :: rest)
    (atLocal : frame.get slot.toNat = before.val) :
    let after := (({ frame with code := rest } : Frame).wr slot.toNat p
      ((frame.get slot.toNat).at q)).wr slot.toNat q ((frame.get slot.toNat).at p)
    FStep program fiber store { fiber with stack := older ++ [after] } store [] ∧
      after.get slot.toNat = (swapValues p q validP validQ before).val ∧
      ∀ resource, (after.get slot.toNat).cnt resource = before.val.cnt resource := by
  have apart := ((swap_permission pool slot p q ps pc qs qc i j left right packed).mp ok).2.2
  refine ⟨own_swap_operational_step program fiber store older frame rest slot.toNat p q
    running stack code, ?_⟩
  rw [atLocal, frame_swap_matches_lens { frame with code := rest } slot.toNat p q
    validP validQ before atLocal]
  exact ⟨rfl, swap_preserves_every_identity p q validP validQ apart before⟩

end Vesper.UpdateCorrespondence
