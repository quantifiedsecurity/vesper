namespace Lookup.Vesper.InternerProof
open LookupEquations Vesper.GrammarNonMalleability.LL Vesper.GrammarNonMalleability.LL.Certificate

def asciiByte : UInt8 := 98
def asciiApostrophe : UInt8 := 39
def asciiQuote : UInt8 := 34

def literalPrefix (a s : UInt8) : Bool :=
  (a == asciiByte && (s == asciiApostrophe || s == asciiQuote)) ||
  (a == asciiRaw && (s == asciiQuote || s == asciiHash))

/-- The raw-prefix lookup affects which raw form wins, never whether
    the ordinary lower-case recognizer is selected. -/
theorem identifier_factor (table : UInt8 → UInt64) (line : UInt64 → UInt64)
    (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64) (x h : UInt64) :
    identifierIR table line b p other x h =
      castIR line b p (if scan_route p x (byte_info x) h = lowerRoute ∧
        ¬ literalPrefix (byte_of x 0) (byte_of x 1) then lower b p x else other) x h := by
  unfold identifierIR castIR lowerRoute
  generalize scan_route p x (byte_info x) h = route
  by_cases hit : route = 3
  · subst route
    generalize byte_of x 0 = a
    generalize byte_of x 1 = s
    by_cases raw : a = 114
    · subst a
      by_cases hash : s = 35
      · subst s
        simp [literalPrefix, asciiRaw, asciiHash]
      by_cases quote : s = 34
      · subst s; rfl
      simp [literalPrefix, asciiRaw, asciiHash, asciiQuote, asciiByte, hash, quote]
    by_cases byte : a = 98
    · subst a
      by_cases single : s = 39
      · subst s; rfl
      by_cases double : s = 34
      · subst s; rfl
      simp [literalPrefix, asciiByte, asciiApostrophe, asciiQuote, asciiRaw, double, single]
    simp [literalPrefix, asciiByte, asciiRaw, raw, byte]
  · simp [hit]

theorem lower_class (x : UInt64) :
    byteClass x = lowerClass ↔ lowerByte (byte_of x 0).toNat := by
  let n := (byte_of x 0).toNat
  have small : n < 256 := (byte_of x 0).toNat_lt
  have code := List.all_eq_true.mp lower_class_cover n (List.mem_range.mpr small)
  have head : x &&& 255 = n.toUInt64 := UInt64.toNat_inj.mp ((head_mask x).trans
    (Nat.mod_eq_of_lt (by omega : n < 2^64)).symm)
  rw [beq_iff_eq] at code
  rw [byteClass, read_mask, head]
  exact (beq_iff_eq (a := byteClass n.toUInt64) (b := lowerClass)).symm.trans
    (by rw [code])

