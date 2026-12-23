namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

def wordIterations : Nat := scanWidth.toNat + 1
def wordBodyCost : Nat := 3
/-- Each wrapper and first block, or loop guard and direct return. -/
def loopBoundaryCost : Nat := 2
def wordFastDepth : Nat := 6

/-- The byte loop is also used on a partial final word. For convergence
    neither the supplied offset nor its arithmetic needs to be in bounds. -/
theorem read_partial (base : Reader) (b : Array UInt8) (p i n acc : UInt64) (k : Nat)
    (enough : n.toNat - i.toNat < k) :
    Settles (fun m => «$block_word_slow_1$fuel» (m := Option) m i n acc p b)
      (readLoop base k i n acc p b) := by
  induction k generalizing i acc with
  | zero => omega
  | succ k ih =>
    rw [readLoop]
    by_cases lt : i < n
    · have index := UInt64.lt_iff_toNat_lt.mp lt
      have next : (i+1).toNat = i.toNat+1 := by
        rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by have := n.toNat_lt; omega)]
      apply settles_shift wordBodyCost
      simp only [wordBodyCost, openR1, «$block_word_slow_1$fuel», «$block_word_slow_2$fuel»,
        «$block_word_slow_4$fuel», decide_eq_true lt, ite_true]
      exact ih (i+1) (appendByte b p i acc) (by omega)
    · apply settles_shift loopBoundaryCost
      refine ⟨0, fun m _ => ?_⟩
      simp only [loopBoundaryCost, openR1, «$block_word_slow_1$fuel», decide_eq_false lt]
      rfl

def wordReader (base : Reader) := openW (openR (readLoop base wordIterations))

theorem slow_partial (base : Reader) (b : Array UInt8) (p n : UInt64) (small : n ≤ scanWidth) :
    Settles (fun m => «word_slow$fuel» (m := Option) m b p n)
      (openR (readLoop base wordIterations) b p n) := by
  apply settles_shift loopBoundaryCost
  have bound := UInt64.le_iff_toNat_le.mp small
  exact read_partial base b p 0 n 0 wordIterations (by unfold wordIterations; omega)

theorem read_any (base : Reader) (b : Array UInt8) (p n : UInt64) :
    Settles (fun m => «word_at$fuel» (m := Option) m b p n) (wordReader base b p n) := by
  apply settles_shift wordFastDepth
  by_cases full : n ≥ 8
  · obtain ⟨a, read⟩ := slow_partial base b p 8 (by decide)
    refine ⟨a, fun m ge => ?_⟩
    by_cases inside : p.toNat + 8 ≤ b.size
    · simp only [wordFastDepth, wordReader, openW, «word_at$fuel», «$block_word_at_0$fuel»,
        «$block_word_at_1$fuel», decide_eq_true full, ite_true, decide_eq_true inside]
      rfl
    · simp (disch := omega) only [wordFastDepth, wordReader, openW, «word_at$fuel», «$block_word_at_0$fuel»,
        «$block_word_at_1$fuel», «$block_word_at_6$fuel», decide_eq_true full, ite_true,
        decide_eq_false inside, read]
      rfl
  obtain ⟨a, read⟩ := slow_partial base b p n (UInt64.le_of_lt (UInt64.not_le.mp full))
  refine ⟨a, fun m ge => ?_⟩
  by_cases inside : p.toNat + 8 ≤ b.size
  · simp only [wordFastDepth, wordReader, openW, «word_at$fuel», «$block_word_at_0$fuel»,
      «$block_word_at_2$fuel», «$block_word_at_3$fuel», decide_eq_false full,
      decide_eq_true inside, ite_true]
    rfl
  · simp only [wordFastDepth, wordReader, openW, «word_at$fuel», «$block_word_at_0$fuel»,
      «$block_word_at_2$fuel», «$block_word_at_3$fuel», «$block_word_at_10$fuel»,
      decide_eq_false full, decide_eq_false inside, read (m+1) (by omega)]
    rfl

abbrev SpellingPass := UInt64 → UInt64 → Array UInt8 → UInt64 → Array UInt8 → Bool

