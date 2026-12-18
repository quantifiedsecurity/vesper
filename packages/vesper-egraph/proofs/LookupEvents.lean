namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev Synchronizer := UInt64 → L → Unit × L

def syncLoop (base : Synchronizer) : Nat → Synchronizer
  | 0 => base
  | n+1 => openY1 (syncLoop base n)

def nextEvent (l : L) := { l with evc := inc l.evc }

def mismatch (l : L) := { l with desync := inc l.desync }

def nodeEvent : UInt32 := 2147483648

theorem ast_token (l : L) (i : UInt64) : ast_tk l i = token_kind l.p.t i := by
  change tk l.p i = _
  exact tk_exact l.p i

inductive SyncTrace (i : UInt64) : L → L → Prop
  | absent {l : L} (missing : l.p.ev[l.evc.toNat]? = none) : SyncTrace i l (mismatch l)
  | matchToken {l : L} {e : UInt32} (hit : l.p.ev[l.evc.toNat]? = some e)
      (small : e < nodeEvent) (same : w e = i) : SyncTrace i l (nextEvent l)
  | wrongToken {l : L} {e : UInt32} (hit : l.p.ev[l.evc.toNat]? = some e)
      (small : e < nodeEvent) (other : w e ≠ i)
      (token : trivia_kind (token_kind l.p.t (w e)) = false) : SyncTrace i l (mismatch (nextEvent l))
  | marker {l u : L} {e : UInt32} (hit : l.p.ev[l.evc.toNat]? = some e)
      (large : ¬ e < nodeEvent) (more : SyncTrace i (nextEvent l) u) : SyncTrace i l u
  | trivia {l u : L} {e : UInt32} (hit : l.p.ev[l.evc.toNat]? = some e)
      (small : e < nodeEvent) (other : w e ≠ i)
      (blank : trivia_kind (token_kind l.p.t (w e)) = true)
      (more : SyncTrace i (nextEvent l) u) : SyncTrace i l u