theorem lower_route (b : Array UInt8) (p : UInt64) :
    let x := packed b p.toNat 8
    scan_route p x (byte_info x) (bom b) = lowerRoute ↔ lowerByte (NextByte b p.toNat).toNat := by
  intro x
  have first : byte_of x 0 = NextByte b p.toNat := fixed_byte b p.toNat 0 (by decide)
  rw [← first, ← lower_class]
  have head := head_mask x
  constructor
  · intro hit
    unfold byteClass lowerClass
    apply Classical.byContradiction
    intro no
    have distribute (c : Prop) [Decidable c] (a z : UInt8) :
        ((if c then a else z) = 3) ↔ (if c then a = 3 else z = 3) := by split <;> rfl
    simp [scan_route, Id.run, pure, lowerRoute, no, distribute] at hit
  · intro hit
    have letter := (lower_class x).mp hit
    have range : (byte_of x 0).toNat = 95 ∨
        (97 ≤ (byte_of x 0).toNat ∧ (byte_of x 0).toNat ≤ 122) := by
      simpa [lowerByte, Or.comm] using letter
    have noApostrophe : byte_of x 0 ≠ 39 := by
      intro eq
      rw [eq] at range
      exact absurd range (by decide)
    have noHeader : x &&& 0xffff ≠ 0x2123 := by
      intro header
      have eq := congrArg (fun z : UInt64 => z &&& 255) header
      rw [UInt64.and_assoc, show (0xffff : UInt64) &&& 255 = 255 by decide] at eq
      have low : (x &&& 255).toNat = 35 := by rw [eq]; rfl
      omega
    unfold byteClass lowerClass at hit
    by_cases zero : p = 0
    · have noBom : bom b = 0 := by
        subst p
        apply ite_eq_right
        intro mark
        have eq := congrArg (fun z : UInt64 => z &&& 255) mark.2
        rw [UInt64.and_assoc, show (0xffffff : UInt64) &&& 255 = 255 by decide] at eq
        have low : (x &&& 255).toNat = 239 := by
          change (packed b 0 8 &&& 255).toNat = _
          rw [eq]; rfl
        omega
      simp [scan_route, zero, noBom, noApostrophe, noHeader, hit, lowerRoute, Id.run, pure]
    · simp [scan_route, zero, noApostrophe, noHeader, hit, lowerRoute, Id.run, pure]

def ordinaryAt (b : Array UInt8) (p : UInt64) : Prop :=
  lowerByte (NextByte b p.toNat).toNat ∧
  ¬literalPrefix (NextByte b p.toNat) (NextByte b (p.toNat+1)) ∧ castAt b p = none

def identifierScan (table : UInt8 → UInt64) : Recognizer :=
  fun b => identifierIR table (lineEnd b) b

theorem ordinary_live (b : Array UInt8) (p : UInt64) (hit : ordinaryAt b p) :
    p.toNat < b.size := by
  apply Classical.byContradiction
  intro outside
  have letter := hit.1
  rw [NextByte, Array.getElem?_eq_none (by omega)] at letter
  contradiction

theorem ordinary_scan (table : UInt8 → UInt64) (b : Array UInt8) (p : UInt64)
    (other : UInt8 × UInt64) (fits : b.size < 2^32) (hit : ordinaryAt b p) :
    let x := packed b p.toNat 8
    identifierScan table b p other x (bom b) = some (x, lower b p x) := by
  intro x
  have live := ordinary_live _ _ hit
  obtain ⟨letter, quote, cast⟩ := hit
  have atStart : ¬p ≥ b.size.toUInt64 := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le, show b.size.toUInt64.toNat = b.size by
      exact Nat.mod_eq_of_lt (by omega)]
    omega
  have route := (lower_route b p).mpr letter
  have first : byte_of x 0 = NextByte b p.toNat := fixed_byte b p.toNat 0 (by decide)
  have second : byte_of x 1 = NextByte b (p.toNat+1) := fixed_byte b p.toNat 1 (by decide)
  have third : byte_of x 2 = NextByte b (p.toNat+2) := fixed_byte b p.toNat 2 (by decide)
  rw [identifierScan, identifier_factor, cast_factor]
  change castBytes (NextByte b p.toNat) (NextByte b (p.toNat+1))
    (NextByte b (p.toNat+2)) = none at cast
  change scan_route p x (byte_info x) (bom b) = lowerRoute at route
  simp only [route, first, second, third, cast, quote, shebangIR, atStart]
  rfl

