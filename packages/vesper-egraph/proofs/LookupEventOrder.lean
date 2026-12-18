namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Shifter := UInt64 → UInt64 → UInt32 → P → Unit × P

def shiftLoop (base : Shifter) : Nat → Shifter
  | 0 => base
  | n+1 => openr1 (shiftLoop base n)

def replaceEvent (p : P) (i : UInt64) (v : UInt32) :=
  { p with ev := p.ev.setIfInBounds i.toNat v }

theorem replace_event (p : P) (i : UInt64) (left right : List UInt32) (old new : UInt32)
    (events : p.ev.toList = left ++ old :: right) (pos : i.toNat = left.length) :
    (replaceEvent p i new).ev.toList = left ++ new :: right := by
  rw [replaceEvent, Array.toList_setIfInBounds, events, pos, List.set_append_right _ _ (Nat.le_refl _)]
  simp

/-- Three control-flow edges copy the preceding event into the vacant slot. -/
def shiftCost := 3

theorem shift_step (base : Shifter) (p : P) (i checkpoint : UInt64) (kind v : UInt32)
    (lt : checkpoint < i) (hit : p.ev[(i-1).toNat]? = some v) (n : Nat) :
    shiftLoop base (n+1) i checkpoint kind p =
      shiftLoop base n (i-1) checkpoint kind (replaceEvent p i v) ∧
    «$block_start_node_at_1$fuel» (m := Option) (n+shiftCost) i checkpoint kind p =
      «$block_start_node_at_1$fuel» n (i-1) checkpoint kind (replaceEvent p i v) := by
  have out : ¬ i ≤ checkpoint := by
    rw [UInt64.le_iff_toNat_le]
    rw [UInt64.lt_iff_toNat_lt] at lt
    omega
  unfold shiftCost
  simp only [shiftLoop, openr1, «$block_start_node_at_1$fuel», «$block_start_node_at_4$fuel»,
    «$block_start_node_at_5$fuel», out, decide_false, Bool.false_eq_true, ite_false,
    (at_exact ..).1, hit, Option.getD_some]
  exact ⟨rfl,rfl⟩

theorem shift_done (base : Shifter) (p : P) (checkpoint : UInt64) (kind : UInt32) (n : Nat) :
    let result := ((), replaceEvent p checkpoint (nodeEvent + kind))
    shiftLoop base (n+1) checkpoint checkpoint kind p = result ∧
    «$block_start_node_at_1$fuel» (m := Option) (n+shiftCost) checkpoint checkpoint kind p = some result := by
  unfold shiftCost
  simp only [shiftLoop, openr1, «$block_start_node_at_1$fuel», «$block_start_node_at_3$fuel»,
    «$block_start_node_at_2$fuel», UInt64.le_refl, decide_true, ite_true]
  exact ⟨rfl,rfl⟩