def spellingLoop (base : SpellingPass) : Nat → SpellingPass
  | 0 => base
  | n+1 => openEqWord1 (spellingLoop base n)

def spellingCost := 7

theorem spelling_settles (base : SpellingPass) (b w : Array UInt8) (p i n : UInt64)
    (k : Nat) (enough : n.toNat-i.toNat < k) :
    Settles (fun m => «$block_is_1$fuel» (m := Option) m i n b p w)
      (spellingLoop base k i n b p w) := by
  induction k generalizing i with
  | zero => omega
  | succ k ih =>
    rw [spellingLoop]
    by_cases lt : i < n
    · have index := UInt64.lt_iff_toNat_lt.mp lt
      have next : (i+1).toNat = i.toNat+1 := by
        rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by have := n.toNat_lt; omega)]
      apply settles_shift spellingCost
      obtain ⟨bound, run⟩ := ih (i+1) (by omega)
      refine ⟨bound, fun m ge => ?_⟩
      simp only [spellingCost, openEqWord1, «$block_is_1$fuel», «$block_is_2$fuel»,
        decide_eq_true lt, ite_true]
      cases w[i.toNat]? <;>
        simp only [«$block_is_5$fuel», «$block_is_6$fuel», «$block_is_4$fuel»,
          «$block_is_8$fuel», «$block_is_9$fuel», «$block_is_11$fuel», run m ge]
      all_goals split <;> rfl
    · apply settles_shift loopBoundaryCost
      refine ⟨0, fun m _ => ?_⟩
      simp only [loopBoundaryCost, openEqWord1, «$block_is_1$fuel», decide_eq_false lt]
      rfl

def spellingRead (base : SpellingPass) : WordCompare := fun b p w =>
  openEqWord (spellingLoop base (w.size.toUInt64.toNat+1)) b p w

theorem spelling_read (base : SpellingPass) (b w : Array UInt8) (p : UInt64) :
    Settles (fun m => «is$fuel» (m := Option) m b p w) (spellingRead base b p w) := by
  apply settles_shift loopBoundaryCost
  exact spelling_settles base b w p 0 w.size.toUInt64 (w.size.toUInt64.toNat+1) (by omega)

theorem lower_settles (base : SpellingPass) (b : Array UInt8) (p n w : UInt64) :
    Settles (fun m => «lower_word$fuel» (m := Option) m b p n w)
      (openLower (spellingRead base) b p n w) := by
  obtain ⟨a, test⟩ := spelling_read base b "test_case".toUTF8.data p
  obtain ⟨c, fromBits⟩ := spelling_read base b "from_bits".toUTF8.data p
  obtain ⟨d, tile⟩ := spelling_read base b "load_tile_vec".toUTF8.data p
  obtain ⟨e, fuzz⟩ := spelling_read base b "fuzz_prop".toUTF8.data p
  obtain ⟨g, capability⟩ := spelling_read base b "capability".toUTF8.data p
  apply settles_shift 1
  refine ⟨max a (max c (max d (max e g))), fun m ge => ?_⟩
  simp only [openLower, «lower_word$fuel», Id.run, pure, test m (by omega), fromBits m (by omega),
    tile m (by omega), fuzz m (by omega), capability m (by omega), Option.bind_eq_bind,
    Option.bind_some, ← apply_ite some]

theorem upper_settles (base : SpellingPass) (b : Array UInt8) (p n w : UInt64) :
    Settles (fun m => «upper_word$fuel» (m := Option) m b p n w)
      (openUpper (spellingRead base) b p n w) := by
  obtain ⟨a, test⟩ := spelling_read base b "Arbitrary".toUTF8.data p
  apply settles_shift 1
  refine ⟨a, fun m ge => ?_⟩
  simp only [openUpper, «upper_word$fuel», Id.run, pure, test m ge, Option.bind_eq_bind,
    Option.bind_some]
  repeat' first | rfl | split

abbrev NamePass := UInt64 → UInt64 → UInt64 → Array UInt8 → UInt64 → UInt64

def nameLoop (reader : Reader) (base : NamePass) : Nat → NamePass
  | 0 => base
  | n+1 => openNameHash1 (wordReader reader) (nameLoop reader base n)