theorem sync_total (i : UInt64) (l : L) (width : l.p.ev.size < 2^64) : ∃ u, SyncTrace i l u := by
  induction h : l.p.ev.size - l.evc.toNat generalizing l with
  | zero => exact ⟨_, .absent (Array.getElem?_eq_none (by omega))⟩
  | succ n ih =>
    have live : l.evc.toNat < l.p.ev.size := by omega
    have step : (nextEvent l).evc.toNat = l.evc.toNat + 1 := by
      change (l.evc + 1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have tail : (nextEvent l).p.ev.size - (nextEvent l).evc.toNat = n := by
      rw [step]
      change l.p.ev.size - _ = _
      omega
    have go := ih (nextEvent l) width tail
    let e := l.p.ev[l.evc.toNat]
    have hit : l.p.ev[l.evc.toNat]? = some e := Array.getElem?_eq_getElem live
    by_cases small : e < nodeEvent
    · by_cases same : w e = i
      · exact ⟨_, .matchToken hit small same⟩
      cases blank : trivia_kind (token_kind l.p.t (w e)) with
      | false => exact ⟨_, .wrongToken hit small same blank⟩
      | true => exact ⟨_, .trivia hit small same blank go.choose_spec⟩
    · exact ⟨_, .marker hit small go.choose_spec⟩

theorem sync_fields {i : UInt64} {l u : L} (path : SyncTrace i l u) :
    u = { l with evc := u.evc, desync := u.desync } ∧
    (u.desync = l.desync ∨ u.desync = inc l.desync) := by
  induction path with
  | absent => exact ⟨rfl, .inr rfl⟩
  | matchToken => exact ⟨rfl, .inl rfl⟩
  | wrongToken => exact ⟨rfl, .inr rfl⟩
  | marker _ _ _ ih | trivia _ _ _ _ _ ih => exact ih

def SyncResult (l u : L) (i : UInt64) (base : Synchronizer) :=
  Settles (fun n => some (syncLoop base n i l)) ((),u) ∧
  Settles (fun n => «$block_sync_1$fuel» n i l) ((),u)

theorem sync_empty (l : L) (i : UInt64) (base : Synchronizer)
    (missing : l.p.ev[l.evc.toNat]? = none) : SyncResult l (mismatch l) i base := by
  refine ⟨⟨1,?_⟩,⟨2,?_⟩⟩
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    simp only [syncLoop, openY1, missing]
    rfl
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+2 := ⟨n-2, by omega⟩
    simp only [«$block_sync_1$fuel», «$block_sync_5$fuel», missing]
    rfl

theorem sync_match (l : L) (i : UInt64) (base : Synchronizer)
    (e : UInt32) (hit : l.p.ev[l.evc.toNat]? = some e)
    (small : e < nodeEvent) (same : w e = i) : SyncResult l (nextEvent l) i base := by
  unfold nodeEvent at small
  refine ⟨⟨1,?_⟩,⟨5,?_⟩⟩
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    simp only [syncLoop, openY1, hit, small, decide_true, same, beq_self_eq_true]
    rfl
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+5 := ⟨n-5, by omega⟩
    simp only [«$block_sync_1$fuel», «$block_sync_4$fuel», «$block_sync_3$fuel»,
      «$block_sync_7$fuel», «$block_sync_10$fuel», hit, small, decide_true, same, beq_self_eq_true]
    rfl

theorem sync_wrong (l : L) (i : UInt64) (base : Synchronizer)
    (e : UInt32) (hit : l.p.ev[l.evc.toNat]? = some e)
    (small : e < nodeEvent) (other : w e ≠ i)
    (token : trivia_kind (token_kind l.p.t (w e)) = false) :
    SyncResult l (mismatch (nextEvent l)) i base := by
  unfold nodeEvent at small
  refine ⟨⟨1,?_⟩,⟨7,?_⟩⟩
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    simp only [syncLoop, openY1, hit, small, decide_true, beq_eq_false_iff_ne.mpr other, ast_token, token]
    rfl
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+7 := ⟨n-7, by omega⟩
    simp only [«$block_sync_1$fuel», «$block_sync_4$fuel», «$block_sync_3$fuel»,
      «$block_sync_7$fuel», «$block_sync_11$fuel», «$block_sync_12$fuel», «$block_sync_14$fuel»,
      hit, small, decide_true, beq_eq_false_iff_ne.mpr other, ast_token, token]
    rfl

theorem sync_marker (l : L) (i : UInt64) (base : Synchronizer)
    (e : UInt32) (hit : l.p.ev[l.evc.toNat]? = some e)
    (large : ¬ e < nodeEvent) (n : Nat) :
    syncLoop base (n+1) i l = syncLoop base n i (nextEvent l) ∧
    «$block_sync_1$fuel» (m := Option) (n+5) i l = «$block_sync_1$fuel» n i (nextEvent l) := by
  unfold nodeEvent at large
  simp only [syncLoop, openY1, «$block_sync_1$fuel», «$block_sync_4$fuel», «$block_sync_3$fuel»,
    «$block_sync_8$fuel», «$block_sync_9$fuel», hit, large, decide_false]
  exact ⟨rfl,rfl⟩

theorem sync_trivia (l : L) (i : UInt64) (base : Synchronizer)
    (e : UInt32) (hit : l.p.ev[l.evc.toNat]? = some e) (small : e < nodeEvent) (other : w e ≠ i)
    (blank : trivia_kind (token_kind l.p.t (w e)) = true) (n : Nat) :
    syncLoop base (n+1) i l = syncLoop base n i (nextEvent l) ∧
    «$block_sync_1$fuel» (m := Option) (n+9) i l = «$block_sync_1$fuel» n i (nextEvent l) := by
  unfold nodeEvent at small
  simp only [syncLoop, openY1, «$block_sync_1$fuel», «$block_sync_4$fuel», «$block_sync_3$fuel»,
    «$block_sync_7$fuel», «$block_sync_11$fuel», «$block_sync_12$fuel», «$block_sync_15$fuel»,
    «$block_sync_16$fuel», «$block_sync_9$fuel», hit, small, decide_true,
    beq_eq_false_iff_ne.mpr other, ast_token, blank]
  exact ⟨rfl,rfl⟩

theorem sync_tail {l u : L} {i : UInt64} {base : Synchronizer}
    (next : SyncResult (nextEvent l) u i base) (cost : Nat)
    (step : ∀ n,
      syncLoop base (n+1) i l = syncLoop base n i (nextEvent l) ∧
      «$block_sync_1$fuel» (m := Option) (n+cost) i l = «$block_sync_1$fuel» n i (nextEvent l)) :
    SyncResult l u i base := by
  obtain ⟨⟨a,exec⟩,⟨b,fuel⟩⟩ := next
  refine ⟨⟨a+1,?_⟩,⟨b+cost,?_⟩⟩
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    dsimp only
    rw [(step k).1]
    exact exec k (by omega)
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+cost := ⟨n-cost, by omega⟩
    dsimp only
    rw [(step k).2]
    exact fuel k (by omega)

theorem sync_result {i : UInt64} {l u : L} (base : Synchronizer)
    (path : SyncTrace i l u) : SyncResult l u i base := by
  induction path with
  | absent miss => exact sync_empty _ _ _ miss
  | matchToken hit small same => exact sync_match _ _ _ _ hit small same
  | wrongToken hit small other token => exact sync_wrong _ _ _ _ hit small other token
  | marker hit large _ ih => exact sync_tail ih 5 (sync_marker _ _ _ _ hit large)
  | trivia hit small other blank _ ih =>
    exact sync_tail ih 9 (sync_trivia _ _ _ _ hit small other blank)

theorem sync_exact {i : UInt64} {l u : L} (base : Synchronizer)
    (path : SyncTrace i l u) :
    Settles (fun n => some (openY (syncLoop base n) l i)) ((),u) ∧
    Settles (fun n => «sync$fuel» n l i) ((),u) := by
  obtain ⟨actual,⟨k, fuel⟩⟩ := sync_result base path
  refine ⟨actual, k+2, ?_⟩
  intro n ge
  obtain ⟨m,rfl⟩ : ∃ m, n = m+2 := ⟨n-2, by omega⟩
  exact fuel m (by omega)

def AstBump (l : L) (i : UInt64) (v : L) :=
  ∀ base : Synchronizer,
    Settles (fun n => some (openZ (openY (syncLoop base n)) l)) (i,v) ∧
    Settles (fun n => «ast_bump$fuel» n l) (i,v)

theorem ast_eof (l : L) (eof : ast_kind l = k_eof) : AstBump l (ast_idx l 0) l := by
  change ast_tk l (ast_idx l 0) = _ at eof
  intro base
  refine ⟨⟨0,?_⟩,⟨1,?_⟩⟩
  · intro n _
    simp only [openZ, eof, bne_self_eq_false]
    rfl
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    simp only [«ast_bump$fuel», eof, bne_self_eq_false]
    rfl

theorem ast_advance {l u : L} {i : UInt64} (index : ast_idx l 0 = i)
    (live : ast_kind l ≠ k_eof) (path : SyncTrace i l u) :
    AstBump l i { u with pos := i+1, last := token_end l.p.t i } := by
  have plain : (ast_tk l i != k_eof) = true := by rw [← index, bne_iff_ne]; exact live
  have same := congrArg L.p (sync_fields path).1
  change u.p = l.p at same
  intro base
  obtain ⟨⟨a, exec⟩, ⟨b, fuel⟩⟩ := sync_exact base path
  refine ⟨⟨a,?_⟩,⟨b+1,?_⟩⟩
  · intro n ge
    have done : openY (syncLoop base n) l i = ((),u) := Option.some.inj (exec n ge)
    simp only [openZ, index, plain, ite_true, done, tend, «$block_tend_0», same]
    rfl
  · intro n ge
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    have done : «sync$fuel» (m := Option) k l i = some ((),u) := fuel k (by omega)
    simp only [«ast_bump$fuel», index, plain, ite_true, done, ← same]
    rfl

theorem ast_bump_total (l : L) (width : l.p.ev.size < 2^64) : ∃ u, AstBump l (ast_idx l 0) u := by
  by_cases eof : ast_kind l = k_eof
  · exact ⟨_, ast_eof l eof⟩
  obtain ⟨u, trace⟩ := sync_total (ast_idx l 0) l width
  exact ⟨_, ast_advance rfl eof trace⟩

def astTables (l : L) : Tables := ⟨l.ast.exprs,l.ast.names⟩

theorem ast_append (l : L) (k : UInt8) (op left right : UInt32) :
    let built := store_expr l.ast.exprs k (espan_start l left) (espan_end l right) op left right
    (built.1,astTables { l with ast.exprs := built.2 }) =
      appendBinary (astTables l) k op left right := by
  rfl

variable {p : ParseTable}

structure BoundSite (s : Site p) (l : L) : Prop where
  cursor : l.pos = s.pos
  table : l.p.t = p.table
  rank : l.p.rank = s.view.rank
  sig : l.p.sig = s.view.sig
  count : l.p.ntok = s.view.ntok
  source : l.text = p.source
  map : l.symmap = p.map

theorem site_index (s : Site p) :
    token_index s.view s.pos 0 = s.i ∧ s.view.t = p.table ∧
    kind s.view = s.code ∧ token_end p.table s.i = s.offset + 2 ∧
    AtOperator p.table s.pos s.i ∧ p.table.kind.size < 2^32 ∧
    s.view.ntok = p.table.kind.size.toUInt64 := by
  have fits := p.fits
  rw [s.text] at fits
  have op := operator_at _ _ _ _ _ s.start s.arithmetic fits
  rw [← s.text] at op
  obtain ⟨code,location⟩ := completed_row op p.pass p.map s.i s.live s.atRow
  obtain ⟨aligned, empty, _⟩ := entered p.source.toUTF8.data p.classify
  have bound := (cursor_pass op p.pass aligned (by omega) (fun _ h _ => False.elim (by omega))).2.1
  have initial := (parser_input (fun _ _ q => ((),q)) p.source.toUTF8.data p.table p.diags
    p.syms p.diagnostics p.depth).1
  have hit : AtOperator p.table s.pos s.i :=
    ⟨s.le, by have := s.live; omega, s.gap, by rw [code]; exact (parser_operator _ _ _ 0 s.arithmetic).1⟩
  have size : p.table.kind.size < 2^32 := by have := p.ceiling; omega
  obtain ⟨selected, _, same, count, choice⟩ := significant_index initial size s.pos s.i hit
  refine ⟨selected, same, choice.trans code, ?_, hit, size, count⟩
  rw [token_dispatch] at location
  dsimp only at location
  split at location
  · contradiction
  · exact (TokenName.TokenSourceRange.inj location).2

theorem lower_site (s : Site p) (l : L) (atSite : BoundSite s l) (m : UInt8) :
    ast_idx l 0 = s.i ∧ ast_kind l = s.code ∧ binary_step (ast_kind l) 0 m = s.choice m := by
  obtain ⟨index, same, code, _⟩ := site_index s
  have got : ast_idx l 0 = s.i := by
    change token_index l.p l.pos 0 = _
    rw [← index, atSite.cursor]
    simp only [token_index, «$block_token_index_0», «$block_token_index_1», «$block_token_index_2»,
      atSite.sig, atSite.rank, atSite.count]
  have value : ast_kind l = s.code := by
    change ast_tk l (ast_idx l 0) = _
    rw [got, ast_token, atSite.table]
    change tk s.view (token_index s.view s.pos 0) = _ at code
    rw [index, tk_exact, same] at code
    exact code
  exact ⟨got,value,by rw [Site.choice,code,value]⟩

theorem lower_bump (s : Site p) (l : L) (atSite : BoundSite s l) (width : l.p.ev.size < 2^64) :
    ∃ u, AstBump l s.i u ∧ u.pos = s.i + 1 ∧ u.last = s.offset + 2 ∧
      u.p = l.p ∧ u.ast = l.ast ∧ u.text = l.text ∧ u.symmap = l.symmap ∧
      (u.desync = l.desync ∨ u.desync = inc l.desync) := by
  obtain ⟨u,path⟩ := sync_total s.i l width
  obtain ⟨index, code, _⟩ := lower_site s l atSite 0
  have live : ast_kind l ≠ k_eof := by
    rw [code]
    exact (parser_operator _ _ _ 0 s.arithmetic).2.1
  have result := ast_advance index live path
  rw [atSite.table, (site_index s).2.2.2.1] at result
  obtain ⟨eq, counter⟩ := sync_fields path
  rw [eq] at result
  exact ⟨_, result, rfl,rfl,rfl,rfl,rfl,rfl,counter⟩

/-- A run of the CST trivia loop, up to but excluding the selected token. -/
inductive ToOperator (i : UInt64) : P → P → Prop
  | here {v : P} (eq : v.pos = i) : ToOperator i v v
  | next {v u : P} (lt : v.pos.toNat < i.toNat)
      (blank : trivia_kind (token_kind v.t v.pos) = true)
      (tail : ToOperator i (advance v) u) : ToOperator i v u

theorem to_operator (v : P) (i : UInt64) (hit : AtOperator v.t v.pos i) :
    ∃ u, ToOperator i v u := by
  obtain ⟨le, live, gap, shown⟩ := hit
  induction h : i.toNat - v.pos.toNat generalizing v with
  | zero => exact ⟨v, .here (UInt64.toNat_inj.mp (by omega))⟩
  | succ n ih =>
    have bound := i.toNat_lt
    have step : (advance v).pos.toNat = v.pos.toNat + 1 := by
      change (v.pos + 1).toNat = _
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have blank : trivia_kind (token_kind v.t v.pos) = true := by
      simpa using gap _ (Nat.le_refl _) (by omega)
    obtain ⟨u,tail⟩ := ih (advance v) (by omega) live (fun j a b => gap j (by omega) b) shown (by omega)
    exact ⟨u,.next (by omega) blank tail⟩

theorem trace_skip (base : Skipping) {v u : P} {i : UInt64} (path : ToOperator i v u)
    (lt : i < v.ntok) (visible : trivia_kind (token_kind v.t i) = false) :
    u.t = v.t ∧ u.pos = i ∧ Settles (fun n => some (skipLoop base n v)) ((),u) := by
  induction path with
  | @here v eq =>
    have live : ¬v.pos ≥ v.ntok := by
      change ¬v.ntok ≤ v.pos
      rw [UInt64.le_iff_toNat_le, eq]
      rw [UInt64.lt_iff_toNat_lt] at lt
      omega
    have plain : trivia_kind (tk v v.pos) = false := by rw [eq, tk_exact, visible]
    refine ⟨rfl, eq, 1, ?_⟩
    intro n ge
    obtain ⟨k, rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    simp only [skipLoop, openV1, live, decide_false, plain]
    rfl
  | @next v u small blank _ ih =>
    have active : v.pos < v.ntok :=
      UInt64.lt_iff_toNat_lt.mpr (Nat.lt_trans small (UInt64.lt_iff_toNat_lt.mp lt))
    have skip : trivia_kind (tk v v.pos) = true := by rw [tk_exact]; exact blank
    obtain ⟨same,pos,a,actual⟩ := ih lt visible
    refine ⟨same,pos,a+1,?_⟩
    intro n ge
    obtain ⟨k, rfl⟩ : ∃ k, n = k+1 := ⟨n-1, by omega⟩
    dsimp only
    rw [(skip_row base v k active skip).1]
    exact actual k (by omega)

theorem trace_bump (base : Skipping) {v u : P} {i : UInt64}
    (count : v.ntok.toNat = v.t.kind.size) (op : AtOperator v.t v.pos i)
    (live : token_kind v.t i ≠ k_eof) (path : ToOperator i v u) :
    Settles (fun n => some (openU (openV (skipLoop base n)) v)) (i,advance u) ∧
    Settles (fun n => «bump$fuel» n v) (i,advance u) := by
  have lt : i < v.ntok := UInt64.lt_iff_toNat_lt.mpr (by rw [count]; exact op.2.1)
  obtain ⟨same,pos,a,exec⟩ := trace_skip base path lt op.2.2.2
  have answer : Settles (fun n => some (openU (openV (skipLoop base n)) v)) (i,advance u) := by
    refine ⟨a,?_⟩
    intro n ge
    have ready : openV (skipLoop base n) v = ((),u) := Option.some.inj (exec n ge)
    have admitted : (tk u u.pos != k_eof) = true := by
      rw [bne_iff_ne, tk_exact, same, pos]
      exact live
    simp only [openU, ready, admitted, ite_true]
    rw [← pos]
    rfl
  obtain ⟨q,_,_,other,fuel⟩ := bump_index base v i count op live
  rw [(Prod.mk.inj (settles_unique _ other answer)).2] at fuel
  exact ⟨answer,fuel⟩

theorem trace_events {v u : P} {i : UInt64} (path : ToOperator i v u) :
    v.ev.size < (advance u).ev.size ∧
    (advance u).ev[v.ev.size]? = some (narrow v.pos) ∧
    ∀ j, j < v.ev.size → (advance u).ev[j]? = v.ev[j]? := by
  induction path with
  | @here v _ =>
    simp only [advance, Array.size_push, Array.getElem?_push]
    exact ⟨by omega, ite_true _ _, fun _ h => ite_eq_right (Nat.ne_of_lt h)⟩
  | @next v u _ _ _ ih =>
    obtain ⟨size,_,same⟩ := ih
    have grow : (advance v).ev.size = v.ev.size+1 := Array.size_push _
    refine ⟨by omega, ?_, ?_⟩
    · rw [same _ (by omega)]
      simp only [advance, Array.getElem?_push, ite_true]
    · intro j lt
      rw [same _ (by omega)]
      simp only [advance, Array.getElem?_push, ite_eq_right (Nat.ne_of_lt lt)]

theorem event_code (v : UInt64) (small : v.toNat < 2^31) :
    narrow v < nodeEvent ∧ w (narrow v) = v := by
  have back := narrow_back v (by omega)
  refine ⟨UInt32.lt_iff_toNat_lt.mpr ?_, back⟩
  rw [← wide_exact, back]
  exact small

/-- The actual raw CST events skipped or emitted by a bump are
accepted by the lowering synchronizer. The AST can already see
arbitrary suffix events after the block. -/
theorem trace_sync {v u : P} {i : UInt64} (path : ToOperator i v u)
    (small : i.toNat < 2^31) (l : L) (start : l.evc.toNat = v.ev.size)
    (table : l.p.t = v.t) (fit : (advance u).ev.size < 2^64)
    (ext : ∀ j, j < (advance u).ev.size → l.p.ev[j]? = (advance u).ev[j]?) :
    SyncTrace i l { l with evc := (advance u).ev.size.toUInt64 } := by
  induction path generalizing l with
  | @here v atEnd =>
    have size : (advance v).ev.size = v.ev.size + 1 := Array.size_push _
    have hit : l.p.ev[l.evc.toNat]? = some (narrow v.pos) := by
      rw [start,ext _ (by omega)]
      exact (trace_events (ToOperator.here atEnd)).2.1
    have next : (advance v).ev.size.toUInt64 = inc l.evc := by
      rw [size, ← start, Nat.toUInt64, UInt64.ofNat_add, UInt64.ofNat_toNat]
      rfl
    rw [next]
    obtain ⟨code,same⟩ := event_code v.pos (by rw [atEnd]; exact small)
    exact .matchToken hit code (same.trans atEnd)
  | @next v u lt blank tail ih =>
    obtain ⟨size,atPos,_⟩ := trace_events (ToOperator.next lt blank tail)
    have hit : l.p.ev[l.evc.toNat]? = some (narrow v.pos) := by
      rw [start,ext _ size]
      exact atPos
    have more : (nextEvent l).evc.toNat = (advance v).ev.size := by
      change (l.evc + 1).toNat = (v.ev.push _).size
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega), Array.size_push, start]
    obtain ⟨code,same⟩ := event_code v.pos (by omega)
    refine .trivia hit code ?_ ?_ (ih (nextEvent l) more table fit ext)
    · rw [same]
      intro eq
      rw [eq] at lt
      omega
    · rw [same, table]
      exact blank