theorem shift_all (base : Shifter) (p : P) (i checkpoint : UInt64) (kind hole : UInt32)
    (left pending right : List UInt32)
    (events : p.ev.toList = (left ++ pending.reverse) ++ hole :: right)
    (start : checkpoint.toNat = left.length)
    (pos : i.toNat = left.length + pending.length) :
    let result := ((), { p with ev := (left ++ (nodeEvent + kind) :: (pending.reverse ++ right)).toArray })
    Settles (fun n => some (shiftLoop base n i checkpoint kind p)) result ∧
    Settles (fun n => «$block_start_node_at_1$fuel» n i checkpoint kind p) result := by
  induction pending generalizing p i hole right with
  | nil =>
    simp only [List.reverse_nil, List.append_nil] at events
    have same : i = checkpoint := UInt64.toNat_inj.mp (by simpa [start] using pos)
    subst i
    have written := replace_event p checkpoint left right hole (nodeEvent + kind) events start
    have result : replaceEvent p checkpoint (nodeEvent + kind) =
        { p with ev := (left ++ (nodeEvent + kind) :: right).toArray } := by
      have eq := congrArg List.toArray written
      rw [Array.toArray_toList] at eq
      unfold replaceEvent at *
      rw [← eq]
    refine ⟨⟨1, fun n ge => ?_⟩, ⟨shiftCost, fun n ge => ?_⟩⟩
    · obtain ⟨n,rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
      dsimp only
      rw [(shift_done base p checkpoint kind n).1, result]
      rfl
    · obtain ⟨n,rfl⟩ : ∃ m, n = m+shiftCost := ⟨n-shiftCost, by omega⟩
      dsimp only
      rw [(shift_done base p checkpoint kind n).2, result]
      rfl
  | cons v vs ih =>
    have lt : checkpoint < i := by
      rw [UInt64.lt_iff_toNat_lt]
      rw [List.length_cons] at pos
      omega
    let seen := left ++ vs.reverse
    have full : p.ev.toList = seen ++ v :: hole :: right := by
      simpa [seen] using events
    have count : (i-1).toNat = seen.length := by
      rw [List.length_cons] at pos
      rw [UInt64.toNat_sub_of_le i 1 (UInt64.le_iff_toNat_le.mpr (by change 1 ≤ _; omega)), UInt64.toNat_one]
      simp [seen, pos]
    have hit : p.ev[(i-1).toNat]? = some v := by
      rw [← Array.getElem?_toList, full, count, List.getElem?_append_right (Nat.le_refl _), Nat.sub_self]
      rfl
    have step : (replaceEvent p i v).ev.toList = seen ++ v :: v :: right := by
      have newer := replace_event p i (seen ++ [v]) right hole v
        (by simp [full]) (by simp [seen, pos])
      simpa using newer
    obtain ⟨⟨a,code⟩,⟨b,fuel⟩⟩ := ih (replaceEvent p i v) (i-1) v (v :: right) step
      (by simpa [seen] using count)
    refine ⟨⟨a+1, fun n ge => ?_⟩, ⟨b+shiftCost, fun n ge => ?_⟩⟩
    · obtain ⟨n,rfl⟩ : ∃ m, n = m+1 := ⟨n-1, by omega⟩
      dsimp only
      rw [(shift_step base p i checkpoint kind v lt hit n).1]
      simpa [replaceEvent] using code n (by omega)
    · obtain ⟨n,rfl⟩ : ∃ m, n = m+shiftCost := ⟨n-shiftCost, by omega⟩
      dsimp only
      rw [(shift_step base p i checkpoint kind v lt hit n).2]
      simpa [replaceEvent] using fuel n (by omega)

def opened (p : P) (left right : List UInt32) (kind : UInt32) :=
  { p with ev := (left ++ (nodeEvent + kind) :: right).toArray }

theorem checkpoint_exact (base : Shifter) (p : P) (checkpoint : UInt64) (kind : UInt32)
    (left right : List UInt32) (events : p.ev.toList = left ++ right)
    (pos : checkpoint.toNat = left.length) (width : p.ev.size < 2^64) :
    Settles (fun n => some (openr (shiftLoop base n) p checkpoint kind)) ((),opened p left right kind) ∧
    Settles (fun n => «start_node_at$fuel» n p checkpoint kind) ((),opened p left right kind) := by
  have size : p.ev.size = left.length + right.length := by
    rw [← Array.length_toList, events, List.length_append]
  have shifts := shift_all base { p with ev := p.ev.push 0 } p.ev.size.toUInt64 checkpoint kind 0
    left right.reverse [] (by simp [events]) pos
    (by rw [show p.ev.size.toUInt64.toNat = p.ev.size from Nat.mod_eq_of_lt width, List.length_reverse, size])
  simp only [List.reverse_reverse, List.append_nil] at shifts
  obtain ⟨code,⟨n,fuel⟩⟩ := shifts
  refine ⟨code,⟨n+2, fun m ge => ?_⟩⟩
  obtain ⟨m,rfl⟩ : ∃ k, m = k+2 := ⟨m-2, by omega⟩
  simp only [«start_node_at$fuel», «$block_start_node_at_0$fuel»]
  exact fuel m (by omega)

