import QueueExtracted
import FiberLease

namespace Vesper.QueueCorrespondence

def Live (s : SchedulerState) (xs : List ReadyEntry) : Prop :=
  ∃ pre, s.ready.toList = pre ++ xs ∧ s.ready_head.toNat = pre.length ∧ s.ready.size < 2^64

theorem initial : Live scheduler_new [] := by
  exact ⟨[], rfl, rfl, by decide⟩

variable (s : SchedulerState) (xs : List ReadyEntry)

theorem push (h : Live s xs) (room : s.ready.size + 1 < 2^64) (e : ReadyEntry) :
    Live {s with ready := s.ready.push e} (xs ++ [e]) := by
  obtain ⟨pre, eq, hd, _⟩ := h
  exact ⟨pre, by simp [eq], hd, by simpa using room⟩

theorem spawn (h : Live s xs) (room : s.ready.size + 1 < 2^64) (id : UInt64) :
    Live (scheduler_spawn s id).2 (xs ++ [⟨id, .Start⟩]) :=
  push s xs h room _

theorem yielded (h : Live s xs) (room : s.ready.size + 1 < 2^64) (id : UInt64) :
    Live (scheduler_apply_step s (.Yield id)).2 (xs ++ [⟨id, .Yield⟩]) :=
  push s xs h room _

theorem io (h : Live s xs) (room : s.ready.size + 1 < 2^64) (id : UInt64)
    (ok : Bool) (bytes : UInt64) (errno : UInt32) :
    Live (scheduler_enqueue_io s id ok bytes errno).2
      (xs ++ [⟨id, if ok then .IoOk bytes else .IoErr errno⟩]) := by
  simp only [scheduler_enqueue_io, «$block_scheduler_enqueue_io_0», decide_eq_true_eq]
  split <;> cases ok <;> exact push s xs h room _

theorem read (pre : List ReadyEntry) (e : ReadyEntry) (i : UInt64)
    (eq : s.ready.toList = pre ++ e :: xs) (idx : i.toNat = pre.length) :
    ready_at s.ready i = e := by
  have row : s.ready[i.toNat]? = some e := by
    rw [← Array.getElem?_toList, eq, idx]
    simp
  simp only [ready_at, «$block_ready_at_0», row]
  rfl

theorem narrow (n : Nat) (small : n < 2^64) : n.toUInt64.toNat = n :=
  Nat.mod_eq_of_lt small

theorem empty (h : Live s []) : scheduler_pop_ready s = (none,s) := by
  obtain ⟨pre, eq, hd, bound⟩ := h
  have size := congrArg List.length eq
  simp at size
  have done : s.ready_head ≥ s.ready.size.toUInt64 := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le, hd, narrow _ bound, size]
    exact Nat.le_refl _
  simp only [scheduler_pop_ready, «$block_scheduler_pop_ready_0», decide_eq_true_eq, done, ↓reduceIte]
  rfl

