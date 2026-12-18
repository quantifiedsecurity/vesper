namespace Lookup.Vesper.InternerProof

/-- The local record of a successful parser invocation. The final
compiler tables may have grown between this return and selection. -/
structure ParsedCall (p : ParseTable) (v : Tables) (id : UInt32) where
  imports : Imports
  input : L
  first : UInt32
  initial : L
  sites : List (Site p)
  final : L
  plain : Unprefixed input
  read : imports.primary input = (first,initial)
  start : AtInput initial sites
  old : ReadyNames (astTables initial)
  live : first.toNat < initial.ast.exprs.items.size
  run : Lowered (RecordedOperand imports sites) 0 sites initial first [] final id
  later : Grows (astTables final) v

variable {p : ParseTable} {v : Tables} {id : UInt32}

def ParsedCall.returns (c : ParsedCall p v id) :=
  BinaryResult c.imports c.input 0 id c.final

def ParsedCall.output (c : ParsedCall p v id) (t : Parsed p) :=
  Stored (astTables c.final) t id ∧ t.grouped ∧ t.order = c.sites

theorem call_output (c : ParsedCall p v id) :
    c.returns ∧ ReadyNames (astTables c.final) ∧ ∃ t, c.output t := by
  obtain ⟨actual,_,tree,_⟩ := _root_.Vesper.ArenaCorrespondence.binary_trace
    c.plain c.read c.start c.old c.live c.run
  have growth := (parsed_tree
    (run_sound c.run (recorded_sound c.imports c.sites) ⟨[],rfl⟩ c.start).1 c.old c.live).1
  exact ⟨actual,(grows_registered c.old growth).1,tree⟩

/-- Embed a separate, witnessed parser invocation at an operand index.
No relation between the two binding powers is required across a group.
The order of the operators inside the group remains that of its call. -/
inductive Expanded (v : Tables) : Parsed p → Parsed p → Type
  | leaf (id : UInt32) : Expanded v (.atom id) (.atom id)
  | nested {id : UInt32} (call : ParsedCall p v id) {body exposed : Parsed p}
      (result : call.output body) (children : Expanded v body exposed) :
      Expanded v (.atom id) exposed
  | branch {l r x y : Parsed p} {s : Site p}
      (left : Expanded v l x) (right : Expanded v r y) :
      Expanded v (.branch l s r) (.branch x s y)

def Expanded.runs {x y : Parsed p} : Expanded v x y → Prop
  | .leaf _ => True
  | .nested c _ sub => c.returns ∧ sub.runs
  | .branch a b => a.runs ∧ b.runs

theorem expanded_store {x y : Parsed p} (sub : Expanded v x y) :
    sub.runs ∧ ∀ i, Stored v x i → Stored v y i := by
  induction sub with
  | leaf => exact ⟨trivial,fun _ h => h⟩
  | nested c result _ ih =>
    obtain ⟨ran,ready,_⟩ := call_output c
    refine ⟨⟨ran,ih.1⟩,?_⟩
    intro _ row
    cases row
    exact ih.2 _ (stored_grows result.1 ready c.later)
  | branch _ _ l r =>
    refine ⟨⟨l.1,r.1⟩,?_⟩
    intro _ row
    cases row with
    | branch op live left right name stored first second =>
      exact .branch op live left right name stored (l.2 _ first) (r.2 _ second)

def unchanged : (x : Parsed p) → Expanded v x x
  | .atom i => .leaf i
  | .branch l _ r => .branch (unchanged l) (unchanged r)

structure Attested (p : ParseTable) (v : Tables) (id : UInt32) where
  call : ParsedCall p v id
  raw : Parsed p
  returned : call.output raw
  tree : Parsed p
  children : Expanded v raw tree

def Attested.ran (t : Attested p v id) := t.call.returns ∧ t.children.runs

theorem attest_call (c : ParsedCall p v id) :
    ∃ t : Attested p v id, t.call = c ∧ t.tree.order = c.sites := by
  obtain ⟨_,_,x,h⟩ := call_output c
  exact ⟨⟨c,x,h,x,unchanged x⟩,rfl,h.2.2⟩

theorem attested_store (t : Attested p v id) :
    t.ran ∧ ReadyNames v ∧ Stored v t.tree id := by
  obtain ⟨ran,ready,_⟩ := call_output t.call
  obtain ⟨subs,stored⟩ := expanded_store t.children
  exact ⟨⟨ran,subs⟩,(grows_registered ready t.call.later).1,
    stored id (stored_grows t.returned.1 ready t.call.later)⟩

end Lookup.Vesper.InternerProof

namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

variable {p : ParseTable} {v : Tables} {id le add : UInt32}

