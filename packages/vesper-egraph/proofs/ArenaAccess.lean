namespace Vesper.ArenaCorrespondence

variable (spans : Array ListRef) (pool : Array UInt32) (id absent : UInt32)

theorem span_size_exact :
    (span_size spans id).toNat = (spans[id.toNat]?.map fun s => s.len.toNat).getD 0 :=
  by
    have eq : span_size spans id = arena_length spans (fun s => ⟨s.first, s.len⟩) id := by
      cases h : spans[id.toNat]? <;> simp [span_size, arena_length, Id.run, pure, index_widen, h]
    rw [eq]
    exact length_exact spans (fun s => ⟨s.first, s.len⟩) id

theorem span_item_exact (i : UInt64) :
    span_item spans pool absent id i =
      (listRead spans pool (fun s => ⟨s.first, s.len⟩) id i.toNat).getD absent :=
  by
    have eq : span_item spans pool absent id i = arena_entry spans pool (fun s => ⟨s.first, s.len⟩) absent id i := by
      cases h : spans[id.toNat]? <;> simp [span_item, arena_entry, Id.run, pure, index_widen, h]
    rw [eq]
    exact entry_exact spans pool (fun s => ⟨s.first, s.len⟩) absent id i

theorem effect_at_exact (rows : Array EffectNode) :
    effect_at rows id = rows[id.toNat]?.map fun r => ⟨r.name, r.label, r.args⟩ := by
  cases h : rows[id.toNat]? <;> simp [effect_at, Id.run, pure, index_widen, h]

theorem operation_at_exact (rows : Array FnNode) :
    operation_at rows id = rows[id.toNat]?.map fun r => ⟨r.name, r.generics, r.params, r.result⟩ := by
  cases h : rows[id.toNat]? <;> simp [operation_at, Id.run, pure, index_widen, h]

theorem parameter_at_exact (rows : Array ParamNode) :
    parameter_at rows id = rows[id.toNat]?.map fun r => r.ty := by
  cases h : rows[id.toNat]? <;> simp [parameter_at, Id.run, pure, index_widen, h]

theorem declaration_at_exact (rows : Array EffectDeclNode) (index : UInt64) :
    declaration_at rows index = rows[index.toNat]?.map fun r => ⟨r.name, r.linear, r.generics, r.ops⟩ := by
  cases h : rows[index.toNat]? <;> simp [declaration_at, Id.run, pure, h]

theorem clause_at_exact (rows : Array ClauseNode) :
    clause_at rows id = rows[id.toNat]? := by
  simp [clause_at, Id.run, pure, index_widen]

theorem pattern_kind_exact (rows : Array PatNode) :
    pattern_kind rows id = (rows[id.toNat]?.map PatNode.kind).getD 0 := by
  cases h : rows[id.toNat]? <;> simp [pattern_kind, Id.run, pure, index_widen, h]

theorem binding_at_exact (rows : Array PatNode) (tag : UInt8) :
    binding_at rows tag absent id =
      match rows[id.toNat]? with
      | none => absent
      | some r => if r.kind = tag then r.a else absent := by
  have eq : binding_at rows tag absent id = arena_binding rows (fun r => ⟨r.kind, r.a⟩) tag absent id := by
    cases h : rows[id.toNat]? <;> simp [binding_at, arena_binding, Id.run, pure, index_widen, h]
  rw [eq]
  have result := binding_exact rows (fun r => ⟨r.kind, r.a⟩) tag absent id
  cases h : rows[id.toNat]? <;> rw [h] at result <;> exact result

theorem argument_at_exact (rows : Array ArgNode) :
    argument_at rows spans absent id =
      match rows[id.toNat]? with
      | none => absent
      | some r => if r.explicit = false ∧ span_size spans r.projections = 0 then r.expr else absent := by
  have eq : argument_at rows spans absent id = arena_argument rows (fun r => ⟨r.explicit, r.projections, r.expr⟩) (span_size spans) absent id := by
    cases h : rows[id.toNat]? <;> simp [argument_at, arena_argument, Id.run, pure, index_widen, h]
  rw [eq]
  have result := argument_exact rows (fun r => ⟨r.explicit, r.projections, r.expr⟩) (span_size spans) absent id
  cases h : rows[id.toNat]? <;> rw [h] at result <;> exact result