theorem target_lead (target : String) (member : target ∈ Casts.targets) :
    0 < target.toUTF8.data.size ∧ ∀ b (p : UInt64),
      NextByte b p.toNat = target.toUTF8.data[0]?.getD 0 → ordinaryAt b p := by
  have all : Casts.targets.all (fun t =>
    let first := t.toUTF8.data[0]?.getD 0
    decide (0 < t.toUTF8.data.size) && lowerByte first.toNat && first != asciiByte &&
      first != asciiRaw && first != asciiA) := by decide
  have hit := List.all_eq_true.mp all _ member
  simp only [Bool.and_eq_true, decide_eq_true_eq, bne_iff_ne] at hit
  obtain ⟨⟨⟨⟨live, letter⟩, byte⟩, raw⟩, other⟩ := hit
  refine ⟨live, ?_⟩
  intro b p start
  unfold NextByte at start
  simp only [ordinaryAt, NextByte, castAt, start, literalPrefix, castBytes, letter, other,
    false_and, ite_false, beq_eq_false_iff_ne.mpr byte, beq_eq_false_iff_ne.mpr raw]
  exact ⟨trivial, by intro h; contradiction, trivial⟩

theorem target_start (b : Array UInt8) (p stop : UInt64) (target : String)
    (span : NameSpan b p stop target) (member : target ∈ Casts.targets) : ordinaryAt b p := by
  obtain ⟨live, lead⟩ := target_lead _ member
  apply lead
  rw [NextByte, ← Nat.add_zero p.toNat, span.2 0 live]

theorem identifier_observed (table : UInt8 → UInt64) (r : LexerRun) (base : Reader)
    (p : UInt64) (v : UInt8 × UInt64) (fits : r.src.size < 2^32) (hit : ordinaryAt r.src p) :
    let x := packed r.src p.toNat 8
    let choice := some (x, lower r.src p x)
    Settles (fun n => recognizerRead (identifierScan table) r base n p v) choice ∧
    Settles (fun n => recognizerFuel (identifierScan table) r n p v) choice := by
  dsimp only
  rw [← ordinary_scan table r.src p v fits hit]
  exact recognizer_observed (identifierScan table) r base p v
    (fun _ _ stop => by simp [identifierScan, identifierIR, stop]) fits

/-- Start at a source offset with a real CFG result. Neither the routing
    choice nor the kind is assumed in the grammar-to-scanner direction. -/
theorem scanned_target (g : Grammar String String) (decisions : Decisions String String)
    (checked : Casts.checks g decisions) (op : Casts.Op)
    (r : LexerRun) (reader : SymbolReader) (calls : SymbolCalls) (base : MoveBase)
    (t : Tokens) (p d : UInt64) (classify : r.classify = true)
    (space : t.kind.size.toUInt64 < r.maxTok) (target : String)
    (size : r.src.size < 2^32)
    (spelling : NameSpan r.src p (identifierEnd r.src p) target)
    (bits : Nat) (ready : SlotReady t bits)
    (small : bits+1 < 63) (fits : (freshID t).toNat < 2^32)
    (table : UInt8 → UInt64) (other pair : UInt8 × UInt64) (word : UInt64)
    (scan : identifierScan table r.src p other (packed r.src p.toNat 8) (bom r.src) =
      some (word, pair))
    (u : Tokens) (write : attempt (symbolsRun r reader (liveIntern calls base)) t p d word pair =
      Sum.inr ((u, pair.2), d))
    (q : P) (rest : Successful r.src r.profile r.classify r.maxTok r.maxDiag u pair.2 q.t)
    (atSlot : (idx q 0).toNat = t.sym.size) :
    ordinaryAt r.src p ∧ pair.1 = k_lower ∧ CastDecision g decisions op q ↔
      target ∈ Casts.targets := by
  have row (hit : ordinaryAt r.src p) :
      pair.1 = k_lower ∧ CastDecision g decisions op q ↔ target ∈ Casts.targets := by
    have inside := Nat.le_of_lt (ordinary_live _ _ hit)
    rw [ordinary_scan _ _ _ _ size hit] at scan
    obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj scan)
    exact classified_target g decisions checked op r reader calls base t p d classify space target
      (by omega) inside spelling bits ready small fits u write q rest atSlot
  constructor
  · exact fun h => (row h.1).mp h.2
  · intro member
    have hit := target_start _ _ _ _ spelling member
    exact ⟨hit, (row hit).mpr member⟩

end Lookup.Vesper.InternerProof