theorem attested_seen (t : Attested p v id)
    (ids : OperatorIds (storedNames v.names) (some (le,add))) :
    t.ran ∧ ParsedRows (v.exprs.items.map astRow) le add t.tree id := by
  obtain ⟨ran,⟨_,reg⟩,stored⟩ := attested_store t
  have ready := active_ready _ reg.1
  obtain ⟨cmp,sum⟩ := (operator_lookup_iff _ ready _ _).mp ((operator_ids_exact _ ready _ _).mp ids)
  have facts := ready.2.2.2
  refine ⟨ran,stored_seen stored reg.1 ?_ ?_⟩
  · exact (lookup_named _ ready.1.1 facts.1 facts.2 _ _).mpr
      ((lookup_id_iff _ ready _ (by decide) _).mp cmp)
  · exact (lookup_named _ ready.1.1 facts.1 facts.2 _ _).mpr
      ((lookup_id_iff _ ready _ (by decide) _).mp sum)

/-- A checked role has not been hidden in an opaque operand. Invocations
inside parentheses can be supplied by Expanded.nested at any depth. -/
def Exposed (i : UInt32) : Parsed p → Prop
  | .atom j => i ≠ j
  | .branch l _ r => Exposed i l ∧ Exposed i r

variable {nodes : Array ExprNode} {x : Parsed p}

theorem opaque_operand (tree : ParsedRows nodes le add x id)
    (leaf : (node_at nodes id).kind ≠ 11) : x = .atom id := by
  cases tree with
  | atom => rfl
  | branch _ _ _ _ _ row _ _ => rw [row] at leaf; exact False.elim (leaf rfl)

def SumAt (nodes : Array ExprNode) (s : ArenaSites) (id : UInt32) (x : Parsed p)
    (plus : Site p) :=
  let op := node_at nodes id
  plus.word = "+%" ∧ x = .branch (.atom op.b) plus (.atom op.c) ∧
  op.a = s.add ∧ (node_at nodes op.b).a = s.position ∧ (node_at nodes op.c).a = s.amount

theorem sum_site (s : ArenaSites) (tree : ParsedRows nodes s.le s.add x id)
    (visible : Exposed id x) (distinct : s.le ≠ s.add)
    (kind : s.name_kind ≠ 11) (tag : (node_at nodes id).a = s.add)
    (left : (node_at nodes (node_at nodes id).b).kind = s.name_kind)
    (right : (node_at nodes (node_at nodes id).c).kind = s.name_kind)
    (cursor : (node_at nodes (node_at nodes id).b).a = s.position)
    (amount : (node_at nodes (node_at nodes id).c).a = s.amount) :
    ∃ plus, SumAt nodes s id x plus ∧ x.order = [plus] := by
  cases tree with
  | atom => exact False.elim (visible rfl)
  | @branch _ l r a b site op _ _ _ spelling row first second =>
    have word : site.word = "+%" := by
      rcases spelling with ⟨_,same⟩ | ⟨sum,_⟩
      · rw [row] at tag
        exact False.elim (distinct (same.symm.trans tag))
      · exact sum
    rw [row] at left right
    have lAtom := opaque_operand first (fun bad => kind (left.symm.trans bad))
    have rAtom := opaque_operand second (fun bad => kind (right.symm.trans bad))
    subst a b
    exact ⟨site,⟨word,by rw [row],tag,cursor,amount⟩,rfl⟩

/-- The limit on the right of the comparison can itself contain
arbitrarily many operators. The left and update expressions have
exactly one operator, each with the two designated name operands. -/
def ClauseSites (nodes : Array ExprNode) (s : ArenaSites) (test update : Parsed p) :=
  ∃ (plus cmp again : Site p) (guard limit : Parsed p),
    test = .branch guard cmp limit ∧ cmp.word = "<=" ∧
    SumAt nodes s (node_at nodes s.test).b guard plus ∧ SumAt nodes s s.update update again ∧
    test.order = plus :: cmp :: limit.order ∧ update.order = [again] ∧
    ParsedRows nodes s.le s.add limit (node_at nodes s.test).c

variable {test update : Parsed p}

