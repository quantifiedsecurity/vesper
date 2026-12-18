namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

structure BinaryImports (r : InfixInputs) (post : InnerPostfix) : Prop where
  error : ErrorHandler r.report r.error
  expr : ∀ p, CoreRoom p → CoreRoom (r.expr p).2
  suffixes : PostfixRoom post
  exprIndex : ∀ p entry t, SavedIndex p entry t → SavedIndex (r.expr p).2 entry t
  postIndex : ∀ p flag entry t, SavedIndex p entry t → SavedIndex (post p flag).2 entry t

structure BinaryBody where
  run : InnerBinary
  room : ∀ p min pipe, CoreRoom p → CoreRoom (run p min pipe).2
  saved : ∀ p min pipe entry t, SavedIndex p entry t → SavedIndex (run p min pipe).2 entry t

def installed (r : InfixInputs) (body : BinaryBody) := {r with recursive := body.run}

theorem imported_frame {r : InfixInputs} {post : InnerPostfix} (labels : LabelPass)
    (skip : Skipping) (imports : BinaryImports r post) (body : BinaryBody) :
    PreservesRoom (installed r body) ∧ ∀ entry t, IndexCalls entry t (installed r body) := by
  refine ⟨⟨?_, imports.expr, body.room⟩,
    fun entry t => ⟨imports.error, fun p => imports.exprIndex p entry t,
      fun p min pipe => body.saved p min pipe entry t⟩⟩
  intro p msg ready
  obtain ⟨q, stopped, same⟩ := error_bound labels skip imports.error p msg
  change CoreRoom (r.error p msg).2
  rw [same]
  exact error_room msg stopped ready

