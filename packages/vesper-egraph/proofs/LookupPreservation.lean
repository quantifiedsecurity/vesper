namespace Vesper.ArenaCorrespondence
open _root_.Lookup.Vesper.InternerProof

/-- A handler rewrite may change an older expression. Preserve every
older node's span and each binary row in full. In particular a changed
handler may be an opaque operand of a surrounding binary expression. -/
structure KeepsOperators (before after : Array ExprNode) : Prop where
  count : before.size ≤ after.size
  frame : ∀ i : UInt32, i.toNat < before.size →
    (node_at after i).start = (node_at before i).start ∧
    (node_at after i).end = (node_at before i).end ∧
    ((node_at before i).kind = 11 → node_at after i = node_at before i)

variable {ns next last : Array ExprNode} {p : ParseTable} {x : Parsed p} {le add id : UInt32}

theorem keep_trans (first : KeepsOperators ns next) (second : KeepsOperators next last) :
    KeepsOperators ns last := by
  refine ⟨Nat.le_trans first.count second.count,?_⟩
  intro i live
  obtain ⟨start,stop,binary⟩ := first.frame i live
  obtain ⟨s,e,b⟩ := second.frame i (Nat.lt_of_lt_of_le live first.count)
  exact ⟨s.trans start,e.trans stop,fun k => (b (by rw [binary k,k])).trans (binary k)⟩

theorem keep_rows (frame : KeepsOperators ns next) (stored : ParsedRows ns le add x id) :
    ParsedRows next le add x id := by
  induction stored with
  | atom live => exact .atom (Nat.lt_of_lt_of_le live frame.count)
  | @branch i l r a b s op live left right spelling row _ _ first second =>
    refine .branch op (Nat.lt_of_lt_of_le live frame.count) left right spelling ?_ first second
    have old : (node_at ns i).kind = 11 := by rw [row]
    rw [(frame.frame i live).2.2 old,(frame.frame l (Nat.lt_trans left live)).1,
      (frame.frame r (Nat.lt_trans right live)).2.1,row]

theorem stage_old (vs : Array Lit) (h : ArenaNode) (tag : UInt8) (b : ArenaBump)
    (i : UInt32) (live : i.toNat < ns.size) :
    node_at (stage ns vs h tag b).2.1 i = node_at ns i := by
  rw [stage_exact,staged_exact]
  simp only [node_at_exact,Array.getElem?_append_left live]

theorem install_keeps (vs : Array Lit) (rows : Array TypeRow) (lists : Array ListRef)
    (syn : ArenaSyntax) (offsets : Array UInt64) (text : Array UInt8) (count : UInt64)
    (unary integer : UInt8) (r : ArenaRequest) (b : ArenaBump)
    (kind : (node_at ns id).kind ≠ 11)
    (ok : (install ns vs rows lists syn offsets text count id unary integer r b).1 = true) :
    KeepsOperators ns (install ns vs rows lists syn offsets text count id unary integer r b).2.1 := by
  obtain ⟨_,size,_⟩ := install_growth rows syn b ns vs lists offsets text count id unary integer r ok
  obtain ⟨_,_,_,changed,earlier,_⟩ :=
    successful_install offsets text count syn id ns vs rows lists unary integer r b ok
  refine ⟨by rw [size]; omega,?_⟩
  intro i live
  by_cases target : i = id
  · subst i
    rw [changed]
    exact ⟨rfl,rfl,fun binary => False.elim (kind binary)⟩
  · rw [earlier i target,stage_old _ _ _ _ i live]
    exact ⟨rfl,rfl,fun _ => rfl⟩

variable {a after : Ast} {k : MatchKinds} {rows : Array TypeRow} {syn : ArenaSyntax}
    {keys : ArenaTags} {body : UInt32} {r : ArenaRequest} {b : ArenaBump}

theorem publish_keeps (tag : keys.handle ≠ 11)
    (published : publish_body a k rows syn keys body b = (true,after)) :
    KeepsOperators a.exprs.items after.exprs.items := by
  obtain ⟨i,request,_,sel,write⟩ := publish_selected _ _ _ _ _ _ _ _ published
  obtain ⟨_,⟨_,_,_,handler,_,_,_⟩,_⟩ := locate_selected sel
  rw [ast_handler_exact] at handler
  have kind : (node_at a.exprs.items i).kind ≠ 11 := by
    rw [((handler_exact ..).mp handler).1]
    exact tag
  rw [interner_install_exact] at write
  have answer := Prod.mk.inj write
  rw [← answer.2]
  exact install_keeps _ _ _ _ _ _ _ _ _ request b kind answer.1