theorem clause_sites (s : ArenaSites)
    (read : (read_arena_clause (node_at nodes) s).accepted = true)
    (guardTree : ParsedRows nodes s.le s.add test s.test)
    (updateTree : ParsedRows nodes s.le s.add update s.update)
    (names : s.name_kind ≠ 11)
    (testVisible : Exposed s.test test)
    (guardVisible : Exposed (node_at nodes s.test).b test)
    (updateVisible : Exposed s.update update) :
    ClauseSites nodes s test update := by
  obtain ⟨shapes,matched,_⟩ := (reader_exact _ _).mp read
  obtain ⟨_,_,_,_,gl,gr,_,_,ul,ur⟩ := shapes
  obtain ⟨_,_,_,_,_,distinct,lesser,add,position,amount,_,_,again,cursor,size⟩ := matched
  change s.le ≠ s.add at distinct
  obtain ⟨other,second,order⟩ := sum_site s updateTree updateVisible distinct names again ul ur cursor size
  cases guardTree with
  | atom => exact False.elim (testVisible rfl)
  | @branch _ l r x y cmp op _ _ _ spelling row first rest =>
    have comparison : cmp.word = "<=" := by
      rcases spelling with ⟨word,_⟩ | ⟨_,same⟩
      · exact word
      · change (node_at nodes s.test).a = s.le at lesser
        rw [row] at lesser
        exact False.elim (distinct (lesser.symm.trans same))
    let node := node_at nodes
    have left : (node s.test).b = l := by simp only [node,row]
    have right : (node s.test).c = r := by simp only [node,row]
    rw [← left] at first
    rw [← right] at rest
    obtain ⟨plus,origin,one⟩ :=
      sum_site s first guardVisible.1 distinct names add gl gr position amount
    refine ⟨plus,cmp,other,x,y,rfl,comparison,origin,second,?_,order,rest⟩
    rw [Parsed.order,one]
    rfl

variable {a : Ast} {k : MatchKinds} {rows : Array TypeRow} {syn : ArenaSyntax} {keys : ArenaTags}
  {r : ArenaRequest} {s : ArenaSites}

def Located (a : Ast) (k : MatchKinds) (rows : Array TypeRow) (syn : ArenaSyntax)
    (keys : ArenaTags) (id : UInt32) (s : ArenaSites) :=
  ∃ e call op, ast_handler a keys.handle keys.bind syn.absent id = some e ∧
    ast_call a k rows syn id = (call, true) ∧
    a.clauses.items[call.operation.toNat]? = some op ∧
    ast_sites a k keys.bind (sourceRow syn keys e call op) = (s, true)

