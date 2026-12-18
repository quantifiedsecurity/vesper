namespace Vesper.ModalCorrespondence

variable (locals : Array Local) (itemsInOrder : Array UInt32)
  (items : Array ItemNode) (functions : Array FnNode)

theorem name_target_exact (key absent : UInt32) :
    name_target locals itemsInOrder items functions key absent =
      let slot := lexicalIndex locals key
      (slot, if slot = locals.size.toUInt64 then
        function_row itemsInOrder items functions key absent else absent) := by
  simp [name_target, lexicalIndex, Id.run, pure]
  split <;> rfl

/-- Match a free function by its UTF-8 spelling in the module order.
A method with the same name has no top-level function item. -/
def spelledEntry (t : TextTable) (name : String) (i : Nat) : Option UInt32 := do
  let id ← itemsInOrder[i]?
  let item ← items[id.toNat]?
  guard (item.kind == functionItem)
  let f ← functions[item.node.toNat]?
  guard (t.spell f.name == some name)
  return item.node

def spelledFirst (t : TextTable) (name : String) :=
  let entry := spelledEntry itemsInOrder items functions t name
  ((List.range' 0 itemsInOrder.size).find? fun i => (entry i).isSome).bind entry

variable {t : TextTable} {key : UInt32} {name : String}

theorem spelled_entry_exact (valid : t.unique) (query : t.spell key = some name) :
    spelledEntry itemsInOrder items functions t name =
      topEntry itemsInOrder items functions ItemNode.kind ItemNode.node FnNode.name key := by
  have same (f : FnNode) : (t.spell f.name == some name) = (f.name == key) := by
    apply Bool.eq_iff_iff.mpr
    rw [beq_iff_eq, beq_iff_eq]
    exact ⟨fun eq => valid _ _ _ eq query, fun eq => eq.symm ▸ query⟩
  funext i
  simp only [spelledEntry, topEntry, same]

theorem spelled_first_exact (valid : t.unique) (query : t.spell key = some name)
    (absent : UInt32) (small : itemsInOrder.size < 2 ^ 64)
    (sentinel : functions.size ≤ absent.toNat) :
    function_row itemsInOrder items functions key absent =
      (spelledFirst itemsInOrder items functions t name).getD absent := by
  rw [function_row_exact, spelledFirst, spelled_entry_exact _ _ _ valid query]
  simp only [item_entry_exact]
  exact free_function_exact _ _ _ ItemNode.kind ItemNode.node FnNode.name key absent small sentinel

/-- A selected local is precisely the last matching live binding. The
function field is absent even if a top-level declaration also matches. -/
theorem target_local (valid : t.unique) (query : t.spell key = some name)
    (absent : UInt32) (fits : locals.size < 2 ^ 64) (i : Fin locals.size) :
    name_target locals itemsInOrder items functions key absent = (i.val.toUInt64, absent) ↔
      t.spell locals[i].name = some name ∧
      ∀ j : Fin locals.size, i.val < j.val → t.spell locals[j].name ≠ some name := by
  have lift : i.val.toUInt64.toNat = i.val := Nat.mod_eq_of_lt (Nat.lt_trans i.isLt fits)
  have width : locals.size.toUInt64.toNat = locals.size := Nat.mod_eq_of_lt fits
  rw [name_target_exact]
  dsimp only
  rcases innermost locals key fits with ⟨miss, all⟩ | ⟨inside, hit, later⟩
  · refine iff_of_false (fun eq => ?_) (fun h => all i (valid _ _ _ h.1 query))
    have := congrArg UInt64.toNat (congrArg Prod.fst eq)
    dsimp only at this
    omega
  · have ne : lexicalIndex locals key ≠ locals.size.toUInt64 := by
      intro eq
      rw [eq, width] at inside
      exact (Nat.lt_irrefl _ inside)
    rw [ite_eq_right ne]
    simp only [Prod.mk.injEq, and_true, ← UInt64.toNat_inj, lift]
    constructor
    · intro eq
      have same : (⟨(lexicalIndex locals key).toNat, inside⟩ : Fin locals.size) = i := Fin.ext eq
      subst i
      exact ⟨by simp [hit, query], fun j lt e => later j lt (valid _ _ _ e query)⟩
    · rintro ⟨found, last⟩
      apply Nat.le_antisymm
      · exact Nat.le_of_not_gt fun lt => last ⟨_, inside⟩ lt (by simp [hit, query])
      · exact Nat.le_of_not_gt fun lt => later i lt (valid _ _ _ found query)

theorem target_unshadowed (valid : t.unique) (query : t.spell key = some name)
    (absent : UInt32) (fits : locals.size < 2 ^ 64) (small : itemsInOrder.size < 2 ^ 64)
    (sentinel : functions.size ≤ absent.toNat) (id : UInt32) :
    name_target locals itemsInOrder items functions key absent = (locals.size.toUInt64, id) ↔
      (∀ i : Fin locals.size, t.spell locals[i].name ≠ some name) ∧
      (spelledFirst itemsInOrder items functions t name).getD absent = id := by
  have noLocal : lexicalIndex locals key = locals.size.toUInt64 ↔
      ∀ i : Fin locals.size, t.spell locals[i].name ≠ some name := by
    rw [may_resolve_free locals key fits]
    exact ⟨fun h i e => h i (valid _ _ _ e query), fun h i e => h i (by rw [e, query])⟩
  rw [name_target_exact]
  dsimp only
  rw [Prod.mk.injEq, ← noLocal, spelled_first_exact _ _ _ valid query absent small sentinel]
  exact and_congr_right fun eq => by rw [ite_eq_left eq]

/-- Both sentinels occur together exactly on an unbound name, including
a module containing only non-function items or dangling indices. -/
theorem target_missing (valid : t.unique) (query : t.spell key = some name)
    (absent : UInt32) (fits : locals.size < 2 ^ 64) (small : itemsInOrder.size < 2 ^ 64)
    (sentinel : functions.size ≤ absent.toNat) :
    name_target locals itemsInOrder items functions key absent = (locals.size.toUInt64, absent) ↔
      (∀ i : Fin locals.size, t.spell locals[i].name ≠ some name) ∧
      ∀ i < itemsInOrder.size, spelledEntry itemsInOrder items functions t name i = none := by
  rw [target_unshadowed _ _ _ _ valid query absent fits small sentinel, Option.getD_eq_iff]
  have no : spelledFirst itemsInOrder items functions t name ≠ some absent := by
    rw [spelledFirst, spelled_entry_exact _ _ _ valid query]
    intro found
    obtain ⟨i, _, entry⟩ := Option.bind_eq_some_iff.mp found
    obtain ⟨_, _, _, _, _, _, _, row, _⟩ := (top_entry_iff _ _ _ _ _ _ _ _ _).mp entry
    obtain ⟨lt, _⟩ := Array.getElem?_eq_some_iff.mp row
    exact (Nat.not_lt_of_ge sentinel) lt
  simp only [no, false_or, and_true]
  apply and_congr_right
  intro _
  let entry := spelledEntry itemsInOrder items functions t name
  have miss : spelledFirst itemsInOrder items functions t name = none ↔
      (List.range' 0 itemsInOrder.size).find? (fun i => (entry i).isSome) = none := by
    change ((List.range' 0 itemsInOrder.size).find? fun i => (entry i).isSome).bind entry = none ↔ _
    cases e : (List.range' 0 itemsInOrder.size).find? fun i => (entry i).isSome with
    | none => simp
    | some i =>
      have hit : (entry i).isSome = true := List.find?_some (p := fun j => (entry j).isSome) e
      simp [Option.isSome_iff_ne_none.mp hit]
  rw [miss, List.find?_eq_none]
  simp [entry]

/-- A non-absent function ID from the emitted lexical dispatch suffices
to recover its declaration and contract. No successful table lookup
or absence of shadowing needs to be assumed. -/
theorem target_signature (valid : t.unique) (query : t.spell key = some name)
    (params : Array ParamNode) (r : SignatureArena) (base : UInt32)
    (fits : locals.size < 2 ^ 64) (small : itemsInOrder.size < 2 ^ 64)
    (sentinel : functions.size ≤ r.absent.toNat)
    (resolved : (name_target locals itemsInOrder items functions key r.absent).2 ≠ r.absent)
    {n k : Nat} (ds : Declarations n) (ok : accepted ds k) (expected : PackedSignature) :
    let arena := storedArena r functions params
    let selected := (name_target locals itemsInOrder items functions key r.absent).2
    let value : Callable := ⟨r.absent, selected, base, 0⟩
    (∀ i : Fin locals.size, t.spell locals[i].name ≠ some name) ∧
    spelledFirst itemsInOrder items functions t name = some selected ∧
    ∃ f, functions[selected.toNat]? = some f ∧ t.spell f.name = some name ∧
      (let provided : PackedSignature := ⟨f.params, f.result, 0, false⟩
       arena.selected value = some provided ∧
       (arena.compare ds (sourceRun ds k) provided expected ↔
          arena.count provided = arena.count expected ∧
          (arena.ty provided.result).erased = (arena.ty expected.result).erased ∧
          (∀ a, actualOrigin ds (arena.ty provided.result) provided.inferred a →
            actualOrigin ds (arena.ty expected.result) expected.inferred a) ∧
          ∀ i < arena.count expected,
            (arena.parameter provided i).erased = (arena.parameter expected i).erased ∧
            ∀ a, typeOrigin ds [] (arena.parameter expected i) (restriction a) →
              typeOrigin ds [] (arena.parameter provided i) (restriction a))) := by
  rw [name_target_exact] at resolved ⊢
  dsimp only at resolved ⊢
  split at resolved
  · rename_i free
    have result := (target_unshadowed locals itemsInOrder items functions valid query
      r.absent fits small sentinel (function_row itemsInOrder items functions key r.absent)).mp
      (by rw [name_target_exact]; simp [free])
    rw [ite_eq_left free]
    obtain ⟨unshadowed, eq⟩ := result
    obtain found | ⟨_, bad⟩ := Option.getD_eq_iff.mp eq
    · refine ⟨unshadowed, found, ?_⟩
      rw [spelledFirst, spelled_entry_exact _ _ _ valid query] at found
      obtain ⟨f, row, same, contract⟩ := typed_signature itemsInOrder items functions params r
        key base small sentinel found ds ok expected
      exact ⟨f, row, by rw [same, query], contract⟩
    · exact False.elim (resolved bad.symm)
  · exact False.elim (resolved rfl)

end Vesper.ModalCorrespondence