def tokenEvents (events : List UInt32) :=
  (events.filter (fun v => decide (v < nodeEvent))).map UInt32.toNat

def InOrder (p : P) := tokenEvents p.ev.toList = List.range p.pos.toNat

theorem indexed_frame (p : P) (n : Nat) :
    (indexed p n).ev = p.ev ∧ (indexed p n).pos = p.pos := by
  induction n with
  | zero => exact ⟨rfl,rfl⟩
  | succ n ih =>
    rw [indexed, indexOne]
    split <;> exact ih

theorem ordered_parser (source : Array UInt8) (t : Tokens) (d : Diags)
    (syms diagnostics depth : UInt64) :
    InOrder (indexResult (parseInput source t d syms diagnostics depth)) := by
  let p := parseInput source t d syms diagnostics depth
  have frame := indexed_frame p p.ntok.toNat
  change tokenEvents (indexed p p.ntok.toNat).ev.toList = List.range (indexed p p.ntok.toNat).pos.toNat
  rw [frame.1, frame.2]
  rfl

theorem advance_order (p : P) (order : InOrder p) (fits : p.pos.toNat < 2^31) :
    InOrder (advance p) := by
  have incPos : (inc p.pos).toNat = p.pos.toNat + 1 := by
    change (p.pos+1).toNat = _
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  obtain ⟨small, same⟩ := event_code p.pos fits
  have code : (narrow p.pos).toNat = p.pos.toNat := by
    rw [← wide_exact, same]
  unfold InOrder tokenEvents at *
  simp [advance, incPos, List.range_succ, small, code, order]

theorem path_order {p q : P} {i : UInt64} (path : ToOperator i p q) (fits : i.toNat < 2^31)
    (order : InOrder p) : InOrder (advance q) := by
  induction path with
  | here pos => exact advance_order _ order (by rw [pos]; exact fits)
  | next lt _ _ ih => exact ih (advance_order _ order (by omega))

theorem marker_bound (kind : UInt32) (small : kind.toNat < 2^31 - 1) :
    ¬ nodeEvent + kind < nodeEvent := by
  have base : nodeEvent.toNat = 2^31 := by decide
  rw [UInt32.lt_iff_toNat_lt, UInt32.toNat_add, Nat.mod_eq_of_lt (by omega)]
  omega

theorem emitted_order (p : P) (kind : UInt32) (small : kind.toNat < 2^31 - 1)
    (order : InOrder p) :
    InOrder (start_node p kind).2 ∧ InOrder (finish_node p).2 := by
  rw [(marker_words p kind).1, (marker_words p kind).2]
  unfold InOrder tokenEvents at *
  simp [order, marker_bound kind small, show ¬endMarker < nodeEvent from by decide]

theorem checkpoint_order (p : P) (left right : List UInt32) (kind : UInt32)
    (events : p.ev.toList = left ++ right) (small : kind.toNat < 2^31 - 1)
    (order : InOrder p) : InOrder (opened p left right kind) := by
  unfold InOrder tokenEvents at *
  rw [events] at order
  simpa [opened, marker_bound kind small] using order

theorem event_fresh (p : P) (order : InOrder p) (token : UInt32) (raw : token < nodeEvent)
    (left right : List UInt32) (events : p.ev.toList = left ++ token :: right) :
    token ∉ right := by
  have unique : (tokenEvents p.ev.toList).Nodup := by
    rw [order]
    exact List.nodup_range
  rw [events] at unique
  have parts : (tokenEvents left ++ token.toNat :: tokenEvents right).Nodup := by
    simpa [tokenEvents, raw] using unique
  have tail := (List.nodup_cons.mp (List.nodup_append.mp parts).2.1).1
  exact fun mem => tail (List.mem_map.mpr ⟨token, List.mem_filter.mpr ⟨mem, by simpa using raw⟩, rfl⟩)

