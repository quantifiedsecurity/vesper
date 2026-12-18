namespace Lookup.Vesper.InternerProof
open LookupEquations

def carriageReturn : UInt8 := 13
def lineFeed : UInt8 := 10

def lineBreak (b : Array UInt8) (i : Nat) : Bool :=
  let c := b[i]?.getD 0
  c == carriageReturn || c == lineFeed

def FirstLineEnd (b : Array UInt8) (p q : UInt64) : Prop :=
  p.toNat ≤ q.toNat ∧ q.toNat ≤ b.size ∧
    (q.toNat = b.size ∨ lineBreak b q.toNat) ∧
    ∀ i, p.toNat ≤ i → i < q.toNat → ¬lineBreak b i

theorem line_step (b : Array UInt8) (p : UInt64)
    (fits : b.size < 2^32) (inside : p.toNat ≤ b.size) :
    lineIR b p = if p.toNat = b.size ∨ lineBreak b p.toNat then .inl p else .inr (p+1) := by
  have width : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
  have last : p ≥ b.size.toUInt64 ↔ p.toNat = b.size := by
    rw [ge_iff_le, UInt64.le_iff_toNat_le, width]
    omega
  by_cases atEnd : p.toNat = b.size
  · simp [lineIR, last, atEnd]
  have read := Array.getElem?_eq_getElem (xs := b) (i := p.toNat) (by omega)
  have exactByte : byte b p = b[p.toNat]?.getD 0 := by
    simp [byte, read, Id.run, pure]
  simp only [lineIR, last, atEnd, lineBreak, exactByte, carriageReturn, lineFeed, Bool.or_eq_true,
    false_or, ite_false, ite_true, beq_iff_eq]
  repeat' first | rfl | split | grind

def lineRun (b : Array UInt8) : Nat → UInt64 → Option UInt64
  | 0, _ => none
  | n+1, p =>
    match lineIR b p with
    | .inl q => some q
    | .inr q => lineRun b n q

theorem line_total (b : Array UInt8) (fits : b.size < 2^32) (n : Nat)
    (p : UInt64) (inside : p.toNat ≤ b.size) (room : b.size ≤ p.toNat + n) :
    ∃ q, FirstLineEnd b p q ∧ ∀ k > n, lineRun b k p = some q := by
  induction n generalizing p with
  | zero =>
    have done : p.toNat = b.size := by omega
    refine ⟨p, ⟨Nat.le_refl _, inside, .inl done, fun _ _ _ => by omega⟩, ?_⟩
    rintro (_|k) depth
    · omega
    · simp [lineRun, line_step b p fits inside, done]
  | succ n ih =>
    by_cases stop : p.toNat = b.size ∨ lineBreak b p.toNat
    · refine ⟨p, ⟨Nat.le_refl _, inside, stop, fun _ _ _ => by omega⟩, ?_⟩
      rintro (_|k) depth
      · omega
      · simp only [lineRun, line_step b p fits inside, ite_eq_left stop]
    have next : (p+1).toNat = p.toNat + 1 := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by change p.toNat + 1 < 2^64; omega)]
      rfl
    obtain ⟨q, ⟨ge, le, endAt, first⟩, run⟩ := ih (p+1) (by omega) (by omega)
    refine ⟨q, ⟨by omega, le, endAt, ?_⟩, ?_⟩
    · intro i lo hi
      by_cases eq : i = p.toNat
      · subst i; exact fun h => stop (.inr h)
      · exact first i (by omega) hi
    · rintro (_|k) depth
      · omega
      · simp only [lineRun, line_step b p fits inside, ite_eq_right stop]
        exact run k (by omega)

def lineEnd (b : Array UInt8) (p : UInt64) :=
  (lineRun b (b.size + 1) p).getD p