def hashStepCost := 3
def hashMixShift : UInt64 := 31

theorem scan_progress (i stop : UInt64) (inside : ¬i ≥ stop)
    (room : stop.toNat + scanWidth.toNat ≤ 2^64) :
    (add i scanWidth).toNat = i.toNat + 8 := by
  rw [ge_iff_le, UInt64.le_iff_toNat_le] at inside
  change stop.toNat + 8 ≤ 2^64 at room
  change (i+8).toNat = _
  rw [UInt64.toNat_add, show (8 : UInt64).toNat = 8 by rfl, Nat.mod_eq_of_lt (by omega)]

theorem hash_settles (reader : Reader) (base : NamePass) (b : Array UInt8) (i stop h k : UInt64)
    (room : stop.toNat + scanWidth.toNat ≤ 2^64)
    (fuel : Nat) (enough : stop.toNat-i.toNat < fuel) :
    Settles (fun n => «$block_ident_hash_1$fuel» (m := Option) n h i k b stop)
      (nameLoop reader base fuel h i k b stop) := by
  induction fuel generalizing i h with
  | zero => omega
  | succ m ih =>
    rw [nameLoop]
    by_cases done : i ≥ stop
    · apply settles_shift hashStepCost
      refine ⟨0, fun n _ => ?_⟩
      simp only [hashStepCost, openNameHash1, «$block_ident_hash_1$fuel», decide_eq_true done, ite_true]
      rfl
    have next := scan_progress i stop done room
    have lt := UInt64.lt_iff_toNat_lt.mp (UInt64.not_le.mp done)
    let word := wordReader reader b i (stop-i)
    let step := (h ^^^ word ^^^ (h >>> hashMixShift)) * k
    obtain ⟨a, read⟩ := read_any reader b i (stop-i)
    obtain ⟨c, tail⟩ := ih (add i scanWidth) step (by omega)
    apply settles_shift hashStepCost
    refine ⟨max a c, fun n ge => ?_⟩
    simp only [hashStepCost, openNameHash1, «$block_ident_hash_1$fuel», «$block_ident_hash_4$fuel»,
      «$block_ident_hash_5$fuel», decide_eq_false done, read n (by omega),
      Option.bind_eq_bind, Option.bind_some]
    exact tail n (by omega)

def hashRead (reader : Reader) (base : NamePass) : SymbolHash := fun b p stop w =>
  openNameHash (nameLoop reader base (stop.toNat+1)) b p stop w

theorem hash_read (reader : Reader) (base : NamePass) (b : Array UInt8) (p stop w : UInt64)
    (room : stop.toNat + scanWidth.toNat ≤ 2^64) :
    Settles (fun n => «ident_hash$fuel» (m := Option) n b p stop w) (hashRead reader base b p stop w) := by
  apply settles_shift loopBoundaryCost
  exact hash_settles reader base b (add p scanWidth) stop ((w ^^^ (stop-p))*symbolFactor)
    symbolFactor room (stop.toNat+1) (by omega)

abbrev ComparePass := UInt64 → Array UInt8 → UInt64 → UInt64 → UInt64 → Bool

def compareLoop (reader : Reader) (base : ComparePass) : Nat → ComparePass
  | 0 => base
  | n+1 => openSame1 (wordReader reader) (compareLoop reader base n)

def compareLoopCost := 5

theorem compare_settles (reader : Reader) (base : ComparePass)
    (b : Array UInt8) (i n a z : UInt64) (room : n.toNat + scanWidth.toNat ≤ 2^64)
    (fuel : Nat) (enough : n.toNat-i.toNat < fuel) :
    Settles (fun m => «$block_same_bytes_1$fuel» (m := Option) m i b n a z)
      (compareLoop reader base fuel i b n a z) := by
  induction fuel generalizing i with
  | zero => omega
  | succ m ih =>
    rw [compareLoop]
    by_cases done : i ≥ n
    · apply settles_shift loopBoundaryCost
      refine ⟨0, fun k _ => ?_⟩
      simp only [loopBoundaryCost, openSame1, «$block_same_bytes_1$fuel», decide_eq_true done, ite_true]
      rfl
    have next := scan_progress i n done room
    have lt := UInt64.lt_iff_toNat_lt.mp (UInt64.not_le.mp done)
    obtain ⟨j, first⟩ := read_any reader b (add a i) (n-i)
    obtain ⟨k, second⟩ := read_any reader b (add z i) (n-i)
    obtain ⟨r, tail⟩ := ih (add i scanWidth) (by omega)
    apply settles_shift compareLoopCost
    refine ⟨max j (max k r), fun depth ge => ?_⟩
    simp (disch := omega) only [compareLoopCost, openSame1, «$block_same_bytes_1$fuel», «$block_same_bytes_4$fuel»,
      «$block_same_bytes_5$fuel», decide_eq_false done, Bool.false_eq_true, ite_false,
      first, second, Option.bind_eq_bind, Option.bind_some]
    split
    · rfl
    · exact tail depth (by omega)