theorem step_keeps (q : Pass) (tag : q.keys.handle ≠ 11) (fit : FitsAst a) (body : UInt32) :
    FitsAst (q.step a body).2 ∧ KeepsOperators a.exprs.items (q.step a body).2.exprs.items := by
  obtain ⟨width,result⟩ := attempt_result q a body fit
  refine ⟨width,?_⟩
  split at result
  · obtain ⟨candidate,write⟩ := result
    exact publish_keeps tag write
  · rw [result]
    exact ⟨Nat.le_refl _,fun _ _ => ⟨rfl,rfl,fun _ => rfl⟩⟩

theorem drive_keeps (q : Pass) (tag : q.keys.handle ≠ 11) (fit : FitsAst a)
    (n : Nat) (xs : List RowVisit) (changed : Bool) :
    KeepsOperators a.exprs.items (driveAt q n xs a changed).2.exprs.items := by
  induction xs generalizing a n changed with
  | nil => exact ⟨Nat.le_refl _,fun _ _ => ⟨rfl,rfl,fun _ => rfl⟩⟩
  | cons hd tl rest =>
    obtain ⟨_,i⟩ := hd
    obtain ⟨width,first⟩ := step_keeps (boundPass q (n-9)) tag fit i
    exact keep_trans first (rest width (n-5) _)

theorem selected_tags (rows : Array TypeRow) (le add : UInt32) (n : Nat) :
    let q := selectedPass rows le add n
    q.keys.handle ≠ 11 ∧ q.keys.name ≠ 11 ∧ q.keys.binary = 11 := by
  dsimp only [selectedPass,operatorPass]
  decide

/-- All the roots are taken from the AST at this visit. Both parser
records refer to the original tables, before any handler was installed. -/
def ParsedAt (initial now : Ast) (s : ArenaSites) :=
  ∀ {p : ParseTable} {v : Tables},
    initial.exprs.items = v.exprs.items.map astRow → initial.names = storedNames v.names →
    ∀ (test : Attested p v s.test) (update : Attested p v s.update),
      Exposed s.test test.tree → Exposed (node_at now.exprs.items s.test).b test.tree →
      Exposed s.update update.tree →
      test.ran ∧ update.ran ∧ OperatorIds now.names (some (s.le,s.add)) ∧
      ClauseSites now.exprs.items s test.tree update.tree

theorem visit_sites {initial : Ast}
    (frame : KeepsOperators initial.exprs.items a.exprs.items) (names : a.names = initial.names)
    (tag : keys.name ≠ 11) (selected : interner_request a k rows syn keys id = some r) :
    ∃ s, Located a k rows syn keys id s ∧ (_root_.Vesper.ast_read a s).accepted = true ∧
      ParsedAt initial a s := by
  obtain ⟨s,chosen,read,leTag,addTag,name⟩ := locate_selected selected
  refine ⟨s,chosen,read,?_⟩
  intro p v exprs symbols test update testVisible guardVisible updateVisible
  obtain ⟨_,⟨_,reg⟩,_⟩ := attested_store test
  have table := names.trans symbols
  have ready : ReadyLookup a.names := table.symm ▸ active_ready _ reg.1
  have ids := selected_operator_ids _ _ _ _ _ _ _ ready selected
  rw [← leTag,← addTag] at ids
  have registered := ids
  rw [table] at registered
  obtain ⟨guardDone,guardTree⟩ := attested_seen test registered
  obtain ⟨updateDone,updateTree⟩ := attested_seen update registered
  rw [← exprs] at guardTree updateTree
  rw [ast_read_exact] at read
  exact ⟨guardDone,updateDone,ids,clause_sites _ read (keep_rows frame guardTree)
    (keep_rows frame updateTree) (name ▸ tag) testVisible guardVisible updateVisible⟩

open HandlerGrades

def VisitResult (initial a : Ast) (q : Pass) (body : UInt32)
    (caller : Caller) (cont : Nat → Program) :=
  ∃ id r b s, tail_at a.exprs.items a.lists.items q.syn body = some id ∧
    interner_request a q.k q.rows q.syn q.keys id = some r ∧ q.propose r = some b ∧
    interner_install a q.k q.rows q.syn id r b = (true,(q.step a body).2) ∧
    Located a q.k q.rows q.syn q.keys id s ∧ ParsedAt initial a s ∧
    (let out := (q.step a body).2
     let h := node_at out.exprs.items id
     stage_result out.exprs.items out.lits.items q.rows out.lists.items q.syn out.names.starts
       out.names.text.toUTF8.data («Interner::len» out.names) h.c h.d q.k.unary q.k.integer =
         some (b.address,b.next)) ∧
    callLinked r.cursor r.bytes r.limit r.alignment caller = some (some (b.address,b.next,b.work)) ∧
    b.address.toNat % r.alignment.toNat = 0 ∧ b.work.toNat = b.next.toNat - r.cursor.toNat ∧
    extract (arena r.limit.toNat) (dispatch r cont) (finish (arena r.limit.toNat)) r.cursor.toNat =
      execute r b cont ∧
    b.work = r.bytes ∧ b.handler = r.handler ∧ b.token = r.token ∧
    ∀ {α : Type} (env : UInt32 → UInt64) (resume : UInt64 → UInt64 → α) (exhausted other : α),
      sourceClause (treePattern (node_at a.exprs.items) s) r env resume exhausted other = resume b.address b.next