theorem word_type_exact (rows : Array TypeNode) (offsets : Array UInt64)
    (text : Array UInt8) (count : UInt64) (named : UInt8) :
    word_type_at rows spans offsets text count named id = true ↔
      ∃ t, rows[id.toNat]? = some t ∧ t.kind = named ∧ span_size spans t.b = 0 ∧
        arena_u64_name offsets text count t.a = true := by
  cases h : rows[id.toNat]? <;> simp [word_type_at, Id.run, pure, index_widen, h] <;> grind

theorem eligible_exact (order : Array UInt32) (items : Array ItemNode)
    (functions : Array FnNode) (effects : Array EffectsNode)
    (tag : UInt8) (index : UInt64) (body : UInt32) :
    eligible_body order items functions effects spans tag absent index = some body ↔
      ∃ i item f row, order[index.toNat]? = some i ∧ items[i.toNat]? = some item ∧
        item.kind = tag ∧ functions[item.node.toNat]? = some f ∧
        effects[f.effects.toNat]? = some row ∧ span_size spans f.params = 0 ∧
        span_size spans f.generics = 0 ∧ span_size spans row.instances = 0 ∧
        row.tail = absent ∧ f.body = body := by
  simp [eligible_body, Id.run, pure, index_widen]
  grind

def rawEntry (spans : Array ListRef) (pool : Array UInt32) (absent id : UInt32) (i : UInt64) :=
  (listRead spans pool (fun s => ⟨s.first, s.len⟩) id i.toNat).getD absent

def storedType (types : Array TypeNode) (spans : Array ListRef) (offsets : Array UInt64)
    (text : Array UInt8) (count : UInt64) (named : UInt8) (id : UInt32) : Prop :=
  ∃ t, types[id.toNat]? = some t ∧ t.kind = named ∧ span_size spans t.b = 0 ∧
    Spells offsets text count t.a "u64".toUTF8.data

theorem concrete_signature (functions : Array FnNode) (params : Array ParamNode)
    (types : Array TypeNode) (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (named : UInt8) (d : ArenaDecl) (name : UInt32) :
    arena_signature (span_size spans) (span_item spans pool absent)
        (operation_at functions) (parameter_at params)
        (word_type_at types spans offsets text count named) d name = true ↔
      d.linear = true ∧ span_size spans d.generics = 0 ∧ span_size spans d.ops = 1 ∧
      ∃ f p, functions[(rawEntry spans pool absent d.ops 0).toNat]? = some f ∧
        f.name = name ∧ span_size spans f.generics = 0 ∧ span_size spans f.params = 1 ∧
        storedType types spans offsets text count named f.result ∧
        params[(rawEntry spans pool absent f.params 0).toNat]? = some p ∧
        storedType types spans offsets text count named p.ty := by
  simp only [signature_exact, Signature, operation_at_exact, span_item_exact, parameter_at_exact,
    rawEntry, word_type_exact, storedType, u64_name_exact, Option.map_eq_some_iff]
  grind

theorem concrete_handler (nodes : Array ExprNode) (pats : Array PatNode)
    (effects : Array EffectNode) (handle bind : UInt8) (nonzero : bind ≠ 0) (e : ArenaEffect) :
    let h := node_at nodes id
    arena_handler (node_at nodes) (pattern_kind pats) (effect_at effects) (span_size spans)
        handle bind absent id = some e ↔
      h.kind = handle ∧ h.b ≠ absent ∧
      (∃ p, pats[h.b.toNat]? = some p ∧ p.kind = bind) ∧
      (∃ r, effects[h.a.toNat]? = some r ∧ (⟨r.name, r.label, r.args⟩ : ArenaEffect) = e) ∧
      e.name ≠ absent ∧ e.label ≠ absent ∧ span_size spans e.args = 0 := by
  simp only [handler_exact, Handles, pattern_kind_exact, effect_at_exact, Option.map_eq_some_iff]
  cases pats[(node_at nodes id).b.toNat]? <;> simp <;> grind

end Vesper.ArenaCorrespondence