def compareRead (reader : Reader) (base : ComparePass) (b : Array UInt8) (a z n : UInt64) :=
  openSame (compareLoop reader base (n.toNat+1)) b a z n

theorem compare_read (reader : Reader) (base : ComparePass) (b : Array UInt8) (a z n : UInt64)
    (room : n.toNat + scanWidth.toNat ≤ 2^64) :
    Settles (fun k => «same_bytes$fuel» (m := Option) k b a z n)
      (compareRead reader base b a z n) := by
  apply settles_shift loopBoundaryCost
  exact compare_settles reader base b 0 n a z room (n.toNat+1) (by omega)

theorem symbol_compare (reader : Reader) (base : ComparePass) (t : Tokens)
    (b : Array UInt8) (tag p n : UInt64) (long : ¬n ≤ scanWidth) :
    Settles (fun k => «same_symbol$fuel» (m := Option) k t b tag p n)
      (openSymEq (compareRead reader base) t b tag p n) := by
  have room : (n-8).toNat + scanWidth.toNat ≤ 2^64 := by
    have gt := UInt64.not_le.mp long
    rw [UInt64.toNat_sub_of_le _ _ (show 8 ≤ n from UInt64.le_of_lt gt)]
    have width := n.toNat_lt
    change n.toNat - 8 + 8 ≤ 2^64
    omega
  let index := UInt64.ofInt (Int.ofNat ((UInt32.ofInt (Int.ofNat tag.toNat)) - 1).toNat)
  let start := w32 t.sym_start index
  obtain ⟨c, read⟩ := compare_read reader base b (add start 8) (add p 8) (n-8) room
  apply settles_shift 1
  refine ⟨c, fun k ge => ?_⟩
  have eq := read k ge
  unfold start index at eq
  simp only [openSymEq, «same_symbol$fuel», Id.run, eq, Option.bind_eq_bind, Option.bind_some, pure]
  split <;> rfl

/-- Only depth-zero branches are arbitrary. Every live call below is
    proved equal to its emitted fuel definition at sufficient depth. -/
structure NameSeeds where
  bytes : Reader
  equal : SpellingPass
  hash : NamePass
  compare : ComparePass
  probe : SymbolPass
  move : MoveBase
  grow : GrowSlots

def emittedCalls (seed : NameSeeds) : SymbolCalls :=
  ⟨spellingRead seed.equal, seed.grow, openSymEq (compareRead seed.bytes seed.compare),
    hashRead seed.bytes seed.hash, seed.probe⟩

def emittedIntern (seed : NameSeeds) := liveIntern (emittedCalls seed) seed.move

theorem intern_complete (seed : NameSeeds) (t : Tokens) (count : Nat) (b : Array UInt8)
    (p stop w : UInt64) (kind : UInt8)
    (managed : Managed t count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower)
    (room : stop.toNat + scanWidth.toNat ≤ 2^64) :
    Settles (fun n => «intern$fuel» (m := Option) n t b p stop kind w)
      (emittedIntern seed t b p stop kind w) := by
  obtain ⟨bits, small, ready⟩ := managed.2
  exact intern_settles (emittedCalls seed) seed.move t bits b p stop w kind ready
    (by unfold maxSlotBits at small; omega) (managed_id managed bound) agree
    (lower_settles seed.equal b p (stop-p) w)
    (upper_settles seed.equal b p (stop-p) w)
    (fun tag long => symbol_compare seed.bytes seed.compare t b tag p (stop-p) long)
    (fun _ => hash_read seed.bytes seed.hash b p stop w room)