theorem site_event (s : Site p) (bounded : p.limit ≤ max_tokens) :
    s.i.toNat < 2^31 := by
  have fits := p.fits
  rw [s.text] at fits
  have op := operator_at _ _ _ _ _ s.start s.arithmetic fits
  rw [← s.text] at op
  obtain ⟨aligned, empty, _⟩ := entered p.source.toUTF8.data p.classify
  have bound := (cursor_pass op p.pass aligned (by omega) (fun _ h _ => False.elim (by omega))).2.1
  have index := s.live
  have small : max_tokens.toNat < 2^31 := by decide
  rw [UInt64.le_iff_toNat_le] at bounded
  omega

def consumed (l : L) (i last evc : UInt64) := { l with pos := i+1, last := last, evc := evc }

/-- The producer and consumer of token events need only agree on
the token table at this cursor. Earlier and later events are arbitrary. -/
theorem matched_bumps (s : Site p) (bounded : p.limit ≤ max_tokens) (v : P)
    (cursor : v.pos = s.pos) (table : v.t = p.table) (count : v.ntok.toNat = v.t.kind.size) :
    ∃ q, (∀ base : Skipping,
      Settles (fun n => some (openU (openV (skipLoop base n)) v)) (s.i,q) ∧
      Settles (fun n => «bump$fuel» n v) (s.i,q)) ∧
    ∀ l, BoundSite s l → l.evc.toNat = v.ev.size → q.ev.size < 2^64 →
      (∀ j, j < q.ev.size → l.p.ev[j]? = q.ev[j]?) →
      AstBump l s.i (consumed l s.i (s.offset+2) q.ev.size.toUInt64) := by
  obtain ⟨index,same,kindEq,stop,hit,_,_⟩ := site_index s
  have next : AtOperator v.t v.pos s.i := by rw [cursor,table]; exact hit
  obtain ⟨u,path⟩ := to_operator v s.i next
  have visible := (parser_operator _ _ _ 0 s.arithmetic).2.1
  have live : token_kind v.t s.i ≠ k_eof := by
    change tk s.view (token_index s.view s.pos 0) = _ at kindEq
    rw [index, tk_exact, same] at kindEq
    rw [table,kindEq]
    exact visible
  refine ⟨advance u,fun base => trace_bump base count next live path, ?_⟩
  intro l atSite start fit ext
  have events := trace_sync path (site_event s bounded) l start (atSite.table.trans table.symm) fit ext
  obtain ⟨idx,code,_⟩ := lower_site s l atSite 0
  have result := ast_advance idx (by rw [code]; exact visible) events
  rw [atSite.table,stop] at result
  exact result

theorem consumed_call (s : Site p) (l : L) (atSite : BoundSite s l) (evc : UInt64)
    (reg : ReadyNames (astTables l)) (count : l.ast.names.hashes.size + 1 < 2^32)
    (width : l.ast.names.text.toUTF8.data.size + 2 < 2^64) :
    let u := consumed l s.i (s.offset+2) evc
    let call := SourceCall u.text u.p.t u.symmap s.i u.ast.names
    (∃ id names, call id names) ∧
    ∀ id names, call id names → s.call l.ast.names id names ∧
      Added l.ast.names [s.word] names ∧ Named names s.word.toUTF8.data id := by
  obtain ⟨prior,h⟩ := reg
  have asCall : SourceCall l.text l.p.t l.symmap s.i l.ast.names = s.call l.ast.names := by
    obtain ⟨index, same, _⟩ := site_index s
    funext id u
    rw [Site.call,index,same,atSite.table,atSite.source,atSite.map]
  obtain ⟨existsCall, all⟩ := site_register s h count width
  dsimp only [consumed]
  rw [asCall]
  exact ⟨existsCall,fun id names call => ⟨call,all _ _ call⟩⟩

end Lookup.Vesper.InternerProof