theorem visit_result {initial : Ast} {q : Pass} {caller : Caller} {cont : Nat → Program}
    (frame : KeepsOperators initial.exprs.items a.exprs.items) (names : a.names = initial.names)
    (tag : q.keys.name ≠ 11) (hit : (q.step a body).1 = true)
    (linked : LinkedAttempt q a body caller cont) :
    VisitResult initial a q body caller cont := by
  obtain ⟨i,request,candidate,tail,selected,proposal,read,answer,alignment,work,run,spent,handler,token⟩ := linked
  obtain ⟨s,located,accepted,parsed⟩ := visit_sites frame names tag selected
  have installed : interner_install a q.k q.rows q.syn i request candidate = (true,(q.step a body).2) := by
    have same : q.step a body = interner_install a q.k q.rows q.syn i request candidate := by
      simp only [attempt_exact,tail,selected,proposal,publish_exact]
    rw [← same,← hit]
  refine ⟨i,request,candidate,s,tail,selected,proposal,installed,located,parsed,read,answer,
    alignment,work,run,spent,handler,token,?_⟩
  intro α env resume exhausted other
  rw [ast_read_exact] at accepted
  rw [interner_install_exact] at installed
  obtain ⟨ok,one,_⟩ := successful_install a.names.starts a.names.text.toUTF8.data
    («Interner::len» a.names) q.syn i a.exprs.items a.lits.items q.rows a.lists.items q.k.unary
    q.k.integer request candidate (congrArg Prod.fst installed)
  have checked := (install_exact request candidate candidate.address candidate.next).mpr
    ⟨one,(check_exact ..).mp ok,rfl,rfl⟩
  exact (installed_tree _ s request candidate _ _ accepted checked env resume exhausted other).2.2.1

/-- Use the actual pass tags, history lookup, visit order and remaining
fuel of the closed traversal. A preceding publication need not preserve
the entire input arena, nor must the handler be disjoint from operands. -/
theorem closed_parses (codes : Array UInt64) {capacity : UInt64} {initial : Lookup.Vesper.Interner}
    {history : List String} (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names))
    (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a)
    {budget : Nat} (changed : «closed_specialize_tail_arenas$fuel» (m := Option) budget a codes =
        some ((true,rows),after)) :
    ∃ n, budget = n+8 ∧ Prefix codes rows ∧ codes.size = rows.size * 3 ∧
      "<=" ∈ history ∧ "+%" ∈ history ∧
      let le := (history.eraseDups.idxOf "<=").toUInt32
      let add := (history.eraseDups.idxOf "+%").toUInt32
      let q := selectedPass rows le add n
      ∃ xs, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
        (∀ j b, (j,b) ∈ xs ↔ Eligible (q.read a) j b) ∧
        driveAt q n xs a false = (true,after) ∧ after.names = a.names ∧
        KeepsOperators a.exprs.items after.exprs.items ∧
        ∀ pre post j body, xs = pre ++ (j,body) :: post →
          let before := (driveAt q n pre a false).2
          let left := n - 5 * pre.length
          let visit := boundPass q (left-9)
          before.names = a.names ∧ KeepsOperators a.exprs.items before.exprs.items ∧
          «arena_operator_ids$fuel» (n+6) before.names = some (some (le,add)) ∧
          boundAttempt q before body (left-3) = some (visit.step before body) ∧
          ((visit.step before body).1 = true → ∀ caller cont,
            VisitResult a before visit body caller cont) := by
  obtain ⟨n,budgetEq,valid,count,cmp,sum,xs,order,eligible,_,drive,names,atVisit⟩ :=
    closed_history a codes start added size fit width budget rows after changed
  let le := (history.eraseDups.idxOf "<=").toUInt32
  let add := (history.eraseDups.idxOf "+%").toUInt32
  let q := selectedPass rows le add n
  obtain ⟨handle,name,_⟩ := selected_tags rows le add n
  have frame := drive_keeps q handle width n xs false
  rw [drive] at frame
  refine ⟨n,budgetEq,valid,count,cmp,sum,xs,order,eligible,drive,names,frame,?_⟩
  intro pre post j body split
  obtain ⟨same,ids,step,realized⟩ := atVisit pre post j body split
  have before := drive_keeps q handle width n pre false
  refine ⟨same,before,ids,step,?_⟩
  intro hit caller cont
  exact visit_result before same name hit (realized hit caller cont).1

end Vesper.ArenaCorrespondence