theorem intern_independent (a z : NameSeeds) (t : Tokens) (count : Nat) (b : Array UInt8)
    (p stop w : UInt64) (kind : UInt8)
    (managed : Managed t count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of w) false → kind = k_lower)
    (room : stop.toNat + scanWidth.toNat ≤ 2^64) :
    emittedIntern a t b p stop kind w = emittedIntern z t b p stop kind w :=
  settles_unique _ (intern_complete a t count b p stop w kind managed bound agree room)
    (intern_complete z t count b p stop w kind managed bound agree room)

noncomputable def symbolFuel (t : Tokens) (b : Array UInt8) (p stop word : UInt64)
    (kind : UInt8) (n : Nat) : Option (UInt32 × Tokens) := do
  let raw := escapedName kind p stop word
  let (tag, u) ← if raw then do
      let start := p + escapedWidth
      let w ← «word_at$fuel» n b start (stop-start)
      «intern$fuel» n t b start stop kind w
    else «intern$fuel» n t b p stop kind (prefix_word word (stop-p))
  pure (rowTag raw tag, u)

theorem symbol_settles (seed : NameSeeds) (t : Tokens) (count : Nat)
    (b : Array UInt8) (p stop word : UInt64) (kind : UInt8)
    (managed : Managed t count) (bound : count+1 < 2^32)
    (agree : is_cast_target_word (lower_word_of (prefix_word word (stop-p))) false →
      kind = k_lower) (room : stop.toNat + scanWidth.toNat ≤ 2^64) :
    Settles (symbolFuel t b p stop word kind)
      (symbolIR (wordReader seed.bytes) (emittedIntern seed) t b p stop word kind) := by
  rw [symbol_call]
  by_cases raw : escapedName kind p stop word
  · have lower : kind = k_lower := by
      simp only [escapedName, Bool.and_eq_true, beq_iff_eq] at raw
      exact raw.1.1.1
    let start := p+escapedWidth
    obtain ⟨a, read⟩ := read_any seed.bytes b start (stop-start)
    obtain ⟨c, run⟩ := intern_complete seed t count b start stop
      (wordReader seed.bytes b start (stop-start)) kind managed bound (fun _ => lower) room
    refine ⟨max a c, fun n ge => ?_⟩
    unfold start at read run
    simp only [symbolFuel, raw, ite_true, read n (by omega), Option.bind_eq_bind,
      Option.bind_some, run n (by omega)]
    rfl
  obtain ⟨c, run⟩ := intern_complete seed t count b p stop
    (prefix_word word (stop-p)) kind managed bound agree room
  refine ⟨c, fun n ge => ?_⟩
  simp only [symbolFuel, ite_eq_right raw, run n ge]
  rfl

def emittedLexer (r : LexerRun) (seed : NameSeeds) :=
  identifierRun (symbolsRun r (wordReader seed.bytes) (emittedIntern seed))

def Evaluated (r : LexerRun) (seed : NameSeeds) (t : Tokens) (p word : UInt64)
    (pair : UInt8 × UInt64) :=
  let k := profile_kind pair.1 r.profile word
  let written := (push_scanned t k p r.classify).2
  Settles (symbolFuel written r.src p pair.2 word k)
    ((emittedLexer r seed).symbol t p word pair)

theorem reached_symbol (r : LexerRun) (seed : NameSeeds) (classify : r.classify = true)
    (size : r.src.size < 2^32) (t : Tokens) (initial p d word : UInt64)
    (pair : UInt8 × UInt64)
    (prior : Arrives (emittedLexer r seed) (initIR r.src r.classify).1 0 initial t p d)
    (bound : t.kind.size+1 < 2^32)
    (read : readIR r.src p (identifierSource r.src p (r.other t p)) = some (word,pair))
    (room : pair.2.toNat + scanWidth.toNat ≤ 2^64) : Evaluated r seed t p word pair := by
  have managed := prefix_managed r (wordReader seed.bytes) (emittedCalls seed) seed.move
    classify size t initial p d prior (by omega)
  let k := profile_kind pair.1 r.profile word
  let written := (push_scanned t k p r.classify).2
  have saved : Managed written t.kind.size := by
    apply managed_frame managed
    all_goals
      unfold written
      rw [symbol_write]
      cases r.classify <;> cases named_kind k <;> rfl
  exact symbol_settles seed written _ r.src p pair.2 word k saved bound
    (prefix_forces _ _ _ _ _ _ size read) room