theorem line_exact (b : Array UInt8) (fits : b.size < 2^32)
    (p : UInt64) (inside : p.toNat ≤ b.size) :
    FirstLineEnd b p (lineEnd b p) ∧
    ∀ n > b.size - p.toNat, lineRun b n p = some (lineEnd b p) := by
  obtain ⟨q, first, run⟩ := line_total b fits (b.size - p.toNat) p inside (by omega)
  simp only [lineEnd, run (b.size + 1) (by omega), Option.getD_some]
  exact ⟨first, run⟩

def shebangWidth : UInt64 := 2
def asciiHash : UInt8 := 35
def shebangRoute : UInt8 := 1
def shebangMask : UInt64 := 0xffff
def shebangWord : UInt64 := 0x2123

theorem shebang_route (p x h : UInt64) :
    scan_route p x (byte_info x) h = shebangRoute ↔
      p = h ∧ x &&& shebangMask = shebangWord := by
  by_cases atZero : p = 0
  · by_cases start : h = 0
    · simp [scan_route, atZero, start, Id.run, pure, shebangRoute, shebangMask, shebangWord]
      repeat' first | rfl | split | grind
    · simp [scan_route, atZero, start, Ne.symm start, Id.run, pure, shebangRoute]
  · by_cases atHeader : p = h <;> by_cases mark : x &&& shebangMask = shebangWord
    all_goals
      unfold shebangMask shebangWord at *
      simp [scan_route, atZero, atHeader, mark, Id.run, pure, shebangRoute]
      repeat' first | rfl | split | grind

def ShebangAt (b : Array UInt8) (p : UInt64) : Prop :=
  p = bom b ∧ b[p.toNat]?.getD 0 = asciiHash ∧ b[p.toNat+1]?.getD 0 = asciiBang

instance (b : Array UInt8) (p : UInt64) : Decidable (ShebangAt b p) := by
  unfold ShebangAt
  infer_instance

theorem shebang_bytes (b : Array UInt8) (p : UInt64) :
    let x := packed b p.toNat 8
    scan_route p x (byte_info x) (bom b) = shebangRoute ↔ ShebangAt b p := by
  intro x
  have first : byte_of x 0 = b[p.toNat]?.getD 0 := fixed_byte b p.toNat 0 (by decide)
  have second : byte_of x 1 = b[p.toNat+1]?.getD 0 := fixed_byte b p.toNat 1 (by decide)
  rw [shebang_route, ShebangAt, ← UInt64.toNat_inj (a := x &&& shebangMask),
    UInt64.toNat_and, ← first, ← second]
  apply and_congr_right
  intro _
  rw [← UInt8.toNat_inj, ← UInt8.toNat_inj (a := byte_of _ 1),
    lane _ _ (by decide), lane _ _ (by decide)]
  change x.toNat &&& (2^16-1) = 0x2123 ↔ x.toNat / 1 % 256 = 35 ∧ x.toNat / 256 % 256 = 33
  rw [Nat.and_two_pow_sub_one_eq_mod]
  omega

theorem shebang_factor (line : UInt64 → UInt64) (b : Array UInt8) (p : UInt64)
    (v : UInt8 × UInt64) (x h : UInt64) :
    shebangIR line b p v x h =
      fixedIR b p (if scan_route p x (byte_info x) h = shebangRoute then
        (k_shebang, line (p + shebangWidth)) else v) x h := by
  unfold shebangIR fixedIR
  generalize scan_route p x (byte_info x) h = route
  by_cases hit : route = shebangRoute
  · subst route; rfl
  unfold shebangRoute at hit
  simp [shebangRoute, hit]

def shebangChoice (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64) :=
  if ShebangAt b p then (k_shebang, lineEnd b (p + shebangWidth)) else sourceChoice b p v