theorem pop (e : ReadyEntry) (h : Live s (e :: xs)) :
    (scheduler_pop_ready s).1 = some e ∧ Live (scheduler_pop_ready s).2 xs := by
  obtain ⟨pre, eq, hd, bound⟩ := h
  have size := congrArg List.length eq
  simp at size
  have more : ¬s.ready_head ≥ s.ready.size.toUInt64 := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le, hd, narrow _ bound]
    omega
  have next : (s.ready_head+1).toNat = pre.length+1 := by
    rw [UInt64.toNat_add, hd, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  simp only [scheduler_pop_ready, «$block_scheduler_pop_ready_0», decide_eq_true_eq, more,
    ↓reduceIte, «$block_scheduler_pop_ready_2», «$block_scheduler_pop_ready_3», read s xs pre e _ eq hd]
  split
  · rename_i last
    have finish := congrArg UInt64.toNat (beq_iff_eq.mp last)
    rw [next, narrow _ bound] at finish
    have nil : xs = [] := List.length_eq_zero_iff.mp (by omega)
    subst xs
    exact ⟨rfl, [], rfl, rfl, by simp [«$block_scheduler_pop_ready_5»]⟩
  · refine ⟨rfl, pre ++ [e], ?_, ?_, bound⟩
    · change s.ready.toList = _
      simp [eq]
    · simpa using next

def cancelled (e : ReadyEntry) : ReadyEntry := {e with event := .Cancelled}

def mark (i : UInt64) (s : SchedulerState) : SchedulerState :=
  {s with ready := s.ready.setIfInBounds i.toNat (cancelled (ready_at s.ready i))}

theorem mark_head (pre : List ReadyEntry) (e : ReadyEntry) (i : UInt64)
    (eq : s.ready.toList = pre ++ e :: xs) (idx : i.toNat = pre.length) :
    (mark i s).ready.toList = (pre ++ [cancelled e]) ++ xs := by
  unfold mark
  rw [read s xs pre e i eq idx]
  simp only [Array.toList_setIfInBounds, eq, idx, List.set_append_right _ _ (Nat.le_refl _),
    Nat.sub_self, List.set_cons_zero, List.append_assoc, List.singleton_append]

noncomputable def loop (fuel : Nat) (n i c : UInt64) (s : SchedulerState) :=
  «$block_scheduler_cancel_all_1$fuel» (m := Option) fuel n i c s

theorem advance (n i c : UInt64) (more : i < n) (fuel : Nat) :
    loop (fuel+3) n i c s = loop fuel n (i+1) (c+1) (mark i s) := by
  simp only [loop, «$block_scheduler_cancel_all_1$fuel», decide_eq_true_eq, more, ↓reduceIte,
    «$block_scheduler_cancel_all_2$fuel», «$block_scheduler_cancel_all_4$fuel»]
  rfl

theorem finish (n c : UInt64) (fuel : Nat) :
    loop (fuel+2) n n c s = some (c,s) := by
  simp only [loop, «$block_scheduler_cancel_all_1$fuel», decide_eq_true_eq, show ¬n < n from Nat.lt_irrefl n.toNat,
    ↓reduceIte, «$block_scheduler_cancel_all_3$fuel»]
  rfl

theorem cancel_suffix (fuel : Nat) (n i c : UInt64) (pre : List ReadyEntry)
    (eq : s.ready.toList = pre ++ xs) (idx : i.toNat = pre.length) (size : n.toNat = s.ready.size) :
    loop (fuel + 3*xs.length + 2) n i c s =
      some (c + xs.length.toUInt64, {s with ready := (pre ++ xs.map cancelled).toArray}) := by
  induction xs generalizing s i c pre with
  | nil =>
    have last : i = n := UInt64.toNat_inj.mp (by
      have len := congrArg List.length eq
      simp at len
      omega)
    subst i
    simp only [List.length_nil, Nat.mul_zero, Nat.add_zero, finish, List.map_nil, ← eq]
    simp
  | cons e es ih =>
    have len := congrArg List.length eq
    simp at len
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next : (i+1).toNat = (pre ++ [cancelled e]).length := by
      have bound := n.toNat_lt
      rw [UInt64.toNat_add, idx, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
      simp
    have rest := ih (mark i s) (i+1) (c+1) _ (mark_head s es pre e i eq idx) next
      (by simp [mark, size])
    rw [List.length_cons, show fuel + 3*(es.length+1) + 2 = fuel + 3*es.length + 2 + 3 by omega,
      advance s n i c more, rest]
    simp [mark, UInt64.add_assoc, UInt64.add_comm]

theorem cancel_all (h : Live s xs) (fuel : Nat) :
    ∃ after, «scheduler_cancel_all$fuel» (m := Option) (fuel + 3*xs.length + 4) s =
        some (xs.length.toUInt64, after) ∧ Live after (xs.map cancelled) := by
  obtain ⟨pre, eq, hd, bound⟩ := h
  refine ⟨{s with ready := (pre ++ xs.map cancelled).toArray}, ?_, pre, by simp, hd, ?_⟩
  · have proof := cancel_suffix s xs fuel _ _ 0 pre eq hd (narrow _ bound)
    rw [UInt64.zero_add] at proof
    simp only [«scheduler_cancel_all$fuel», «$block_scheduler_cancel_all_0$fuel»]
    exact proof
  · have len := congrArg List.length eq
    simp at len
    simp [← len, bound]

theorem short_suffix (n i c : UInt64) (pre : List ReadyEntry)
    (eq : s.ready.toList = pre ++ xs) (idx : i.toNat = pre.length) (size : n.toNat = s.ready.size)
    (fuel : Nat) (short : fuel < 3*xs.length + 2) : loop fuel n i c s = none := by
  induction xs generalizing s i c pre fuel with
  | nil =>
    have last : i = n := UInt64.toNat_inj.mp (by
      have len := congrArg List.length eq
      simp at len
      omega)
    subst i
    match fuel with
    | 0 => rfl
    | 1 =>
      simp only [loop, «$block_scheduler_cancel_all_1$fuel», decide_eq_true_eq,
        show ¬n < n from Nat.lt_irrefl n.toNat, ↓reduceIte]
      rfl
    | _+2 => simp at short; omega
  | cons e es ih =>
    have len := congrArg List.length eq
    simp at len
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    match fuel with
    | 0 => rfl
    | 1 | 2 =>
      simp only [loop, «$block_scheduler_cancel_all_1$fuel», decide_eq_true_eq, more,
        ↓reduceIte, «$block_scheduler_cancel_all_2$fuel», «$block_scheduler_cancel_all_4$fuel»]
      rfl
    | k+3 =>
      rw [advance s n i c more]
      have next : (i+1).toNat = (pre ++ [cancelled e]).length := by
        have bound := n.toNat_lt
        rw [UInt64.toNat_add, idx, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
        simp
      exact ih (mark i s) (i+1) (c+1) _ (mark_head s es pre e i eq idx) next
        (by simp [mark, size]) k (by simp only [List.length_cons] at short; omega)

theorem cancel_short (h : Live s xs) (fuel : Nat) (short : fuel < 3*xs.length + 4) :
    «scheduler_cancel_all$fuel» (m := Option) fuel s = none := by
  obtain ⟨pre, eq, hd, bound⟩ := h
  match fuel with
  | 0 | 1 => rfl
  | k+2 =>
    simp only [«scheduler_cancel_all$fuel», «$block_scheduler_cancel_all_0$fuel»]
    exact short_suffix s xs _ _ 0 pre eq hd (narrow _ bound) k (by omega)

open FiberLease.Worker
inductive Ready (α : Type) where
  | spawn | yielded | io (data : α) (ok : Bool) (bytes : UInt64) (errno : UInt32)

def Ready.entry (id : UInt64) : Ready α → ReadyEntry
  | .spawn => ⟨id, .Start⟩
  | .yielded => ⟨id, .Yield⟩
  | .io _ ok bytes errno => ⟨id, if ok then .IoOk bytes else .IoErr errno⟩

def Ready.enqueue (id : UInt64) (q : SchedulerState) : Ready α → SchedulerState
  | .spawn => (scheduler_spawn q id).2
  | .yielded => (scheduler_apply_step q (.Yield id)).2
  | .io _ ok bytes errno => (scheduler_enqueue_io q id ok bytes errno).2

def Ready.pending (tags : Operation → UInt32) : Ready α → Option UInt32
  | .spawn => none
  | .yielded => some (tags .yieldOp)
  | .io .. => some (tags .readOp)

def Ready.wake : Ready α → Wake α
  | .spawn => .start
  | .yielded => .yielded
  | .io data .. => .io data

def Ready.point : Ready α → CancelPoint
  | .spawn => .beforeStart
  | .yielded => .afterYield
  | .io .. => .duringIo

structure Owner (α β : Type) where
  continuation : β
  slot : UInt64
  original : Ready α
  wrapped : Bool

def Owner.entry (o : Owner α β) : ReadyEntry :=
  if o.wrapped then cancelled (o.original.entry o.slot) else o.original.entry o.slot

def Owner.cancel (o : Owner α β) : Owner α β := {o with wrapped := true}

def Owner.event (o : Owner α β) : Wake α :=
  if o.wrapped then .cancelled o.original.wake else o.original.wake

theorem dispatch_owner (tags : Operation → UInt32) (o : Owner α β) (scope : Bool) :
    o.event.inner = o.original.wake ∧
    dispatch.validate tags (o.original.pending tags) o.event scope =
      some ⟨o.wrapped, scope, o.original.point⟩ := by
  rw [validates_exactly]
  obtain ⟨_, slot, original, wrapped⟩ := o
  cases wrapped <;> cases original <;>
    simp [Owner.event, Ready.wake, Wake.inner, Wake.wrapped, Ready.pending, Ready.point, Expected]

theorem enqueue_owner (os : List (Owner α β)) (id : UInt64) (c : β) (r : Ready α)
    (h : Live s (os.map Owner.entry)) (room : s.ready.size+1 < 2^64) :
    Live (r.enqueue id s) ((os ++ [Owner.mk c id r false]).map Owner.entry) := by
  rw [List.map_append]
  cases r with
  | spawn => exact spawn s _ h room id
  | yielded => exact yielded s _ h room id
  | io _ ok bytes errno => exact io s _ h room id ok bytes errno

theorem cancel_owners (os : List (Owner α β)) (h : Live s (os.map Owner.entry)) (fuel : Nat) :
    ∃ after, «scheduler_cancel_all$fuel» (m := Option) (fuel + 3*os.length + 4) s =
      some (os.length.toUInt64, after) ∧ Live after ((os.map Owner.cancel).map Owner.entry) := by
  have same : ∀ o : Owner α β, cancelled o.entry = o.cancel.entry := by
    intro o
    simp [Owner.entry, Owner.cancel, cancelled]
    split <;> rfl
  simpa only [List.length_map, List.map_map, Function.comp_def, same] using
    cancel_all s _ h fuel

theorem pop_owner (tags : Operation → UInt32) (o : Owner α β) (os : List (Owner α β)) (scope : Bool)
    (h : Live s ((o::os).map Owner.entry)) :
    ∃ d e, parseDispatch dispatchSource = some d ∧ (scheduler_pop_ready s).1 = some e ∧
      e.fiber_id = o.slot ∧ Live (scheduler_pop_ready s).2 (os.map Owner.entry) ∧
      o.event.inner = o.original.wake ∧
      d.validate tags (o.original.pending tags) o.event scope =
        some ⟨o.wrapped, scope, o.original.point⟩ := by
  obtain ⟨head, tail⟩ := pop s _ o.entry h
  refine ⟨dispatch, o.entry, dispatch_decoded, head, ?_, tail, dispatch_owner tags o scope⟩
  obtain ⟨_, slot, original, wrapped⟩ := o
  cases wrapped <;> cases original <;> rfl

open TableEquations

abbrev Cursor := UInt64 → UInt64 → UInt64 → SchedulerState → UInt64 × SchedulerState

-- Open only the recursive back edge. The residual function is arbitrary
-- and cannot be reached once every pending entry has been visited.
def roundTrip (rest : Cursor) : Cursor :=
  «open_$block_scheduler_cancel_all_1»
    («open_$block_scheduler_cancel_all_2» («open_$block_scheduler_cancel_all_4» rest))
    «open_$block_scheduler_cancel_all_3»

def rounds (rest : Cursor) : Nat → Cursor
  | 0 => rest
  | k+1 => roundTrip (rounds rest k)

theorem round_more (rest : Cursor) (n i c : UInt64) (more : i < n) :
    roundTrip rest n i c s = rest n (i+1) (c+1) (mark i s) := by
  simp only [roundTrip, «open_$block_scheduler_cancel_all_1», decide_eq_true_eq, more, ↓reduceIte]
  rfl

theorem round_done (rest : Cursor) (n c : UInt64) :
    roundTrip rest n n c s = (c,s) := by
  simp only [roundTrip, «open_$block_scheduler_cancel_all_1», decide_eq_true_eq,
    show ¬n < n from Nat.lt_irrefl n.toNat, ↓reduceIte]
  rfl

theorem executable_suffix (rest : Cursor) (k : Nat) (n i c : UInt64) (pre : List ReadyEntry)
    (eq : s.ready.toList = pre ++ xs) (idx : i.toNat = pre.length) (size : n.toNat = s.ready.size) :
    rounds rest (k + xs.length + 1) n i c s =
      (c + xs.length.toUInt64, {s with ready := (pre ++ xs.map cancelled).toArray}) := by
  induction xs generalizing s i c pre with
  | nil =>
    have last : i = n := UInt64.toNat_inj.mp (by
      have len := congrArg List.length eq
      simp at len
      omega)
    subst i
    simp only [rounds, round_done, List.map_nil, ← eq]
    simp
  | cons e es ih =>
    have len := congrArg List.length eq
    simp at len
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next : (i+1).toNat = (pre ++ [cancelled e]).length := by
      have bound := n.toNat_lt
      rw [UInt64.toNat_add, idx, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
      simp
    have tail := ih (mark i s) (i+1) (c+1) _ (mark_head s es pre e i eq idx) next
      (by simp [mark, size])
    rw [rounds, round_more s _ n i c more, List.length_cons, ← Nat.add_assoc, tail]
    simp [mark, UInt64.add_assoc, UInt64.add_comm]

def executeCancel (rest : Cursor) (depth : Nat) :=
  «open_scheduler_cancel_all» («open_$block_scheduler_cancel_all_0» (rounds rest depth))

theorem cancel_exact (rest : Cursor) (k fuel : Nat) (h : Live s xs) :
    let out := executeCancel rest (k + xs.length + 1) s
    out.1 = xs.length.toUInt64 ∧ Live out.2 (xs.map cancelled) ∧
      «scheduler_cancel_all$fuel» (m := Option) fuel s =
        if 3*xs.length + 4 ≤ fuel then some out else none := by
  obtain ⟨pre, eq, hd, bound⟩ := h
  have run := executable_suffix s xs rest k _ _ 0 pre eq hd (narrow _ bound)
  rw [UInt64.zero_add] at run
  dsimp only [executeCancel, «open_scheduler_cancel_all», «open_$block_scheduler_cancel_all_0»]
  rw [run]
  refine ⟨rfl, ⟨pre, by simp, hd, ?_⟩, ?_⟩
  · have len := congrArg List.length eq
    simp at len
    simp [← len, bound]
  · split
    · rename_i enough
      obtain ⟨m,rfl⟩ : ∃ m, fuel = m + 3*xs.length + 4 := ⟨fuel-(3*xs.length+4), by omega⟩
      have proof := cancel_suffix s xs m _ _ 0 pre eq hd (narrow _ bound)
      rw [UInt64.zero_add] at proof
      simp only [«scheduler_cancel_all$fuel», «$block_scheduler_cancel_all_0$fuel»]
      exact proof
    · exact cancel_short s xs ⟨pre,eq,hd,bound⟩ fuel (by omega)

-- The free list is written top first. Payloads may include a continuation,
-- file, buffer and completion. Neither the queue nor its slot IDs copy them.
section

structure Slab (α : Type) where
  slots : Array (Option α)
  free : List Nat

def Slab.insert (s : Slab α) (x : α) : UInt64 × Slab α :=
  match s.free with
  | i :: rest => (i.toUInt64, ⟨s.slots.setIfInBounds i (some x), rest⟩)
  | [] => (s.slots.size.toUInt64, ⟨s.slots.push (some x), []⟩)

def Slab.remove (s : Slab α) (id : UInt64) : Option (α × Slab α) := do
  let some x ← s.slots[id.toNat]? | none
  return (x, ⟨s.slots.setIfInBounds id.toNat none, id.toNat :: s.free⟩)

def Slab.live (s : Slab α) (f : α → α) : Slab α :=
  ⟨s.slots.map (Option.map f), s.free⟩

abbrev Payload (α β : Type) := β × Ready α × Bool

def Owner.value (o : Owner α β) : Payload α β := (o.continuation, o.original, o.wrapped)

structure Tracks (s : Slab (Payload α β)) (os : List (Owner α β)) : Prop where
  width : s.slots.size < 2^64
  count : s.slots.size = s.free.length + os.length
  vacant : ∀ i ∈ s.free, s.slots[i]? = some none
  present : ∀ o ∈ os, s.slots[o.slot.toNat]? = some (some o.value)
  freeOnce : s.free.Nodup
  liveOnce : (os.map Owner.slot).Nodup

theorem start_tracking : Tracks (α := α) (β := β) ⟨#[], []⟩ [] := by
  constructor <;> simp

variable {s : Slab (Payload α β)} {os : List (Owner α β)}

theorem free_disjoint (h : Tracks s os) {i : Nat} (free : i ∈ s.free) {o : Owner α β}
    (owned : o ∈ os) : i ≠ o.slot.toNat := by
  intro eq
  have a := h.vacant i free
  rw [eq, h.present o owned] at a
  cases a

theorem remove_slot (o : Owner α β) (h : Tracks s (o::os)) :
    ∃ t, s.remove o.slot = some (o.value,t) ∧ Tracks t os := by
  have row := h.present o (by simp)
  have unique := List.nodup_cons.mp h.liveOnce
  have occupied : o.slot.toNat < s.slots.size := by
    apply Nat.lt_of_not_ge
    intro bad
    rw [Array.getElem?_eq_none (by omega)] at row
    cases row
  refine ⟨⟨s.slots.setIfInBounds o.slot.toNat none,o.slot.toNat::s.free⟩, ?_, ?_⟩
  · simp [Slab.remove, row]
  constructor
  · simpa using h.width
  · have count := h.count
    simp at count ⊢
    omega
  · intro i mem
    rcases List.mem_cons.mp mem with eq | free
    · subst i
      exact Array.getElem?_setIfInBounds_self_of_lt occupied
    · rw [Array.getElem?_setIfInBounds_ne (free_disjoint h free (by simp : o ∈ o::os)).symm]
      exact h.vacant i free
  · intro x mem
    have different : o.slot.toNat ≠ x.slot.toNat := by
      intro eq
      exact unique.1 (List.mem_map.mpr ⟨x,mem,(UInt64.toNat_inj.mp eq).symm⟩)
    rw [Array.getElem?_setIfInBounds_ne different]
    exact h.present x (by simp [mem])
  · exact List.nodup_cons.mpr ⟨fun mem => free_disjoint h mem (by simp : o ∈ o::os) rfl, h.freeOnce⟩
  · exact unique.2

theorem cancel_slots (h : Tracks s os) :
    Tracks (s.live fun v => (v.1,v.2.1,true)) (os.map Owner.cancel) := by
  constructor
  · simpa [Slab.live] using h.width
  · simpa [Slab.live] using h.count
  · intro i free
    simp [Slab.live, h.vacant i free]
  · intro o owned
    obtain ⟨x,mem,rfl⟩ := List.mem_map.mp owned
    simp [Slab.live, Owner.cancel, h.present x mem, Owner.value]
  · exact h.freeOnce
  · simpa [List.map_map, Function.comp_def, Owner.cancel] using h.liveOnce

theorem append_slot (h : Tracks s os) (o : Owner α β) (t : Slab (Payload α β))
    (width : t.slots.size < 2^64)
    (count : t.slots.size = t.free.length + (os.length + 1))
    (vacant : ∀ i ∈ t.free, t.slots[i]? = some none)
    (kept : ∀ x ∈ os, t.slots[x.slot.toNat]? = some (some x.value))
    (newRow : t.slots[o.slot.toNat]? = some (some o.value))
    (once : t.free.Nodup) (fresh : ∀ x ∈ os, x.slot ≠ o.slot) :
    Tracks t (os ++ [o]) := by
  refine ⟨width, by simpa using count, vacant, ?_, once, ?_⟩
  · intro x mem
    rcases List.mem_append.mp mem with old | eq
    · exact kept x old
    · simpa [List.mem_singleton.mp eq] using newRow
  · rw [List.map_append, List.nodup_append]
    refine ⟨h.liveOnce, by simp, ?_⟩
    intro a mem b last
    obtain ⟨x,old,rfl⟩ := List.mem_map.mp mem
    have eq : b = o.slot := by simpa using last
    rw [eq]
    exact fresh x old

theorem insert_slot (h : Tracks s os) (c : β) (r : Ready α)
    (room : s.free = [] → s.slots.size + 1 < 2^64) :
    let pair := s.insert (c,r,false)
    Tracks pair.2 (os ++ [Owner.mk c pair.1 r false]) := by
  have size := h.count
  unfold Slab.insert
  cases slots : s.free with
  | nil =>
    have bound := narrow _ h.width
    have old : ∀ x ∈ os, x.slot.toNat ≠ s.slots.size := by
      intro x mem eq
      have row := h.present x mem
      rw [Array.getElem?_eq_none (by omega)] at row
      cases row
    apply append_slot h
    · simpa using room slots
    · simp [slots] at size ⊢
      omega
    · simp
    · intro x mem
      simp [Array.getElem?_push, old x mem, h.present x mem]
    · simp [bound, Owner.value]
    · simp
    · intro x mem eq
      exact old x mem ((congrArg UInt64.toNat eq).trans bound)
  | cons i rest =>
    have uniq := h.freeOnce
    rw [slots, List.nodup_cons] at uniq
    have free : i ∈ s.free := by simp [slots]
    have vacant := h.vacant i free
    have valid : i < s.slots.size := by
      apply Nat.lt_of_not_ge
      intro bad
      rw [Array.getElem?_eq_none bad] at vacant
      cases vacant
    have bound := narrow i (Nat.lt_trans valid h.width)
    apply append_slot h
    · simpa using h.width
    · simp [slots] at size ⊢
      omega
    · intro j mem
      rw [Array.getElem?_setIfInBounds_ne (show i ≠ j from fun eq => uniq.1 (eq.symm ▸ mem))]
      exact h.vacant j (by simp [slots, mem])
    · intro x mem
      rw [Array.getElem?_setIfInBounds_ne (free_disjoint h free mem)]
      exact h.present x mem
    · simp only [bound, Owner.value]
      exact Array.getElem?_setIfInBounds_self_of_lt valid
    · exact uniq.2
    · intro x mem eq
      exact free_disjoint h free mem (bound.symm.trans (congrArg UInt64.toNat eq.symm))

structure Joined (q : SchedulerState) (slab : Slab (Payload α β)) (owners : List (Owner α β)) : Prop where
  order : Live q (owners.map Owner.entry)
  storage : Tracks slab owners

variable {q : SchedulerState}

theorem start_joined : Joined (α := α) (β := β) scheduler_new ⟨#[], []⟩ [] :=
  ⟨initial, start_tracking⟩

theorem enqueue_joined (h : Joined q s os) (c : β) (r : Ready α)
    (room : q.ready.size + 1 < 2^64) :
    let pair := s.insert (c,r,false)
    Joined (r.enqueue pair.1 q) pair.2 (os ++ [Owner.mk c pair.1 r false]) := by
  refine ⟨enqueue_owner q os _ c r h.order room, insert_slot h.storage c r ?_⟩
  intro vacant
  have size := h.storage.count
  obtain ⟨pre,eq,_⟩ := h.order
  have len := congrArg List.length eq
  simp at len
  simp [vacant] at size
  omega

theorem cancel_joined (h : Joined q s os) (fuel : Nat) :
    ∃ after, «scheduler_cancel_all$fuel» (m := Option) (fuel + 3*os.length + 4) q =
      some (os.length.toUInt64, after) ∧
      Joined after (s.live fun v => (v.1,v.2.1,true)) (os.map Owner.cancel) := by
  obtain ⟨after,run,marked⟩ := cancel_owners q os h.order fuel
  exact ⟨after,run,marked,cancel_slots h.storage⟩

theorem pop_joined (o : Owner α β) (h : Joined q s (o::os)) (tags : Operation → UInt32)
    (scope : Bool) :
    ∃ d e t, parseDispatch dispatchSource = some d ∧ (scheduler_pop_ready q).1 = some e ∧
      s.remove e.fiber_id = some ((o.continuation,o.original,o.wrapped),t) ∧
      Joined (scheduler_pop_ready q).2 t os ∧ o.event.inner = o.original.wake ∧
      d.validate tags (o.original.pending tags) o.event scope =
        some ⟨o.wrapped, scope, o.original.point⟩ := by
  obtain ⟨d,e,decoded,popRow,id,tail,wake,validate⟩ := pop_owner q tags o os scope h.order
  obtain ⟨t,taken,rest⟩ := remove_slot o h.storage
  exact ⟨d,e,t,decoded,popRow,id.symm ▸ taken,⟨tail,rest⟩,wake,validate⟩

end

-- Read the fields and the operation order from the two Rust modules.
-- Unrecognized syntax has no transition. Checked flags select each supported
-- instruction under Vec, Option and iterator semantics.
structure Layout where
  reuse : Bool
  returned : Bool
  release : Bool
  visit : Bool
  deriving DecidableEq

noncomputable def parseSlab (words : List String) : Option Layout := do
  let [header, fields, implementation, constructor, init, insert, action, reuse, fresh, remove, live] :=
    words.splitOn "{" | none
  guard <| header == ["pub(crate)", "struct", "Slab<T>"]
  guard <| fields == ["slots:", "Vec<Option<T>>,", "free:", "Vec<usize>,", "}", "impl<T>", "Slab<T>"]
  guard <| implementation == ["pub", "fn", "new()", "->", "Self"]
  guard <| constructor == ["Self"]
  guard <| init == ["slots:", "Vec::new(),", "free:", "Vec::new(),", "}", "}", "pub", "fn",
    "insert(&mut", "self,", "value:", "T)", "->", "u64"]
  let ["match", pop] := insert | none
  guard <| action == ["Some(slot)", "=>"]
  let ["self.slots[slot]", "=", "Some(value);", old, "as", "u64", "}", "None", "=>"] := reuse | none
  let ["self.slots.push(Some(value));", "(self.slots.len()", "-", offset, "as", "u64", "}", "}",
    "}", "pub", "fn", "remove(&mut", "self,", "slot:", "u64)", "->", "T"] := fresh | none
  let ["let", "value", "=", "self.slots[slot", "as", "usize]", take, ".expect(\"the", "scheduler",
    "port", "names", "a", "live", "slot\");", pushFree, "as", "usize);", "value", "}",
    "pub", "fn", "live_mut(&mut", "self)", "->", "impl", "Iterator<Item", "=", "&mut", "T>"] := remove | none
  let [each, "}", "}"] := live | none
  return ⟨pop == "self.free.pop()", old == "slot" && offset == "1)",
    take == ".take()" && pushFree == "self.free.push(slot",
    each == "self.slots.iter_mut().filter_map(Option::as_mut)"⟩

theorem slab_decoded : parseSlab slabWords = some ⟨true,true,true,true⟩ := by
  decide +kernel

structure Route where
  start : Bool
  yielded : Bool
  io : Bool
  take : Bool
  wrap : Bool
  deriving DecidableEq

noncomputable def parsePort (words : List String) : Option Route := do
  let header :: impl :: init :: spawn :: yielded :: io :: pop :: count :: cancel :: _ :=
    words.splitOn "fn" | none
  guard <| header == ["use",
    "super::{Event,", "IoEvent};", "use", "crate::port::scheduler", "as", "port;", "use",
    "crate::slab::Slab;", "use", "std::collections::VecDeque;", "pub", "struct",
    "Queues<C>(Box<Inner<C>>);", "pub", "struct", "Inner<C>", "{", "state:",
    "port::SchedulerState,", "ready:", "Slab<(C,", "Event)>,", "completed:", "Slab<Vec<u8>>,",
    "failures:", "Slab<String>,", "}"]
  guard <| impl == ["failure_slot(slot:", "u64)", "->", "u32", "{", "u32::try_from(slot).expect(\"failure",
    "slots", "fit", "the", "port's", "u32", "code\")", "}", "impl<C>", "Inner<C>", "{"]
  guard <| init == ["new()", "->", "Self", "{", "Self", "{", "state:", "port::scheduler_new(),", "ready:",
    "Slab::new(),", "completed:", "Slab::new(),", "failures:", "Slab::new(),", "}", "}", "pub"]
  let ["spawn(&mut", "self,", "continuation:", "C)", "{", "let", "slot", "=",
    "self.ready.insert((continuation,", storedStart, startCall, "self.state,", "slot);", "}",
    "pub"] := spawn | none
  let ["yielded(&mut", "self,", "continuation:", "C)", "{", "let", "slot", "=",
    "self.ready.insert((continuation,", storedYield, "port::scheduler_apply_step(&mut",
    "self.state,", yieldArg, "}", "pub"] := yielded | none
  let "io(&mut" :: "self," :: "continuation:" :: "C," :: "event:" :: "IoEvent)" :: "{" :: "let" :: "(ok," ::
    "bytes," :: "errno)" :: "=" :: "match" :: "&event.result" :: "{" :: "Ok(bytes)" :: "=>" :: ok :: "*bytes" ::
    "as" :: "u64," :: "0)," :: "Err(error)" :: "=>" :: err :: "0," :: "error.raw_os_error().unwrap_or(0)" ::
    "as" :: "u32)," :: "};" :: "let" :: "slot" :: "=" :: "self.ready.insert((continuation," :: storedIo ::
    ioCall :: "self.state," :: "slot," :: "ok," :: "bytes," :: "errno);" :: "}" :: "pub" :: [] := io | none
  let "pop_ready(&mut" :: "self)" :: "->" :: "Option<(C," :: "Event)>" :: "{" :: "let" :: "entry" :: "=" ::
    "port::scheduler_pop_ready(&mut" :: "self.state)?;" :: "let" :: "(continuation," :: "event)" :: "=" ::
    slot :: "debug_assert!(" :: "matches!(" :: "(&entry.event," :: "&event)," ::
    "(port::FiberEvent::Start," :: "Event::Start)" :: "|" :: "(port::FiberEvent::Yield," ::
    "Event::Yield)" :: "|" :: "(port::FiberEvent::IoOk(_)," :: "Event::Io(_))" :: "|" ::
    "(port::FiberEvent::IoErr(_)," :: "Event::Io(_))" :: "|" :: "(port::FiberEvent::Cancelled," ::
    "Event::Cancelled(_))" :: ")," :: "\"the" :: "Vesper" :: "entry" :: "and" :: "the" :: "Rust" :: "event" ::
    "disagree\"" :: ");" :: "Some((continuation," :: "event))" :: "}" :: "pub" :: [] := pop | none
  guard <| count == ["ready_is_empty(&self)", "->", "bool", "{", "port::scheduler_ready_count(&self.state)",
    "==", "0", "}", "pub"]
  let ["cancel_ready(&mut", "self)", "{", "port::scheduler_cancel_all(&mut", "self.state);", "for",
    "(_,", "event)", "in", "self.ready.live_mut()", "{", "if", condition,
    "Event::Cancelled(_))", "{", "let", "owned", "=", "std::mem::replace(event,",
    "Event::Yield);", "*event", "=", wrap, "}", "}", "}", "pub"] := cancel | none
  return ⟨storedStart == "Event::Start));" && startCall == "port::scheduler_spawn(&mut",
    storedYield == "Event::Yield));" && yieldArg == "port::StepKind::Yield(slot));",
    ok == "(true," && err == "(false," && storedIo == "Event::Io(event)));" &&
      ioCall == "port::scheduler_enqueue_io(&mut",
    slot == "self.ready.remove(entry.fiber_id);",
    condition == "!matches!(event," && wrap == "Event::Cancelled(Box::new(owned));"⟩

theorem port_decoded : parsePort portWords = some ⟨true,true,true,true,true⟩ := by
  decide +kernel

def consistent : FiberEvent → Ready α → Bool → Bool
  | .Cancelled, _, true => true
  | .Start, .spawn, false | .Yield, .yielded, false => true
  | .IoOk _, .io .., false | .IoErr _, .io .., false => true
  | _, _, _ => false

theorem tag_agrees (o : Owner α β) : consistent o.entry.event o.original o.wrapped = true := by
  obtain ⟨_,_,r,w⟩ := o
  cases r with
  | spawn | yielded => cases w <;> rfl
  | io _ ok _ _ => cases w <;> cases ok <;> rfl

inductive Action (α β : Type) where
  | put (c : β) (event : Ready α)
  | cancel
  | take

structure Machine (α β : Type) where
  q : SchedulerState
  slab : Slab (Payload α β)

abbrev Answer (α β : Type) := Option (Payload α β)

def wrap (v : Payload α β) : Payload α β := (v.1, v.2.1, true)

def reference (xs : List (Payload α β)) : Action α β → Answer α β × List (Payload α β)
  | .put c r => (none, xs ++ [(c,r,false)])
  | .cancel => (none, xs.map wrap)
  | .take => (xs.head?, xs.tail)

def Machine.act (m : Machine α β) (rest : Cursor) :
    Action α β → Option (Answer α β × Machine α β)
  | .put c r =>
    let pair := m.slab.insert (c,r,false)
    some (none, ⟨r.enqueue pair.1 m.q,pair.2⟩)
  | .cancel =>
    let out := executeCancel rest (m.q.ready.size + 1) m.q
    some (none, ⟨out.2,m.slab.live wrap⟩)
  | .take => do
    let (entry,next) := scheduler_pop_ready m.q
    let some e := entry | return (none,⟨next,m.slab⟩)
    let (v,after) ← m.slab.remove e.fiber_id
    guard (consistent e.event v.2.1 v.2.2)
    return (some v,⟨next,after⟩)

def Models (m : Machine α β) (xs : List (Payload α β)) :=
  ∃ os, Joined m.q m.slab os ∧ xs = os.map Owner.value

def Fits (m : Machine α β) : Action α β → Prop
  | .put .. => m.q.ready.size + 1 < 2^64
  | _ => True

theorem cancel_machine (q : SchedulerState) (slab : Slab (Payload α β)) (os : List (Owner α β))
    (h : Joined q slab os) (rest : Cursor) :
    Joined (executeCancel rest (q.ready.size + 1) q).2 (slab.live wrap) (os.map Owner.cancel) := by
  obtain ⟨pre, eq, _⟩ := h.order
  have len := congrArg List.length eq
  simp only [Array.length_toList, List.length_append] at len
  have exactLoop := (cancel_exact q _ rest pre.length (3*os.length + 4) h.order).2.2
  rw [List.length_map, ite_eq_left (Nat.le_refl _)] at exactLoop
  obtain ⟨after,run,joined⟩ := cancel_joined h 0
  rw [Nat.zero_add, exactLoop] at run
  have same := congrArg Prod.snd (Option.some.inj run)
  rw [len, List.length_map, same]
  exact joined

theorem act_refines (m : Machine α β) (xs : List (Payload α β)) (h : Models m xs)
    (rest : Cursor) (a : Action α β) (fits : Fits m a) :
    ∃ next, m.act rest a = some ((reference xs a).1,next) ∧
      Models next (reference xs a).2 := by
  obtain ⟨os,joined,rfl⟩ := h
  cases a with
  | put c r =>
    have enqueued := enqueue_joined joined c r fits
    refine ⟨_,rfl,_,enqueued,?_⟩
    simp [reference, Owner.value]
  | cancel =>
    refine ⟨_,rfl,_,cancel_machine _ _ _ joined rest,?_⟩
    simp [reference, List.map_map, Function.comp_def, Owner.value, Owner.cancel, wrap]
  | take =>
    cases os with
    | nil =>
      refine ⟨m, ?_, [], joined, rfl⟩
      simp [Machine.act, empty m.q joined.order, reference]
    | cons o os =>
      obtain ⟨e,tail⟩ := pop m.q _ o.entry joined.order
      obtain ⟨t,taken,after⟩ := remove_slot o joined.storage
      have slot : o.entry.fiber_id = o.slot := by
        obtain ⟨_,_,original,wrapped⟩ := o
        cases original <;> cases wrapped <;> rfl
      refine ⟨⟨(scheduler_pop_ready m.q).2,t⟩,?_,os,⟨tail,after⟩,rfl⟩
      simp [Machine.act, e, slot, taken, reference, Owner.value, tag_agrees, guard]

def checks (l : Layout) (p : Route) : Action α β → Bool
  | .put _ r => l.reuse && l.returned &&
    match r with
    | .spawn => p.start
    | .yielded => p.yielded
    | .io .. => p.io
  | .cancel => l.visit && p.wrap
  | .take => l.release && p.take

noncomputable def decoded (m : Machine α β) (rest : Cursor) (a : Action α β) := do
  let l ← parseSlab slabWords
  let p ← parsePort portWords
  guard (checks l p a)
  m.act rest a

theorem decoded_act (m : Machine α β) (rest : Cursor) (a : Action α β) :
    decoded m rest a = m.act rest a := by
  unfold decoded
  rw [port_decoded, slab_decoded]
  cases a with
  | put _ r => cases r <;> rfl
  | _ => rfl

theorem decoded_step (m : Machine α β) (xs : List (Payload α β)) (h : Models m xs)
    (rest : Cursor) (a : Action α β) (fits : Fits m a) :
    ∃ next, decoded m rest a = some ((reference xs a).1,next) ∧
      Models next (reference xs a).2 := by
  rw [decoded_act]
  exact act_refines m xs h rest a fits

def Representable (rest : Cursor) (m : Machine α β) : List (Action α β) → Prop
  | [] => True
  | a :: as => Fits m a ∧ ∀ result next, m.act rest a = some (result,next) →
      Representable rest next as

noncomputable def run (rest : Cursor) (m : Machine α β) :
    List (Action α β) → Option (List (Answer α β) × Machine α β)
  | [] => some ([],m)
  | a::as => do
    let (v,next) ← decoded m rest a
    let (vs,final) ← run rest next as
    return (v::vs,final)

def fifo (xs : List (Payload α β)) : List (Action α β) → List (Answer α β) × List (Payload α β)
  | [] => ([],xs)
  | a::as =>
    let step := reference xs a
    let tail := fifo step.2 as
    (step.1::tail.1,tail.2)

theorem replay_queue (rest : Cursor) (m : Machine α β) (xs : List (Payload α β))
    (h : Models m xs) (actions : List (Action α β)) (fits : Representable rest m actions) :
    ∃ final, run rest m actions = some ((fifo xs actions).1,final) ∧
      Models final (fifo xs actions).2 := by
  induction actions generalizing m xs with
  | nil => exact ⟨m,rfl,h⟩
  | cons a as ih =>
    rw [Representable] at fits
    obtain ⟨next,step,model⟩ := decoded_step m xs h rest a fits.1
    have eq := decoded_act m rest a
    obtain ⟨final,tail,model'⟩ := ih next _ model (fits.2 _ _ (eq.symm.trans step))
    exact ⟨final, by simp [run, step, tail, fifo], model'⟩

theorem ready_history (rest : Cursor) (actions : List (Action α β))
    (fits : Representable rest ⟨scheduler_new,⟨#[],[]⟩⟩ actions) :
    ∃ final, run rest ⟨scheduler_new,⟨#[],[]⟩⟩ actions = some ((fifo [] actions).1,final) ∧
      Models final (fifo [] actions).2 :=
  replay_queue rest _ [] ⟨[],start_joined,rfl⟩ actions fits

-- Mutation controls use the same Rust inputs as the successful decodes.
theorem reject_stale_slot :
    parseSlab (slabWords.replace ".take()" ".clone()") ≠ some ⟨true,true,true,true⟩ := by
  decide +kernel

theorem reject_wrong_head :
    parsePort (portWords.replace "self.ready.remove(entry.fiber_id);" "self.ready.remove(0);") ≠
      some ⟨true,true,true,true,true⟩ := by
  decide +kernel

theorem reject_nested_cancel :
    parsePort (portWords.replace "!matches!(event," "matches!(event,") ≠
      some ⟨true,true,true,true,true⟩ := by
  decide +kernel

end Vesper.QueueCorrespondence

namespace Vesper.QueueCorrespondence


open FiberLease.Worker

structure Task (σ β : Type) where
  scope : Option σ
  pending : Option UInt32
  owner : β

abbrev NativeEvent (α σ β : Type) := Payload α (Task σ β)

def InStep (tags : Operation → UInt32) (v : NativeEvent α σ β) : Prop :=
  v.1.pending = v.2.1.pending tags

def Task.cancelled (lookup : σ → Bool) (t : Task σ β) := t.scope.any lookup

def incoming (lookup : σ → Bool) (v : NativeEvent α σ β) : Arrival α :=
  let event := if v.2.2 then Wake.cancelled v.2.1.wake else v.2.1.wake
  .resume v.1.pending event (v.1.cancelled lookup)

theorem valid_arrival (tags : Operation → UInt32) (lookup : σ → Bool)
    (v : NativeEvent α σ β) (ok : InStep tags v) :
    ∃ d, parseDispatch dispatchSource = some d ∧
      (incoming lookup v).notice d tags =
        .resume ⟨v.2.2, v.1.cancelled lookup, v.2.1.point⟩ := by
  refine ⟨dispatch, dispatch_decoded, ?_⟩
  have matchesEvent := (dispatch_owner tags ⟨v.1,0,v.2.1,v.2.2⟩ (v.1.cancelled lookup)).2
  simp only [Owner.event] at matchesEvent
  unfold InStep at ok
  simp only [incoming, Arrival.notice, ok, matchesEvent]

def Offered (tags : Operation → UInt32) : Action α (Task σ β) → Prop
  | .put t r => t.pending = r.pending tags
  | _ => True

def AllMatch (tags : Operation → UInt32) (xs : List (NativeEvent α σ β)) :=
  ∀ v ∈ xs, InStep tags v

theorem keep_matching (tags : Operation → UInt32) (xs : List (NativeEvent α σ β))
    (old : AllMatch tags xs) (a : Action α (Task σ β)) (offer : Offered tags a) :
    AllMatch tags (reference xs a).2 ∧
      ∀ v, (reference xs a).1 = some v → InStep tags v := by
  cases a with
  | put t r =>
    refine ⟨?_, fun _ h => by cases h⟩
    intro v mem
    rcases List.mem_append.mp mem with present | singleton
    · exact old v present
    · rw [List.mem_singleton.mp singleton]
      exact offer
  | cancel =>
    refine ⟨?_, fun _ h => by cases h⟩
    intro v mem
    obtain ⟨x,existsX,rfl⟩ := List.mem_map.mp mem
    exact old x existsX
  | take =>
    cases xs with
    | nil => exact ⟨old, fun _ h => by cases h⟩
    | cons v vs =>
      refine ⟨fun w mem => old w (by simp [show w ∈ vs from mem]), ?_⟩
      intro x h
      cases h
      exact old v (by simp)

theorem all_replies (tags : Operation → UInt32) (xs : List (NativeEvent α σ β))
    (old : AllMatch tags xs) (as : List (Action α (Task σ β)))
    (issued : ∀ a ∈ as, Offered tags a) :
    AllMatch tags (fifo xs as).2 ∧ ∀ v, some v ∈ (fifo xs as).1 → InStep tags v := by
  induction as generalizing xs with
  | nil => exact ⟨old, by simp [fifo]⟩
  | cons a as ih =>
    obtain ⟨next,answer⟩ := keep_matching tags xs old a (issued a (by simp))
    obtain ⟨final,answers⟩ := ih _ next (fun b mem => issued b (by simp [mem]))
    refine ⟨final,?_⟩
    intro v mem
    rcases List.mem_cons.mp mem with first | later
    · exact answer v first.symm
    · exact answers v later

-- File and buffer identity travel with the suspended task. The contents
-- of a successful read may change without changing this identity.
structure Request (α σ β : Type) where
  id : UInt64
  task : Task σ β
  resources : α

abbrev Book (α σ β : Type) := Slab (Request α σ β)

def Reading (tags : Operation → UInt32) (book : Book α σ β) : Prop :=
  ∀ (i : Nat) (r : Request α σ β), book.slots[i]? = some (some r) → r.task.pending = some (tags .readOp)

def nextToken (book : Book α σ β) : UInt64 :=
  (book.free.head?.getD book.slots.size).toUInt64

theorem inserted_token (book : Book α σ β) (r : Request α σ β) :
    (book.insert r).1 = nextToken book := by
  unfold Slab.insert nextToken
  cases book.free <;> rfl

theorem inserted_read (tags : Operation → UInt32) (book : Book α σ β)
    (old : Reading tags book) (req : Request α σ β) (read : req.task.pending = some (tags .readOp)) :
    Reading tags (book.insert req).2 := by
  intro i r slot
  unfold Slab.insert at slot
  cases free : book.free with
  | nil =>
    rw [free] at slot
    simp only [Array.getElem?_push] at slot
    split at slot
    · cases slot
      exact read
    · exact old i r slot
  | cons j rest =>
    rw [free] at slot
    simp only [Array.getElem?_setIfInBounds] at slot
    split at slot
    · split at slot
      · cases slot
        exact read
      · cases slot
    · exact old i r slot

def takeRequest (book : Book α σ β) (token id : UInt64) :
    Option (Request α σ β × Book α σ β) := do
  let some r ← book.slots[token.toNat]? | none
  if r.id = id then book.remove token else none

theorem take_iff (book : Book α σ β) (token id : UInt64) (r : Request α σ β)
    (after : Book α σ β) :
    takeRequest book token id = some (r,after) ↔
      book.slots[token.toNat]? = some (some r) ∧ r.id = id ∧
      after = ⟨book.slots.setIfInBounds token.toNat none, token.toNat :: book.free⟩ := by
  cases row : book.slots[token.toNat]? with
  | none => simp [takeRequest,row]
  | some cell =>
    cases cell with
    | none => simp [takeRequest,row]
    | some value =>
      by_cases eq : value.id = id
      · simp [takeRequest, Slab.remove, row, eq]
        grind
      · simp [takeRequest, row, eq]
        grind

theorem take_once (book : Book α σ β) (token id : UInt64) (r : Request α σ β)
    (after : Book α σ β) (taken : takeRequest book token id = some (r,after)) (other : UInt64) :
    takeRequest after token other = none := by
  obtain ⟨row,_,rfl⟩ := (take_iff book token id r after).mp taken
  have bound : token.toNat < book.slots.size := by
    apply Nat.lt_of_not_ge
    intro bad
    rw [Array.getElem?_eq_none bad] at row
    cases row
  simp [takeRequest, Array.getElem?_setIfInBounds_self_of_lt bound]

theorem taken_read (tags : Operation → UInt32) (book : Book α σ β)
    (old : Reading tags book) (token id : UInt64) (r : Request α σ β)
    (after : Book α σ β) (taken : takeRequest book token id = some (r,after)) :
    Reading tags after ∧ r.id = id ∧ r.task.pending = some (tags .readOp) := by
  obtain ⟨row,eq,rfl⟩ := (take_iff book token id r after).mp taken
  refine ⟨?_,eq,old token.toNat r row⟩
  intro i value slot
  simp only [Array.getElem?_setIfInBounds] at slot
  split at slot
  · split at slot <;> cases slot
  · exact old i value slot

-- Check every method used on the live request path. Quarantine is a
-- separate operation after the driver has been closed.
noncomputable def parseRequest (words : List String) : Option Bool := do
  let [["pub(crate)"],newBook,next,_,insert,batch,take,finish] := words.splitOn "fn" | none
  guard <| newBook == ["new()", "->", "Self", "{", "Self", "{", "slots:", "Vec::new(),", "free:", "Vec::new(),",
    "}", "}", "pub(crate)"]
  guard <| next == ["next_token(&self)", "->", "u64", "{",
    "self.free.last().copied().unwrap_or(self.slots.len())", "as", "u64", "}",
    "#[cfg(target_os", "=", "\"linux\")]", "pub(crate)"]
  guard <| insert == ["insert(&mut", "self,", "id:", "RequestId,", "request:", "Request<T>)", "{", "let", "slot",
    "=", "Slot", "{", "id,", "file:", "request.file,", "buffer:", "request.buffer,",
    "continuation:", "request.continuation,", "operation:", "request.operation,", "offset:",
    "request.offset,", "};", "match", "self.free.pop()", "{", "Some(index)", "=>",
    "self.slots[index]", "=", "Some(slot),", "None", "=>", "self.slots.push(Some(slot)),", "}",
    "}", "pub(crate)"]
  guard <| batch == ["collect<'a>(", "&mut", "self,", "batch:", "impl", "ExactSizeIterator<Item", "=",
    "Finished<'a>>,", "mut", "error:", "Option<io::Error>,", ")", "->",
    "Result<Vec<Completion<T>>,", "PollError<T>>", "{", "let", "mut", "completed", "=",
    "Vec::with_capacity(batch.len());", "for", "entry", "in", "batch", "{", "match",
    "self.finish(entry)", "{", "Ok(item)", "=>", "completed.push(item),", "Err(invalid)", "=>",
    "{", "error.get_or_insert(invalid);", "}", "}", "}", "match", "error", "{", "Some(error)",
    "=>", "Err(PollError", "{", "error,", "completed", "}),", "None", "=>", "Ok(completed),",
    "}", "}"]
  let "take(&mut" :: "self," :: "token:" :: "u64," :: "id:" :: "RequestId)" :: "->" ::
    "io::Result<Slot<T>>" :: "{" :: "let" :: "index" :: "=" ::
    "usize::try_from(token).map_err(io::Error::other)?;" :: "let" :: "slot" :: "=" :: "self" ::
    ".slots" :: ".get_mut(index)" :: ".and_then(|entry|" :: "entry.take_if(|slot|" ::
    "slot.id" :: cmp :: "id))" :: ".ok_or_else(||" :: "{" ::
    "io::Error::new(io::ErrorKind::InvalidData," :: "\"unmatched" :: "I/O" ::
    "completion\")" :: "})?;" :: "self.free.push(index);" :: "Ok(slot)" :: "}" :: [] := take | none
  guard <| finish == ["finish(&mut", "self,", "finished:", "Finished<'_>)", "->", "io::Result<Completion<T>>",
    "{", "let", "Slot", "{", "id,", "file,", "mut", "buffer,", "continuation,", "operation,",
    "offset,", "}", "=", "self.take(finished.token,", "RequestId(finished.id))?;", "let",
    "result", "=", "if", "finished.ok", "{", "let", "n", "=", "finished.bytes", "as", "usize;",
    "if", "operation", "==", "Operation::Read", "{", "let", "start", "=", "finished.start",
    "as", "usize;", "buffer[..n].copy_from_slice(&finished.data[start..start", "+", "n]);",
    "buffer.truncate(n);", "}", "Ok(n)", "}", "else", "{", "Err(finished.error.expect(\"a",
    "failed", "request", "has", "an", "error\"))", "};", "Ok(Completion", "{", "id,",
    "request:", "Request", "{", "file,", "buffer,", "continuation,", "operation,", "offset,",
    "},", "result,", "})", "}"]
  polarity "==" "!=" cmp

theorem request_decoded : parseRequest requestWords = some true := by decide +kernel

theorem reversed_id :
    parseRequest (requestWords.replace "==" "!=") = some false := by decide +kernel

theorem reject_copied_owner :
    parseRequest (requestWords.replace "request.continuation," "request.continuation.clone(),") =
      none := by decide +kernel

noncomputable def checkedTake (source : List String) (book : Book α σ β) (token id : UInt64) :
    Option (Request α σ β × Book α σ β) := do
  let equal ← parseRequest source
  let some r ← book.slots[token.toNat]? | none
  if (r.id == id) == equal then book.remove token else none

theorem production_take (book : Book α σ β) (token id : UInt64) :
    checkedTake requestWords book token id = takeRequest book token id := by
  unfold checkedTake takeRequest
  rw [request_decoded]
  cases row : book.slots[token.toNat]? with
  | none => rfl
  | some cell =>
    cases cell with
    | none => rfl
    | some r => simp

theorem reject_mismatch (book : Book α σ β) (token id : UInt64) (r : Request α σ β)
    (stored : book.slots[token.toNat]? = some (some r)) (wrong : r.id ≠ id) :
    checkedTake requestWords book token id = none := by
  rw [production_take]
  simp [takeRequest,stored,wrong]

inductive Report where
  | bytes (size : UInt64)
  | error (code : UInt32)

def Report.ready (resources : α) : Report → Ready α
  | .bytes n => .io resources true n 0
  | .error code => .io resources false 0 code

-- A step reaches the scheduler only after immediate resumptions and
-- argument checks. A rejected submission retains its original request.
inductive Input (α σ β : Type) where
  | spawn (scope : Option σ) (owner : β)
  | yieldNow (task : Task σ β)
  | submit (task : Task σ β) (resources : α) (decision : Except UInt32 UInt64)
  | terminal (token id : UInt64) (result : Report)
  | cancel
  | take

abbrev Issued (α σ β : Type) := List (Action α (Task σ β))

noncomputable def issue (tags : Operation → UInt32) (book : Book α σ β) :
    Input α σ β → Issued α σ β × Book α σ β
  | .spawn scope owner => ([.put ⟨scope,none,owner⟩ .spawn], book)
  | .yieldNow t =>
    if t.pending = some (tags .yieldOp) then ([.put t .yielded], book) else ([],book)
  | .submit t resources decision =>
    if t.pending = some (tags .readOp) then
      match decision with
      | .ok id => ([], (book.insert ⟨id,t,resources⟩).2)
      | .error code => ([.put t ((Report.error code).ready resources)],book)
    else ([],book)
  | .terminal token id result =>
    match checkedTake requestWords book token id with
    | some (r,next) => ([.put r.task (result.ready r.resources)],next)
    | none => ([],book)
  | .cancel => ([.cancel],book)
  | .take => ([.take],book)

theorem issue_valid (tags : Operation → UInt32) (book : Book α σ β)
    (old : Reading tags book) (input : Input α σ β) :
    Reading tags (issue tags book input).2 ∧ ∀ a ∈ (issue tags book input).1, Offered tags a := by
  cases input with
  | spawn | cancel | take => simp [issue,old,Offered,Ready.pending]
  | yieldNow t =>
    by_cases h : t.pending = some (tags .yieldOp) <;> simp [issue,h,old,Offered,Ready.pending]
  | submit t resources decision =>
    by_cases h : t.pending = some (tags .readOp)
    · cases decision with
      | ok id =>
        simp only [issue,h,↓reduceIte]
        exact ⟨inserted_read tags book old _ h, by simp⟩
      | error code => simp [issue,h,old,Offered,Report.ready,Ready.pending]
    · simp [issue,h,old]
  | terminal token id result =>
    cases eq : takeRequest book token id with
    | none => simp [issue,production_take,eq,old]
    | some pair =>
      obtain ⟨r,next⟩ := pair
      obtain ⟨after,_,read⟩ := taken_read tags book old token id r next eq
      cases result <;> simp [issue,production_take,eq,after,Offered,Report.ready,Ready.pending,read]

noncomputable def drive (tags : Operation → UInt32) (book : Book α σ β) :
    List (Input α σ β) → Issued α σ β × Book α σ β
  | [] => ([],book)
  | i::is =>
    let step := issue tags book i
    let rest := drive tags step.2 is
    (step.1 ++ rest.1,rest.2)

theorem drive_valid (tags : Operation → UInt32) (book : Book α σ β)
    (old : Reading tags book) (inputs : List (Input α σ β)) :
    Reading tags (drive tags book inputs).2 ∧
      ∀ a ∈ (drive tags book inputs).1, Offered tags a := by
  induction inputs generalizing book with
  | nil => exact ⟨old,by simp [drive]⟩
  | cons i inputs ih =>
    obtain ⟨next,first⟩ := issue_valid tags book old i
    obtain ⟨last,later⟩ := ih _ next
    refine ⟨last,fun a mem => ?_⟩
    rcases List.mem_append.mp mem with left | right
    · exact first a left
    · exact later a right

theorem issued_history (tags : Operation → UInt32) (inputs : List (Input α σ β))
    (rest : Cursor) (fits : Representable rest ⟨scheduler_new,⟨#[],[]⟩⟩
      (drive tags ⟨#[],[]⟩ inputs).1) :
    ∃ answers final, run rest ⟨scheduler_new,⟨#[],[]⟩⟩ (drive tags ⟨#[],[]⟩ inputs).1 =
      some (answers,final) ∧
      ∀ v, some v ∈ answers → ∀ lookup : σ → Bool,
      ∃ d, parseDispatch dispatchSource = some d ∧
        (incoming lookup v).notice d tags =
          .resume ⟨v.2.2,v.1.cancelled lookup,v.2.1.point⟩ := by
  have offered := (drive_valid tags ⟨#[],[]⟩ (by simp [Reading]) inputs).2
  have valid := (all_replies tags [] (by simp [AllMatch]) _ offered).2
  obtain ⟨final,runEq,_⟩ := ready_history rest _ fits
  exact ⟨_,final,runEq,fun v mem lookup => valid_arrival tags lookup v (valid v mem)⟩

theorem terminal_owner (tags : Operation → UInt32) (book : Book α σ β)
    (old : Reading tags book) (token id : UInt64) (r : Request α σ β)
    (after : Book α σ β) (taken : checkedTake requestWords book token id = some (r,after))
    (outcome : Report) :
    book.slots[token.toNat]? = some (some r) ∧ r.id = id ∧
    issue tags book (.terminal token id outcome) =
      ([.put r.task (outcome.ready r.resources)],after) ∧
    (∀ other, checkedTake requestWords after token other = none) ∧
    Reading tags after ∧ r.task.pending = some (tags .readOp) := by
  rw [production_take] at taken
  obtain ⟨kept,same,op⟩ := taken_read tags book old token id r after taken
  refine ⟨((take_iff book token id r after).mp taken).1,same,by simp [issue,production_take,taken],
    fun other => ?_,kept,op⟩
  rw [production_take]
  exact take_once book token id r after taken other

theorem stale_completion (tags : Operation → UInt32) (book : Book α σ β)
    (token id : UInt64) (r : Request α σ β) (outcome : Report)
    (stored : book.slots[token.toNat]? = some (some r)) (wrong : r.id ≠ id)
    (inputs : List (Input α σ β)) :
    drive tags book (.terminal token id outcome :: inputs) = drive tags book inputs := by
  simp [drive,issue,reject_mismatch book token id r stored wrong]

end Vesper.QueueCorrespondence

namespace Vesper.TaskExit
open FiberLease.Worker

-- Among pre-exit observations, only a fault or a recovery changes
-- which side holds the lease. Completion notifications cannot recover it.
def active (prior : Bool) : List Notice → Bool
  | [] => prior
  | .fault :: ns => active false ns
  | .recover :: ns => active true ns
  | _ :: ns => active prior ns

def holder (present : Bool) : Owner := if present then .task else .retained

theorem project_holder (p : Policy) (c : Cleanup) (prev : Option CancelPoint)
    (ns : List Notice) (s : Cell) (present : Bool) (h : s.owner = holder present) :
    (run p s (project c prev ns)).owner = holder (active present ns) := by
  induction ns generalizing prev s present with
  | nil => exact h
  | cons event ns ih =>
    cases event with
    | terminal done => exact ih prev (advance p s (.terminal done)) present h
    | acknowledge => exact ih prev (advance p s .acknowledge) present h
    | fault =>
      apply ih prev (advance p s .fault) false
      cases present <;> simp [advance, action, after, h, holder]
    | recover =>
      apply ih prev (advance p s .recover) true
      cases present <;> simp [advance, action, after, h, holder]
    | resume a =>
      simp only [project, active]
      split
      · exact ih (some a.point) (advance p s .cancel) present h
      · exact ih prev s present h

theorem available (epoch n : Nat) (ns : List Notice) :
    (run guards (fresh epoch n) (project cleanup none ns)).owner = .task ↔ active true ns := by
  rw [project_holder guards cleanup none ns _ true rfl]
  cases active true ns <;> simp [holder]

theorem retained_waits (epoch n : Nat) (ns : List Notice) (done : Bool)
    (retained : active true ns = false) :
    action guards (run guards (fresh epoch n) (project cleanup none ns)) (.exit done) = .wait := by
  simp [action, project_holder guards cleanup none ns (fresh epoch n) true rfl, retained, holder]


inductive Route where
  | complete | failed
  deriving DecidableEq

structure Handler where
  normal : Route
  typed : Route
  untyped : Route
  unknown : Route
  deriving DecidableEq

def parseRoute : String → Option Route
  | "keep_completion(inout" => some .complete
  | "record_failure(inout" => some .failed
  | _ => none

-- Which statuses are completions, where `exited` sends each, how a resume
-- picks its fiber call, what a step does with a park, and the cancellation of
-- an unstarted fiber.
def parseHandler (bodies : List (List String)) : Option Handler := do
  let [completes, exited, resume, step, cancel] := bodies | none
  guard (completes == [
    "status:", "u64,", "typed_failures:", "bool)", "->", "bool", "{", "status", "==",
    "EXIT_COMPLETE", "||", "status", "==", "EXIT_CANCELLED", "||", "(status", "==", "EXIT_FAILED",
    "&&", "typed_failures)"])
  guard (resume == [
    "D:", "Driver](inout", "rt:", "NativeRuntime,", "inout", "driver:", "D,", "event:", "Event)",
    "eff", "[Fail[RuntimeError],", "Ffi[FiberSys],", "Ffi[Switch],", "Ffi[PulseSys]]", "{", "let",
    "task", "=", "event.task;", "let", "mut", "owner", "=", "task_at(in", "rt,", "task);", "if",
    "owner.phase", "!=", "TASK_LIVE", "{", "record_failure(inout", "rt,", "owner.fiber_id,",
    "FAILURE_FAULT,", "FAULT_NO_FIBER,", "false);", "return;", "}", "let", "fiber", "=",
    "owner.fiber;", "let", "created", "=", "fiber_word(in", "rt.fibers,", "fiber,", "WORD_STATE)",
    "==", "STATE_CREATED;", "let", "op", "=", "fiber_word(in", "rt.fibers,", "fiber,", "WORD_OP);",
    "let", "(reason,", "point)", "=", "resume_point(created,", "event.kind,", "op);", "if",
    "reason", "!=", "FAULT_NONE", "{", "fault(inout", "rt,", "task,", "reason);", "return;", "}",
    "let", "cancel", "=", "takes_cancel(", "event.cancelled,", "owner.bound", "&&", "rt.cancelled,",
    "owner.cancel", "!=", "CANCEL_NONE,", ");", "if", "cancel", "{", "owner.cancel", "=", "point;",
    "set_task(inout", "rt,", "task,", "owner);", "}", "let", "kind", "=", "if", "cancel", "{",
    "fiber_cancel(inout", "rt.fibers,", "fiber)", "}", "else", "if", "created", "{",
    "fiber_begin(inout", "rt.fibers,", "fiber)", "}", "else", "if", "event.kind", "==",
    "EVENT_YIELD", "{", "fiber_resume(inout", "rt.fibers,", "fiber,", "RESUME_VALUE,", "0,",
    "NONE)", "}", "else", "{", "deliver_read(inout", "rt,", "task,", "event)", "};", "step(inout",
    "rt,", "inout", "driver,", "task,", "kind);"])
  guard (step == [
    "D:", "Driver](inout", "rt:", "NativeRuntime,", "inout", "driver:", "D,", "task:", "u64,",
    "sink", "kind:", "u64)", "eff", "[Fail[RuntimeError],", "Ffi[FiberSys],", "Ffi[Switch],",
    "Ffi[PulseSys]]", "{", "let", "fiber", "=", "task_at(in", "rt,", "task).fiber;", "loop", "{",
    "if", "kind", "==", "KIND_FAULT", "{", "fault(inout", "rt,", "task,", "FAULT_REJECTED_RESUME);",
    "return;", "}", "if", "kind", "==", "KIND_EXITED", "{", "exited(inout", "rt,", "task);",
    "return;", "}", "let", "op", "=", "fiber_word(in", "rt.fibers,", "fiber,", "WORD_OP);", "let",
    "want", "=", "fiber_word(in", "rt.fibers,", "fiber,", "WORD_ARG0);", "let", "dest", "=",
    "fiber_word(in", "rt.fibers,", "fiber,", "WORD_ARG1);", "let", "owner", "=", "task_at(in",
    "rt,", "task);", "let", "mut", "errno", "=", "ENOSYS;", "if", "op", "==", "OP_YIELD", "{",
    "rt.ready.push(Event", "{", "task,", "kind:", "EVENT_YIELD,", "cancelled:", "false,", "errno:",
    "0,", "start:", "0,", "len:", "0,", "});", "return;", "}", "if", "op", "==", "OP_READ", "{",
    "if", "want", ">", "MAX_READ", "{", "errno", "=", "EINVAL;", "}", "else", "if",
    "!owner.has_file", "{", "errno", "=", "EBADF;", "}", "else", "{", "let", "frame", "=",
    "fiber_word(in", "rt.fibers,", "fiber,", "WORD_DATA_LEN);", "if", "dest", ">", "frame", "||",
    "want", ">", "frame", "-%", "dest", "{", "errno", "=", "EFAULT;", "}", "else", "{", "let",
    "refused", "=", "driver.submit(Request", "{", "task,", "file:", "owner.file,", "offset:",
    "owner.read_offset,", "len:", "want,", "});", "if", "refused", "!=", "0", "{",
    "rt.ready.push(Event", "{", "task,", "kind:", "EVENT_IO,", "cancelled:", "false,", "errno:",
    "refused,", "start:", "0,", "len:", "0,", "});", "}", "return;", "}", "}", "}", "kind", "=",
    "fiber_resume(inout", "rt.fibers,", "fiber,", "RESUME_ERROR,", "errno,", "NONE);", "}"])
  guard (cancel == [
    "{", "debug_assert_eq!(self.state(),", "FiberState::Created);", "Exit", "{", "fiber_id:",
    "self.id(),", "status:", "exit::CANCELLED,", "result:", "0,", "data:",
    "self.data.bytes().to_vec(),", "parks:", "0,", "data_relocations:", "self.data.relocations(),",
    "}"])
  let "inout" :: "rt:" :: "NativeRuntime," :: "task:" :: "u64)" :: "eff" ::
    "[Fail[RuntimeError]," :: "Ffi[FiberSys]," :: "Ffi[Switch]]" :: "{" :: "let" :: "mut" ::
    "ended" :: "=" :: "task_at(in" :: "rt," :: "task);" :: "let" :: "fiber" :: "=" ::
    "ended.fiber;" :: "let" :: "status" :: "=" :: "fiber_word(in" :: "rt.fibers," :: "fiber," ::
    "WORD_EXIT_STATUS);" :: "let" :: "result" :: "=" :: "fiber_word(in" :: "rt.fibers," ::
    "fiber," :: "WORD_RESULT);" :: "let" :: "parks" :: "=" :: "fiber_word(in" :: "rt.fibers," ::
    "fiber," :: "WORD_PARKS);" :: "if" :: "ended.bound" :: "{" :: "match" :: "take_held(inout" ::
    "rt," :: "task)" :: "{" :: "Option::Some(entry)" :: "=>" :: "escrow_finish(" :: "inout" ::
    "rt.pool," :: "sink" :: "entry.lease," :: "status" :: "==" :: "EXIT_COMPLETE," ::
    "ended.cancel" :: "!=" :: "CANCEL_NONE," :: ")," :: "Option::None" :: "=>" :: "{}" :: "}" ::
    "rt.records.push(TaskRecord" :: "{" :: "fiber_id:" :: "ended.fiber_id," :: "status," ::
    "result," :: "cancelled:" :: "ended.cancel," :: "parks," :: "});" :: "}" :: "if" ::
    "exit_completes(status," :: "ended.typed_failures)" :: "{" :: normal :: "rt," :: "fiber," ::
    "status," :: "result);" :: "}" :: "else" :: "if" :: "status" :: "==" :: "EXIT_FAILED" :: "{" ::
    untyped :: "rt," :: "ended.fiber_id," :: "FAILURE_EXIT," :: "result," :: "false);" :: "}" ::
    "else" :: "{" :: unknown ::
    rest := exited | none
  guard (rest == [
    "rt,", "ended.fiber_id,", "FAILURE_ABI,", "status,", "false);", "}", "ended.phase", "=",
    "TASK_ENDED;", "ended.bound", "=", "false;", "ended.leased", "=", "false;", "set_task(inout",
    "rt,", "task,", "ended);", "let", "_", "=", "fiber_destroy(inout", "rt.fibers,", "fiber);"])
  return ⟨← parseRoute normal, ← parseRoute normal, ← parseRoute untyped, ← parseRoute unknown⟩

def handler : Handler := ⟨.complete, .complete, .failed, .failed⟩

theorem handler_decoded : parseHandler taskBodies = some handler := by decide +kernel

theorem missing_record :
    parseHandler (taskBodies.map (·.erase "rt.records.push(TaskRecord")) = none := by decide +kernel

theorem missing_cancel :
    parseHandler (taskBodies.map (·.erase "fiber_cancel(inout")) = none := by
  decide +kernel

def Handler.route (h : Handler) (typed : Bool) (status : UInt64) : Route :=
  if status = completeCode ∨ status = cancelledCode then h.normal
  else if status = failedCode then if typed then h.typed else h.untyped
  else h.unknown

theorem routes (typed : Bool) (status : UInt64) :
    handler.route typed status = .complete ↔
      status = completeCode ∨ status = cancelledCode ∨ status = failedCode ∧ typed := by
  unfold Handler.route handler
  simp only
  grind

theorem distinct_codes : failedCode ≠ completeCode ∧ cancelledCode ≠ completeCode ∧
    failedCode ≠ cancelledCode := by decide +kernel

-- The return route is selected only after the handler has recorded
-- the exit. A typed failure can therefore complete its join without
-- claiming successful cleanup.
def Handler.finish (h : Handler) (typed : Bool) (status : UInt64)
    (c : Cleanup) (p : Policy) (s : Cell) : Action × Route :=
  (c.recordExit p completeCode status s.cancelled s.tickets.remaining, h.route typed status)

theorem exit_history (epoch n : Nat) (ns : List Notice) (status : UInt64) (typed : Bool)
    (ready : active true ns) :
    ∃ h c p, parseHandler taskBodies = some h ∧
      parseCleanup taskSource finishSource = some c ∧ parse source = some p ∧
      let s := run p (fresh epoch n) (project c none ns)
      let result := h.finish typed status c p s
      result.1 = action p s (.exit (status == completeCode)) ∧
      (result.1 = .claim ↔ status = completeCode ∧
        (attempts ns).any Attempt.active = false ∧ drainedBatch epoch n ns) ∧
      (result.1 = .detach ↔ status ≠ completeCode ∨
        (attempts ns).any Attempt.active = true ∨ ¬ drainedBatch epoch n ns) ∧
      (result.2 = .complete ↔ status = completeCode ∨ status = cancelledCode ∨
        status = failedCode ∧ typed) := by
  obtain ⟨c, p, dc, dp, _, effect, claim, detach⟩ :=
    cleanup_history epoch n ns completeCode status ((available epoch n ns).mpr ready)
  exact ⟨handler, c, p, handler_decoded, dc, dp, effect, claim, detach, routes typed status⟩

theorem cancelled_or_failed (epoch n : Nat) (ns : List Notice) (status : UInt64)
    (ready : active true ns) (bad : status = cancelledCode ∨ status = failedCode) :
    ∃ h c p, parseHandler taskBodies = some h ∧
      parseCleanup taskSource finishSource = some c ∧ parse source = some p ∧
      let s := run p (fresh epoch n) (project c none ns)
      h.finish true status c p s = (.detach, .complete) := by
  obtain ⟨h,c,p,dh,dc,dp,_,_,detach,route⟩ := exit_history epoch n ns status true ready
  refine ⟨h,c,p,dh,dc,dp,Prod.ext (detach.mpr (.inl ?_)) (route.mpr ?_)⟩
  · have := distinct_codes
    grind
  · grind

end Vesper.TaskExit

namespace Vesper.TaskExit
open FiberLease.Worker QueueCorrespondence

abbrev Reply (α σ β : Type) := Option (NativeEvent α σ β)

-- Observe each scheduler answer with the scope state at that time.
-- Terminal reports can arrive before, between or after any two answers.
def observe (select : β → Bool) (scope : Nat → σ → Bool) (done : Nat → List Completion)
    (view : (σ → Bool) → NativeEvent α σ β → Notice) (i : Nat) :
    List (Reply α σ β) → List Notice
  | [] => (done i).map Notice.terminal
  | r :: rs => (done i).map Notice.terminal ++
      (match r with
       | some v => if select v.1.owner then [view (scope i) v] else []
       | none => []) ++ observe select scope done view (i+1) rs

def resumeView (lookup : σ → Bool) (v : NativeEvent α σ β) : Notice :=
  .resume ⟨v.2.2,v.1.cancelled lookup,v.2.1.point⟩

theorem answers_agree (select : β → Bool) (scope : Nat → σ → Bool)
    (done : Nat → List Completion) (tags : Operation → UInt32) (i : Nat)
    (rs : List (Reply α σ β))
    (ok : ∀ v, some v ∈ rs → ∀ lookup : σ → Bool,
      ∃ d, parseDispatch dispatchSource = some d ∧
        (incoming lookup v).notice d tags = resumeView lookup v) :
    observe select scope done (fun f v => (incoming f v).notice dispatch tags) i rs =
      observe select scope done resumeView i rs := by
  induction rs generalizing i with
  | nil => rfl
  | cons r rs ih =>
    simp only [observe]
    rw [ih (i+1) (fun v mem => ok v (List.mem_cons_of_mem _ mem))]
    cases r with
    | none => rfl
    | some v =>
      obtain ⟨d, parsed, eq⟩ := ok v (by simp) (scope i)
      rw [dispatch_decoded] at parsed
      cases parsed
      simp only [eq]

theorem terminals_keep (b : Bool) (cs : List Completion) (ns : List Notice) :
    active b (cs.map Notice.terminal ++ ns) = active b ns := by
  induction cs with
  | nil => rfl
  | cons c cs ih => simp only [List.map_cons, List.cons_append, active, ih]

theorem answers_live (select : β → Bool) (scope : Nat → σ → Bool)
    (done : Nat → List Completion) (i : Nat) (rs : List (Reply α σ β)) :
    active true (observe select scope done resumeView i rs) := by
  induction rs generalizing i with
  | nil => simpa [observe, active] using terminals_keep true (done i) []
  | cons r rs ih =>
    simp only [observe, List.append_assoc, terminals_keep]
    cases r with
    | none => exact ih (i+1)
    | some v =>
      cases sel : select v.1.owner <;> simpa [sel, resumeView, active] using ih (i+1)

theorem scheduled_exit (tags : Operation → UInt32)
    (inputs : List (QueueCorrespondence.Input α σ β)) (rest : Cursor)
    (fits : Representable rest ⟨scheduler_new,⟨#[],[]⟩⟩ (drive tags ⟨#[],[]⟩ inputs).1) :
    ∃ answers final, QueueCorrespondence.run rest ⟨scheduler_new,⟨#[],[]⟩⟩
        (drive tags ⟨#[],[]⟩ inputs).1 = some (answers,final) ∧
      ∀ (select : β → Bool) (scope : Nat → σ → Bool) (done : Nat → List Completion)
        (epoch n : Nat) (status : UInt64) (typed : Bool),
      ∃ d h c p, parseDispatch dispatchSource = some d ∧ parseHandler taskBodies = some h ∧
        parseCleanup taskSource finishSource = some c ∧ parse source = some p ∧
        let ns := observe select scope done (fun f v => (incoming f v).notice d tags) 0 answers
        let ref := observe select scope done resumeView 0 answers
        let s := FiberLease.Worker.run p (fresh epoch n) (project c none ns)
        let result := h.finish typed status c p s
        ns = ref ∧
        (result.1 = .claim ↔ status = completeCode ∧
          (attempts ref).any Attempt.active = false ∧ drainedBatch epoch n ref) ∧
        (result.1 = .detach ↔ status ≠ completeCode ∨
          (attempts ref).any Attempt.active = true ∨ ¬ drainedBatch epoch n ref) ∧
        (result.2 = .complete ↔ status = completeCode ∨ status = cancelledCode ∨
          status = failedCode ∧ typed) := by
  obtain ⟨answers, final, replay, valid⟩ := issued_history tags inputs rest fits
  refine ⟨answers, final, replay, ?_⟩
  intro select scope done epoch n status typed
  obtain ⟨h,c,p,dh,dc,dp,_,claim,detach,route⟩ :=
    exit_history epoch n _ status typed (answers_live select scope done 0 answers)
  refine ⟨dispatch,h,c,p,dispatch_decoded,dh,dc,dp,?_⟩
  dsimp only
  rw [answers_agree select scope done tags 0 answers valid]
  exact ⟨rfl,claim,detach,route⟩

inductive ExitField where
  | status | result
  deriving DecidableEq

structure ReturnPath where
  write : ExitField
  parked : Bool
  status : ExitField
  result : ExitField
  checkEvidence : Bool
  deriving DecidableEq

def exitField : String → Option ExitField
  | "ctx.exit_status," => some .status
  | "ctx.result," => some .result
  | _ => none

-- Read the exit assignment separately from both projections. A stale
-- status and an entry result with the same value can mask a swapped field.
def parseReturn (bodies : List (List String)) : Option ReturnPath := do
  let [main,start,runFiber,state,outcome,resume,states,lookup] := bodies | none
  guard (states == ["Created", "=", "0,", "Running", "=", "1,", "Parked", "=", "2,", "Exited", "=", "3,",
    "Poisoned", "=", "4,"])
  guard (lookup == ["{", "[", "Self::Created,", "Self::Running,", "Self::Parked,", "Self::Exited,",
    "Self::Poisoned,", "]", ".into_iter()", ".find(|state|", "*state", "as", "u32", "==", "raw)"])
  guard (state == ["{", "FiberState::from_raw(self.ctx().state).unwrap_or(FiberState::Poisoned)"])
  guard (start == ["->", "Outcome", "{", "debug_assert_eq!(self.state(),", "FiberState::Created);",
    "self.run(None);", "Box::new(self).into_outcome()"])
  guard (runFiber == ["Option<ResumeSignal>)", "{", "let", "c", "=", "self.ctx.as_ptr();", "let", "capture", "=",
    "crate::unwind::capture::begin(self.capture_scheduler,", "self.stack.top()", "as", "u64);",
    "unsafe", "{", "let", "mut", "signal", "=", "signal.unwrap_or_default();",
    "signal.data_base", "=", "self.data.base();", "(*c).resume", "=", "signal;",
    "(*c).data_base", "=", "self.data.base();", "(*c).data_len", "=", "self.data.len()", "as",
    "u64;", "(*c).state", "=", "FiberState::Running", "as", "u32;", "(*c).generation", "=",
    "next_generation((*c).generation)", ".expect(\"created", "or", "parked", "generation",
    "must", "have", "a", "successor\");", "vesper_fiber_switch(", "&raw", "mut",
    "(*c).scheduler_sp,", "(*c).saved_sp,", "&raw", "const", "(*c).resume", "as", "u64,", ");",
    "}", "self.scheduler_image", "=", "capture.finish();", "self.data.release_retired();",
    "if", "self.state()", "==", "FiberState::Parked", "{", "self.parks", "+=", "1;", "}"])
  let "ctx:" :: "*mut" :: "FiberContext," :: "_arg:" :: "u64)" :: "->" :: "!" :: "{" ::
    "unsafe" :: "{" :: "let" :: "entry:" :: "EntryFn" :: "=" :: "std::mem::transmute::<u64," ::
    "EntryFn>((*ctx).entry);" :: "let" :: "status" :: "=" :: "entry(ctx," ::
    "(*ctx).entry_arg);" :: write :: "=" :: "status;" :: "(*ctx).state" :: "=" :: tag ::
    "as" :: "u32;" :: "let" :: "mut" :: "discarded" :: "=" :: "0u64;" ::
    "vesper_fiber_switch(&mut" :: "discarded," :: "(*ctx).scheduler_sp," :: "0);" :: "}" ::
    "std::process::abort()" :: [] := main | none
  let "->" :: "Outcome" :: "{" :: "match" :: "self.state()" :: "{" :: "FiberState::Parked" ::
    "=>" :: "Outcome::Parked(Parked" :: "{" :: "fiber:" :: "self" :: "})," :: "_" :: "=>" ::
    "{" :: "let" :: "ctx" :: "=" :: "self.ctx();" :: "Outcome::Exited(Exit" :: "{" ::
    "fiber_id:" :: "ctx.fiber_id," :: "status:" :: status :: "result:" :: result :: "data:" ::
    "self.data.bytes().to_vec()," :: "parks:" :: "self.parks," :: "data_relocations:" ::
    "self.data.relocations()," :: "})" :: "}" :: "}" :: [] := outcome | none
  let "Resumption)" :: "->" :: "Result<Outcome," :: "Rejected>" :: "{" :: "let" :: "parked" ::
    "=" :: "self.fiber.ctx().park.evidence;" :: "if" :: "resumption.evidence" :: op ::
    "parked" :: "{" :: "return" :: "Err(Rejected" :: "{" :: "error:" ::
    "ResumeError::WrongEvidence" :: "{" :: "parked," :: "offered:" :: "resumption.evidence," ::
    "}," :: "continuation:" :: "self," :: "});" :: "}" :: "self.fiber.run(Some(ResumeSignal" ::
    "{" :: "kind:" :: "resumption.kind" :: "as" :: "u32," :: "value:" :: "resumption.value," ::
    "evidence:" :: "resumption.evidence," :: "..Default::default()" :: "}));" ::
    "Ok(self.fiber.into_outcome())" :: [] := resume | none
  let field ← match write with
    | "(*ctx).exit_status" => some ExitField.status
    | "(*ctx).result" => some ExitField.result
    | _ => none
  let park ← match tag with
    | "FiberState::Exited" => some false
    | "FiberState::Parked" => some true
    | _ => none
  let check ← match op with
    | "!=" => some true
    | "==" => some false
    | _ => none
  return ⟨field,park,← exitField status,← exitField result,check⟩

def returnPath : ReturnPath := ⟨.status,false,.status,.result,true⟩

theorem return_decoded : parseReturn returnBodies = some returnPath := by decide +kernel

theorem missing_status :
    parseReturn (returnBodies.map (·.erase "status;")) = none := by decide +kernel

inductive Request where
  | start
  | resume (parked offered : UInt64)

def Request.valid : Request → Bool
  | .start => true
  | .resume parked offered => parked == offered

structure ExitWords where
  id : UInt64
  status : UInt64
  result : UInt64
  parks : Nat
  deriving DecidableEq

def ExitWords.fetch (w : ExitWords) : ExitField → UInt64
  | .status => w.status
  | .result => w.result

def ExitWords.store (w : ExitWords) (v : UInt64) : ExitField → ExitWords
  | .status => { w with status := v }
  | .result => { w with result := v }

inductive Returned where
  | rejected | parked | exited (w : ExitWords)
  deriving DecidableEq

-- Project the fields read by the exit adapter. The continuation supplies
-- the status and the context at entry return. It is never called when
-- the resumption is rejected. Assume the return switch and data cleanup
-- finish and preserve these context fields.
def ReturnPath.call (p : ReturnPath) (request : Request)
    (runEntry : Unit → UInt64 × ExitWords) : Returned :=
  let accept := match request with
    | .start => true
    | .resume _ _ => request.valid == p.checkEvidence
  if !accept then .rejected else
  let (v,w) := runEntry ()
  let c := w.store v p.write
  if p.parked then .parked else
  .exited ⟨c.id,c.fetch p.status,c.fetch p.result,c.parks⟩

theorem returned (p : ReturnPath) (decoded : parseReturn returnBodies = some p)
    (r : Request) (f : Unit → UInt64 × ExitWords) :
    p.call r f = if r.valid then .exited { (f ()).2 with status := (f ()).1 } else .rejected := by
  rw [return_decoded] at decoded
  cases decoded
  cases r with
  | start => rfl
  | resume a b =>
    by_cases eq : a = b <;>
      simp [ReturnPath.call, returnPath, Request.valid, eq, ExitWords.store, ExitWords.fetch]

theorem mismatch (p : ReturnPath) (decoded : parseReturn returnBodies = some p)
    (a b : UInt64) (h : a ≠ b) (f g : Unit → UInt64 × ExitWords) :
    p.call (.resume a b) f = .rejected ∧ p.call (.resume a b) g = .rejected := by
  simp [returned p decoded, Request.valid, h]

theorem wrong_projection (v : UInt64) (w : ExitWords) (ne : w.result ≠ v) :
    ({returnPath with status := .result} : ReturnPath).call .start (fun _ => (v,w)) ≠
      .exited {w with status := v} := by
  change Returned.exited ⟨w.id,w.result,w.result,w.parks⟩ ≠ _
  simp [ne]

theorem scheduled_return (tags : Operation → UInt32)
    (inputs : List (QueueCorrespondence.Input α σ β)) (rest : Cursor)
    (fits : Representable rest ⟨scheduler_new,⟨#[],[]⟩⟩ (drive tags ⟨#[],[]⟩ inputs).1) :
    ∃ answers final, QueueCorrespondence.run rest ⟨scheduler_new,⟨#[],[]⟩⟩
        (drive tags ⟨#[],[]⟩ inputs).1 = some (answers,final) ∧
      ∀ (select : β → Bool) (scope : Nat → σ → Bool) (done : Nat → List Completion)
        (epoch n : Nat) (typed : Bool) (req : Request) (entry : Unit → UInt64 × ExitWords),
      req.valid →
      ∃ path w d h c p, parseReturn returnBodies = some path ∧
        path.call req entry = .exited w ∧
        w = { (entry ()).2 with status := (entry ()).1 } ∧
        parseDispatch dispatchSource = some d ∧ parseHandler taskBodies = some h ∧
        parseCleanup taskSource finishSource = some c ∧ parse source = some p ∧
        let ns := observe select scope done (fun f v => (incoming f v).notice d tags) 0 answers
        let ref := observe select scope done resumeView 0 answers
        let s := FiberLease.Worker.run p (fresh epoch n) (project c none ns)
        let status := (entry ()).1
        let result := h.finish typed w.status c p s
        ns = ref ∧
        (result.1 = .claim ↔ status = completeCode ∧
          (attempts ref).any Attempt.active = false ∧ drainedBatch epoch n ref) ∧
        (result.1 = .detach ↔ status ≠ completeCode ∨
          (attempts ref).any Attempt.active = true ∨ ¬ drainedBatch epoch n ref) ∧
        (result.2 = .complete ↔ status = completeCode ∨ status = cancelledCode ∨
          status = failedCode ∧ typed) := by
  obtain ⟨answers,final,replay,all⟩ := scheduled_exit tags inputs rest fits
  refine ⟨answers,final,replay,?_⟩
  intro select scope done epoch n typed req entry ok
  obtain ⟨d,h,c,p,dispatch,handler,cleanup,policy,conclusion⟩ :=
    all select scope done epoch n (entry ()).1 typed
  exact ⟨returnPath,{ (entry ()).2 with status := (entry ()).1 },d,h,c,p,return_decoded,
    by rw [returned _ return_decoded,ite_eq_left ok],rfl,dispatch,handler,cleanup,policy,conclusion⟩

end Vesper.TaskExit