theorem ordinary_symbol (r : LexerRun) (seed : NameSeeds) (classify : r.classify = true)
    (size : r.src.size < 2^32) (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (emittedLexer r seed) initial fuel = some result)
    (j : UInt64) (inside : j.toNat + 1 < result.kind.size)
    (hit : ordinaryAt r.src (token_start result j)) :
    let p := token_start result j
    let word := packed r.src p.toNat 8
    ∃ t d, Arrives (emittedLexer r seed) (initIR r.src r.classify).1 0 initial t p d ∧
      RowExecution (emittedLexer r seed) result j t d ∧
      Evaluated r seed t p word (lower r.src p word) := by
  intro p x
  obtain ⟨t,d,reach,row⟩ := table_execution (emittedLexer r seed) size initial result ok j
    inside fuel enough run
  refine ⟨t, d, reach, row, ?_⟩
  have index := row.index
  have read := ordinary_scan (fun byte => byte_info byte.toUInt64) r.src p (r.other t p) size hit
  dsimp only at read
  rw [identifier_source _ _ _ _ size] at read
  apply reached_symbol r seed classify size t initial p d x _ reach (by omega) read
  have bound := (identifier_end r.src p (by omega) (Nat.le_of_lt (ordinary_live _ _ hit))).2.1
  simp only [lower_call, show scanWidth.toNat = 8 by decide]
  omega

theorem emitted_cast_context (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (seed : NameSeeds)
    (classify : r.classify = true) (size : r.src.size < 2^32)
    (initial : UInt64) (fuel : Nat) (enough : r.maxTok.toNat < fuel)
    (result : Tokens) (ok : result.limited = false) (room : result.kind.size < 2^32)
    (run : lexTable (emittedLexer r seed) initial fuel =
      some result)
    (v entry : P) (saved : SavedIndex v entry result) (skip : Skipping) (i j : UInt64)
    (start : v.pos.toNat ≤ i.toNat) (order : i.toNat < j.toNat)
    (inside : j.toNat + 1 < result.kind.size)
    (leading : TriviaBetween result v.pos i) (gap : TriviaBetween result (i+1) j)
    (hit : castAt r.src (token_start result i) = some op)
    (target : String) (spelling : NameSpan r.src (token_start result j)
      (identifierEnd r.src (token_start result j)) target) :
    let p := token_start result j
    token_kind result i = castKind op ∧ idx v 0 = i ∧ kind v = castKind op ∧
    (ordinaryAt r.src p ∧ token_kind result j = k_lower ∧
      (∃ t d, Arrives (emittedLexer r seed) (initIR r.src r.classify).1 0 initial t p d ∧
        RowExecution (emittedLexer r seed) result j t d ∧
        Evaluated r seed t p (packed r.src p.toNat 8) (lower r.src p (packed r.src p.toNat 8))) ∧
      (∃ q, Bumped skip v i q ∧ castTarget q (kind v)) ↔ target ∈ Casts.targets) := by
  intro p
  obtain ⟨left, index, kindAt, iff⟩ := classified_cast g decisions checked op r
    (wordReader seed.bytes) (emittedCalls seed) seed.move classify size initial fuel enough result
    ok room run v entry saved skip i j start order inside leading gap hit target spelling
  refine ⟨left, index, kindAt, ?_⟩
  constructor
  · rintro ⟨hit, low, _, entered⟩
    exact iff.mp ⟨hit, low, entered⟩
  · intro member
    obtain ⟨hit, low, entered⟩ := iff.mpr member
    exact ⟨hit, low, ordinary_symbol r seed classify size initial fuel enough result ok room
      run j inside hit, entered⟩

end Lookup.Vesper.InternerProof