theorem shebang_source (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64)
    (fits : b.size < 2^32) :
    shebangIR (lineEnd b) b p v (packed b p.toNat 8) (bom b) =
      readIR b p (shebangChoice b p v) := by
  rw [shebang_factor, fixed_source _ _ _ fits]
  have mark := shebang_bytes b p
  dsimp only at mark
  simp only [mark, shebangChoice]
  by_cases hit : ShebangAt b p
  · have noMark : ¬(p = 0 ∧ utf8Mark b) := by
      intro h
      have eq := (bom_bytes b fits).1.mpr h.2
      rw [← hit.1, h.1] at eq
      contradiction
    simp [hit, sourceChoice, noMark, hit.2.1, asciiHash, asciiQuestion, asciiBang]
  · simp [hit]

theorem shebang_end (b : Array UInt8) (p : UInt64) (v : UInt8 × UInt64)
    (fits : b.size < 2^32) (hit : ShebangAt b p) :
    let q := lineEnd b (p + shebangWidth)
    shebangChoice b p v = (k_shebang, q) ∧ p.toNat + 2 ≤ q.toNat ∧
    FirstLineEnd b (p + shebangWidth) q ∧
    ∀ n > b.size - (p.toNat + 2), lineRun b n (p + shebangWidth) = some q := by
  have enough : p.toNat + 2 ≤ b.size := by
    apply Classical.byContradiction
    intro bad
    have eq := hit.2.2
    rw [Array.getElem?_eq_none (by omega)] at eq
    contradiction
  have next : (p + shebangWidth).toNat = p.toNat + 2 := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by change p.toNat + 2 < 2^64; omega)]
    rfl
  obtain ⟨first, run⟩ := line_exact b fits (p + shebangWidth) (by omega)
  rw [next] at run
  refine ⟨by simp [shebangChoice, hit], ?_, first, run⟩
  rw [← next]
  exact first.1

def shebangScan : Recognizer := fun b => shebangIR (lineEnd b) b

theorem shebang_observed (r : LexerRun) (base : Reader) (p : UInt64) (v : UInt8 × UInt64)
    (fits : r.src.size < 2^32) :
    let choice := readIR r.src p (shebangChoice r.src p v)
    Settles (fun n => recognizerRead shebangScan r base n p v) choice ∧
    Settles (fun n => recognizerFuel shebangScan r n p v) choice := by
  dsimp only
  rw [← shebang_source _ _ _ fits]
  exact recognizer_observed shebangScan r base p v
    (fun _ _ stop => by simp [shebangScan, shebangIR, stop]) fits

def shebangRun (r : LexerRun) : LexerRun :=
  { r with other := fun t p => shebangChoice r.src p (r.other t p) }

theorem shebang_table (r : LexerRun) (base : Reader) (d : UInt64) (fits : r.src.size < 2^32) :
    let entry := initIR r.src r.classify
    ∃ out bound, (∀ n ≥ bound, ∀ depth > r.maxTok.toNat,
      lexTable (shebangRun r) d depth = some out ∧
      lexRows r (recognizerRead shebangScan r base n) depth entry.1 entry.2 d = some out ∧
      lexRows r (recognizerFuel shebangScan r n) depth entry.1 entry.2 d = some out) ∧
      Columns out r.classify ∧ out.kind.size ≤ r.maxTok.toNat + 1 ∧
      (out.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag out) := by
  intro entry
  obtain ⟨out,run,cols,size,_,ok⟩ := lex_table_total (shebangRun r) d fits
  have agree := fun t p => shebang_observed r base p (r.other t p) fits
  have eq := run (r.maxTok.toNat + 1) (Nat.lt_succ_self _)
  obtain ⟨a,exec⟩ := transport_rows r (shebangRun r).other (recognizerRead shebangScan r base)
    (fun t p => (agree t p).1) _ _ _ _ out eq
  obtain ⟨b,fuel⟩ := transport_rows r (shebangRun r).other (recognizerFuel shebangScan r)
    (fun t p => (agree t p).2) _ _ _ _ out eq
  exact ⟨out, max a b, fun n hn m hm =>
    ⟨run m hm, exec n (by omega) m hm, fuel n (by omega) m hm⟩, cols, size, ok⟩

end Lookup.Vesper.InternerProof