theorem event_exists (p : P) (order : InOrder p) (token : UInt32) (consumed : token.toNat < p.pos.toNat) :
    ∃ left right, p.ev.toList = left ++ token :: right ∧ token ∉ right := by
  have mem : token.toNat ∈ tokenEvents p.ev.toList := by
    rw [order]
    exact List.mem_range.mpr consumed
  obtain ⟨v, found, same⟩ := List.mem_map.mp mem
  have eq : v = token := UInt32.toNat_inj.mp same
  subst v
  obtain ⟨written, code⟩ := List.mem_filter.mp found
  obtain ⟨left, right, events⟩ := List.mem_iff_append.mp written
  exact ⟨left,right,events,event_fresh p order token (of_decide_eq_true code) left right events⟩

theorem ordered_ahead (write : Positions) (read : Ahead) (l : L) (order : InOrder l.p)
    (index : UInt64) (current : ast_idx l 0 = index)
    (consumed : index < l.p.pos) (within : l.p.pos ≤ l.p.ntok)
    (size : l.p.ntok.toNat < 2^31) (width : l.p.ev.size < 2^32) :
    ∃ left right, l.p.ev.toList = left ++ narrow index :: right ∧
      Settles (fun n =>
        let (_, q) := openo (positionLoop write n) l
        some (openO (aheadLoop read n) q)) (readsIndex l.p.t right) ∧
      Settles (fun n => do
        let (_, q) ← «index_events$fuel» n l
        «index_ahead$fuel» n q) (readsIndex l.p.t right) ∧
      (readsIndex l.p.t right = true ↔
        ∃ v, right.find? (visibleEvent l.p.t) = some v ∧ IndexEvent l.p.t v) := by
  rw [UInt64.lt_iff_toNat_lt] at consumed
  rw [UInt64.le_iff_toNat_le] at within
  obtain ⟨raw, back⟩ := event_code index (by omega)
  have code : (narrow index).toNat = index.toNat := by rw [← wide_exact, back]
  obtain ⟨left, right, events, fresh⟩ := event_exists l.p order (narrow index) (by omega)
  have len := congrArg List.length events
  simp only [Array.length_toList, List.length_append, List.length_cons] at len
  obtain ⟨actual, fuel⟩ := appended_ahead write read l (narrow index)
    (by omega) raw (current.trans back.symm) left right events (by omega) (by omega) fresh
  exact ⟨left, right, events, actual, fuel, reads_index_iff _ _⟩

theorem checkpoint_emits (base : Shifter) (p : P) (order : InOrder p) (checkpoint : UInt64)
    (valid : checkpoint.toNat ≤ p.ev.size) (kind : UInt32) (small : kind.toNat < 2^31 - 1)
    (width : p.ev.size < 2^64) :
    ∃ q : P, InOrder q ∧
      Settles (fun n => some (openr (shiftLoop base n) p checkpoint kind)) ((),q) ∧
      Settles (fun n => «start_node_at$fuel» n p checkpoint kind) ((),q) := by
  let left := p.ev.toList.take checkpoint.toNat
  let right := p.ev.toList.drop checkpoint.toNat
  have split : p.ev.toList = left ++ right := (List.take_append_drop ..).symm
  have pos : checkpoint.toNat = left.length := by
    rw [show left = p.ev.toList.take checkpoint.toNat from rfl, List.length_take, Array.length_toList,
      Nat.min_eq_left valid]
  exact ⟨opened p left right kind, checkpoint_order p left right kind split small order,
    checkpoint_exact base p checkpoint kind left right split pos width⟩

theorem bump_emits (base : Skipping) (p : P) (order : InOrder p)
    (count : p.ntok.toNat = p.t.kind.size) (fits : p.ntok.toNat < 2^31)
    (i : UInt64) (atRow : AtOperator p.t p.pos i) (live : token_kind p.t i ≠ k_eof) :
    ∃ q : P, InOrder q ∧
      Settles (fun n => some (openU (openV (skipLoop base n)) p)) (i,q) ∧
      Settles (fun n => «bump$fuel» n p) (i,q) := by
  obtain ⟨u, path⟩ := to_operator p i atRow
  have limit := atRow.2.1
  exact ⟨advance u, path_order path (by omega) order, trace_bump base count atRow live path⟩

end Lookup.Vesper.InternerProof