theorem located_unique {u : ArenaSites} (one : Located a k rows syn keys id s)
    (two : Located a k rows syn keys id u) : s = u := by
  obtain ⟨_,_,_,eh,ca,op,first⟩ := one
  obtain ⟨_,_,_,eh',ca',op',second⟩ := two
  obtain rfl := Option.some.inj (eh.symm.trans eh')
  obtain rfl := (Prod.mk.inj (ca.symm.trans ca')).1
  obtain rfl := Option.some.inj (op.symm.trans op')
  exact (Prod.mk.inj (first.symm.trans second)).1

theorem locate_selected (selected : interner_request a k rows syn keys id = some r) :
    ∃ sites, Located a k rows syn keys id sites ∧ (_root_.Vesper.ast_read a sites).accepted = true ∧
      sites.le = keys.le ∧ sites.add = keys.add ∧ sites.name_kind = keys.name := by
  rw [interner_request_exact, ast_request_exact] at selected
  obtain ⟨_, e, call, op, _, _, _, handler, chosen, row, _, _, bound, _, _⟩ :=
    (select_exact ..).mp selected
  obtain ⟨sites, _, shape, read, _⟩ := (clause_limit_exact ..).mp bound
  have same := ((sites_exact ..).mp (congrArg Prod.snd shape)).2
  rw [shape] at same
  refine ⟨sites,⟨e,call,op,?_,?_,row,?_⟩,?_,congrArg ArenaSites.le same,
    congrArg ArenaSites.add same,congrArg ArenaSites.name_kind same⟩
  · rw [ast_handler_exact]
    exact handler
  · rw [ast_call_exact]
    exact chosen
  · rw [ast_sites_exact]
    exact shape
  · rw [ast_read_exact]
    exact congrArg ArenaRead.accepted read

theorem parsed_selection
    (exprs : a.exprs.items = v.exprs.items.map astRow) (names : a.names = storedNames v.names)
    (nameTag : keys.name ≠ 11)
    (selected : interner_request a k rows syn keys id = some r)
    (located : Located a k rows syn keys id s)
    (testCall : Attested p v s.test) (updateCall : Attested p v s.update)
    (testVisible : Exposed s.test testCall.tree)
    (guardVisible : Exposed (node_at a.exprs.items s.test).b testCall.tree)
    (updateVisible : Exposed s.update updateCall.tree) :
    testCall.ran ∧ updateCall.ran ∧ OperatorIds a.names (some (s.le,s.add)) ∧
    ClauseSites a.exprs.items s testCall.tree updateCall.tree := by
  obtain ⟨sites,chosen,read,leTag,addTag,name⟩ := locate_selected selected
  obtain rfl := located_unique chosen located
  obtain ⟨_,⟨_,reg⟩,_⟩ := attested_store testCall
  have ready : ReadyLookup a.names := names.symm ▸ active_ready _ reg.1
  have ids := selected_operator_ids _ _ _ _ _ _ _ ready selected
  rw [← leTag,← addTag] at ids
  have symbols := ids
  rw [names] at symbols
  obtain ⟨guardDone,guardTree⟩ := attested_seen testCall symbols
  obtain ⟨updateDone,updateTree⟩ := attested_seen updateCall symbols
  rw [← exprs] at guardTree updateTree
  rw [ast_read_exact] at read
  exact ⟨guardDone,updateDone,ids,clause_sites _ read guardTree updateTree
    (name ▸ nameTag) testVisible guardVisible updateVisible⟩

open HandlerGrades in
/-- Tie the two witnessed parses to the unique roots selected by the
matcher. Check the words read back after installation and the work,
continuation and linked leaf from the same request and candidate. -/
theorem parsed_rewrite {α : Type} (b : ArenaBump)
    (exprs : a.exprs.items = v.exprs.items.map astRow) (names : a.names = storedNames v.names)
    (nameTag : keys.name ≠ 11) (width : a.exprs.items.size < 2^64) (handle : keys.handle ≠ 0)
    (selected : interner_request a k rows syn keys id = some r)
    (accepted : (interner_install a k rows syn id r b).1 = true)
    (located : Located a k rows syn keys id s)
    (testCall : Attested p v s.test) (updateCall : Attested p v s.update)
    (testVisible : Exposed s.test testCall.tree)
    (guardVisible : Exposed (node_at a.exprs.items s.test).b testCall.tree)
    (updateVisible : Exposed s.update updateCall.tree)
    (caller : Caller) (cont : Nat → Program)
    (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α) :
    let result := (interner_install a k rows syn id r b).2
    let h := node_at result.exprs.items id
    testCall.ran ∧ updateCall.ran ∧ OperatorIds a.names (some (s.le,s.add)) ∧
    ClauseSites a.exprs.items s testCall.tree updateCall.tree ∧
    stage_result result.exprs.items result.lits.items rows a.lists.items syn a.names.starts
      a.names.text.toUTF8.data («Interner::len» a.names) h.c h.d k.unary k.integer = some (b.address,b.next) ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address,b.next,b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b cont ∧
    sourceClause (treePattern (node_at a.exprs.items) s) r env resume exhausted other = resume b.address b.next ∧
    b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token := by
  obtain ⟨guardDone,updateDone,ids,sites⟩ :=
    parsed_selection exprs names nameTag selected located testCall updateCall testVisible guardVisible updateVisible
  rw [interner_request_exact] at selected
  rw [interner_install_exact] at accepted ⊢
  obtain ⟨read,linked,aligned,work,answer,e,call,op,otherSites,handler,chosen,row,whereAt,semantics⟩ :=
    ast_rewrite a _ k rows syn keys id r b width handle selected accepted caller cont env resume exhausted other
  have same := located_unique located
    (show Located a k rows syn keys id otherSites from ⟨e,call,op,handler,chosen,row,whereAt⟩)
  subst otherSites
  exact ⟨guardDone,updateDone,ids,sites,read,linked,aligned,work,answer,semantics⟩

/-- A different visible operator at any of the three positions prevents
selection, even when the labels and candidate operator IDs are supplied
by the caller. The limit expression is unrestricted. -/
theorem reject_parsed_order
    (exprs : a.exprs.items = v.exprs.items.map astRow) (names : a.names = storedNames v.names)
    (nameTag : keys.name ≠ 11) (located : Located a k rows syn keys id s)
    (testCall : Attested p v s.test) (updateCall : Attested p v s.update)
    (testVisible : Exposed s.test testCall.tree)
    (guardVisible : Exposed (node_at a.exprs.items s.test).b testCall.tree)
    (updateVisible : Exposed s.update updateCall.tree)
    (wrong : (∀ tail, testCall.tree.order.map Site.word ≠ "+%" :: "<=" :: tail) ∨
      updateCall.tree.order.map Site.word ≠ ["+%"]) :
    interner_request a k rows syn keys id = none := by
  cases selected : interner_request a k rows syn keys id with
  | none => rfl
  | some request =>
    obtain ⟨_,_,_,s1,cmp,s2,guard,limit,_,word,first,second,prefixOrder,updateOrder,_⟩ :=
      parsed_selection exprs names nameTag selected located testCall updateCall
        testVisible guardVisible updateVisible
    rcases wrong with testBad | updateBad
    · exact False.elim (testBad (limit.order.map Site.word)
        (by rw [prefixOrder,List.map_cons,List.map_cons,first.1,word]))
    · exact False.elim (updateBad (by rw [updateOrder,List.map_cons,second.1]; rfl))

end Vesper.ArenaCorrespondence