def Implements (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (r : InfixInputs) (post : InnerPostfix) (input output : BinaryBody) :=
  ∀ p : P, ∀ floor : UInt8, ∀ pipe : Bool,
    let result := output.run p floor.toUInt64 pipe
    CoreRoom p →
      CoreBinaryResult labels skip base p floor pipe (installed r input) post result ∧
      CoreBinaryRuns labels skip base p floor pipe (installed r input) post result

theorem next_body {r : InfixInputs} {post : InnerPostfix} (labels : LabelPass)
    (skip : Skipping) (base : Shifter) (imports : BinaryImports r post)
    (input : BinaryBody) :
    ∃ output, Implements labels skip base r post input output := by
  classical
  obtain ⟨room, calls⟩ := imported_frame labels skip imports input
  let total := fun p floor pipe => binary_inner_total labels skip base p floor pipe
    (installed r input) post room imports.suffixes
  let next : InnerBinary := fun p min pipe =>
    if valid : CoreRoom p ∧ min.toUInt8.toUInt64 = min then (total p min.toUInt8 pipe valid.1).choose
    else input.run p min pipe
  have bounded : ∀ p min pipe, CoreRoom p → CoreRoom (next p min pipe).2 := by
    intro p min pipe valid
    unfold next
    split
    next inRange => exact (total p min.toUInt8 pipe inRange.1).choose_spec.2.1
    · exact input.room p min pipe valid
  have saved : ∀ p min pipe entry t, SavedIndex p entry t → SavedIndex (next p min pipe).2 entry t := by
    intro p min pipe entry t prior
    unfold next
    split
    next valid =>
      exact saved_binary (calls entry t) (fun u flag => imports.postIndex u flag entry t) prior
        (total p min.toUInt8 pipe valid.1).choose_spec.1
    · exact input.saved p min pipe entry t prior
  refine ⟨⟨next, bounded, saved⟩, ?_⟩
  intro p floor pipe
  dsimp only [next]
  intro valid
  simp only [show floor.toUInt64.toUInt8 = floor by simp, valid, and_self, dite_true]
  have actual := (total p floor pipe valid).choose_spec
  exact ⟨actual.1, actual.2.2⟩

def depthRoom (p : P) := UInt64.size - p.depth.toNat

theorem depth_room (p : P) : 0 < depthRoom p := by
  exact Nat.sub_pos_of_lt p.depth.toNat_lt

theorem depth_decreases {p q : P} (live : p.depth < q.depth) : depthRoom q < depthRoom p := by
  rw [UInt64.lt_iff_toNat_lt] at live
  unfold depthRoom
  have bound : q.depth.toNat < UInt64.size := q.depth.toNat_lt
  omega

variable {r : InfixInputs} {post : InnerPostfix}
variable {labels : LabelPass} {skip : Skipping} {base : Shifter}

def Layers (r : InfixInputs) (post : InnerPostfix) (labels : LabelPass) (skip : Skipping)
    (base : Shifter) (f : Nat → BinaryBody) : Prop :=
  ∀ n, Implements labels skip base r post (f n) (f (n+1))

theorem layers_exist (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : BinaryImports r post) (start : BinaryBody) :
    ∃ f, f 0 = start ∧ Layers r post labels skip base f := by
  let step := next_body labels skip base imports
  let f : Nat → BinaryBody := Nat.rec start fun _ body => (step body).choose
  exact ⟨f, rfl, fun n => (step (f n)).choose_spec⟩

theorem layer_same {a b x y : BinaryBody}
    (imports : BinaryImports r post)
    (first : Implements labels skip base r post a x)
    (second : Implements labels skip base r post b y)
    (p : P) (floor : UInt8) (pipe : Bool) (room : CoreRoom p) (agree : Deeper p a.run b.run) :
    x.run p floor.toUInt64 pipe = y.run p floor.toUInt64 pipe := by
  have bounded := (imported_frame labels skip imports a).1
  exact binary_same (r := r) imports.error bounded room agree imports.suffixes
    (first p floor pipe room).1 (second p floor pipe room).1

theorem layers_same {f g : Nat → BinaryBody}
    (imports : BinaryImports r post)
    (left : Layers r post labels skip base f)
    (right : Layers r post labels skip base g)
    (p : P) (floor : UInt8) (pipe : Bool) (a b : Nat) (room : CoreRoom p)
    (first : depthRoom p ≤ a) (second : depthRoom p ≤ b) :
    (f a).run p floor.toUInt64 pipe = (g b).run p floor.toUInt64 pipe := by
  induction a generalizing b p floor pipe with
  | zero => have := depth_room p; omega
  | succ a ih =>
    cases b with
    | zero => have := depth_room p; omega
    | succ b =>
      refine layer_same imports (left a) (right b) p floor pipe room ?_
      intro q live valid min
      have lt := depth_decreases live
      exact ih q min false b valid (by omega) (by omega)

def diagonalBody (f : Nat → BinaryBody) : BinaryBody where
  run := fun p => (f (depthRoom p)).run p
  room := fun p => (f (depthRoom p)).room p
  saved := fun p => (f (depthRoom p)).saved p

theorem layers_close {f : Nat → BinaryBody}
    (imports : BinaryImports r post) (layers : Layers r post labels skip base f) :
    Implements labels skip base r post (diagonalBody f) (diagonalBody f) := by
  obtain ⟨out, step⟩ := next_body labels skip base imports (diagonalBody f)
  intro p floor pipe
  dsimp only
  intro room
  have pos := depth_room p
  obtain ⟨a, eq⟩ : ∃ a, depthRoom p = a+1 := ⟨depthRoom p - 1, by omega⟩
  have same : (diagonalBody f).run p floor.toUInt64 pipe = out.run p floor.toUInt64 pipe := by
    change (f (depthRoom p)).run p floor.toUInt64 pipe = _
    rw [eq]
    refine layer_same imports (layers a) step p floor pipe room ?_
    intro q live valid min
    have lt := depth_decreases live
    exact layers_same imports layers layers q min false a (depthRoom q) valid (by omega) (by omega)
  rw [same]
  exact step p floor pipe room

theorem recursive_binary (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : BinaryImports r post) :
    ∃ body, Implements labels skip base r post body body := by
  let seed : BinaryBody :=
    ⟨fun p _ _ => (placeholder p, p), fun _ _ _ room => room, fun _ _ _ _ _ saved => saved⟩
  obtain ⟨f, _, layers⟩ := layers_exist labels skip base imports seed
  exact ⟨diagonalBody f, layers_close imports layers⟩

theorem recursive_unique {a b : BinaryBody} (imports : BinaryImports r post)
    (first : Implements labels skip base r post a a)
    (second : Implements labels skip base r post b b)
    (p : P) (floor : UInt8) (pipe : Bool) (room : CoreRoom p) :
    a.run p floor.toUInt64 pipe = b.run p floor.toUInt64 pipe := by
  exact layers_same (f := fun _ => a) (g := fun _ => b) imports
    (fun _ => first) (fun _ => second) p floor pipe (depthRoom p) (depthRoom p) room
    (Nat.le_refl _) (Nat.le_refl _)

/-- The recursive import in the emitted inner program and the body given to
    the operand wrapper are the same function. No hypothesis is needed about
    preservation or termination of binary calls. -/
theorem recursive_operand (labels : LabelPass) (skip : Skipping) (base : Shifter)
    (imports : BinaryImports r post) :
    ∃ body, Implements labels skip base r post body body ∧
      ∀ (p : P) (floor : UInt8) (pipe : Bool), CoreRoom p →
        let key := ExprEntry.binary floor.toUInt64 pipe body.run
        let input := bodyState p
        ∃ out, WrapperResult p key r.report out ∧ WrapperRun labels skip p key r.report out ∧
          Settles (fun n => «parse_binary_operand$fuel» n p floor.toUInt64 pipe body.run r.report) out ∧
          CoreBinaryRuns labels skip base input floor pipe (installed r body) post
            (body.run input floor.toUInt64 pipe) ∧
          ∀ entry t, SavedIndex p entry t → SavedIndex out.2 entry t := by
  obtain ⟨body, fixed⟩ := recursive_binary labels skip base imports
  refine ⟨body, fixed, ?_⟩
  intro p floor pipe room key input
  obtain ⟨out, run, result⟩ := wrapper_total labels skip p key r.report
  refine ⟨out, result, run, run.2, (fixed input floor pipe room).2, ?_⟩
  intro entry t saved
  exact saved_wrap (key := key) saved (body.saved input _ _ entry t) result

theorem recursive_loop_cast (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (seed : NameSeeds)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (emittedLexer r seed) initial fuel =
      some result)
    (v : P) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target)
    (index : Indexing) (d : Diags) (syms diagnostics depth : UInt64)
    {labels : LabelPass} {base : Shifter} {callbacks : InfixInputs}
    {post : InnerPostfix} {floor : UInt8} {pipe : Bool} {lhs : Ex} {out : Ex × P}
    (imports : BinaryImports callbacks post) :
    ∃ body, Implements labels skip base callbacks post body body ∧
    ∀ u : P, ParserPrefix labels skip base (installed callbacks body) post
      (parseInput r.src result d syms diagnostics depth) u →
    LoopPrefix labels skip base (installed callbacks body) post pipe floor u v lhs →
    Iteration v lhs (installed callbacks body) floor (.again out) →
    let entry := parseInput r.src result d syms diagnostics depth
    let p := token_start result j
    ∃ q, Bumped skip (bodyState v) i q ∧ SavedIndex q entry result ∧ q.pos = i+1 ∧
      (castTarget q (kind v) ↔ CastDecision g decisions op q) ∧
      (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
        castTarget q (kind v) ↔ target ∈ Casts.targets) ∧
      (target ∈ Casts.targets → ∃ u stopped,
        Bumped skip q j u ∧ SavedIndex u entry result ∧ u.pos = j+1 ∧
        Exhausted u depthKind u.max_depth callbacks.report stopped ∧
        out = recordedDepth u stopped (castValue lhs u)) := by
  obtain ⟨body, fixed⟩ := recursive_binary labels skip base imports
  refine ⟨body, fixed, ?_⟩
  intro u origin prior step
  have calls := (imported_frame labels skip imports body).2
  exact loop_cast (labels := labels) (base := base) (callbacks := installed callbacks body)
    (post := post) (floor := floor) (pipe := pipe) (out := out) (lhs := lhs) (u := u)
    g decisions checked op r seed classify size initial fuel enough result ok room run
    v skip i j start order inside leading gap hit target spelling index d syms diagnostics depth
    (calls _ _) (fun p flag => imports.postIndex p flag _ _) origin prior step

end Lookup.Vesper.InternerProof
