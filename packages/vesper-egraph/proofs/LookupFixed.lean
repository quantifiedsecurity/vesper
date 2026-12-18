namespace Lookup.Vesper.InternerProof
open LookupEquations

def bomRoute : UInt8 := 0
def coalesceRoute : UInt8 := 4
def requireRoute : UInt8 := 5
def optionBytes : UInt64 := 2

def fixedChoice (route : UInt8) (p header : UInt64) (other : UInt8 × UInt64) :=
  if route = bomRoute then (k_bom, header)
  else if route = coalesceRoute then (k_coalesce, p + optionBytes)
  else if route = requireRoute then (k_require_some, p + optionBytes)
  else other

theorem fixed_factor (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64) (x h : UInt64) :
    fixedIR b p other x h =
      sourceIR b p (fixedChoice (scan_route p x (byte_info x) h) p h other) x h := by
  unfold fixedIR sourceIR
  generalize scan_route p x (byte_info x) h = route
  simp only [beq_iff_eq, fixedChoice, bomRoute, coalesceRoute, requireRoute, optionBytes]
  by_cases mark : route = 0
  · subst route; rfl
  by_cases coal : route = 4
  · subst route; rfl
  by_cases req : route = 5
  · subst route; rfl
  simp [mark, coal, req]

theorem fixed_byte (b : Array UInt8) (p : Nat) (i : UInt32) (inside : i.toNat < 8) :
    byte_of (packed b p 8) i = b[p+i.toNat]?.getD 0 := by
  apply UInt8.toNat_inj.mp
  rw [lane _ _ inside]
  have read := packed_lane b p i.toNat 8 inside (by decide)
  simp only [inside, ite_true, octet, Nat.shiftRight_eq_div_pow] at read
  exact read

def asciiQuestion : UInt8 := 63
def asciiBang : UInt8 := 33

theorem fixed_mark (p x h : UInt64) (other : UInt8 × UInt64) :
    fixedChoice (scan_route p x (byte_info x) h) p h other =
      if p = 0 ∧ h ≠ 0 then (k_bom, h)
      else if byte_of x 1 = asciiQuestion ∧ byte_of x 0 = asciiQuestion then (k_coalesce, p + optionBytes)
      else if byte_of x 1 = asciiQuestion ∧ byte_of x 0 = asciiBang then (k_require_some, p + optionBytes)
      else other := by
  by_cases mark : p = 0 ∧ h ≠ 0
  · simp [scan_route, mark.1, mark.2, Id.run, pure, fixedChoice, bomRoute]
  by_cases pair : byte_of x 0 = asciiQuestion ∨ byte_of x 0 = asciiBang
  · have head : x &&& 255 = 63 ∨ x &&& 255 = 33 := by
      rcases pair with h | h
      · exact .inl (UInt64.toNat_inj.mp ((head_mask x).trans (by rw [h]; rfl)))
      · exact .inr (UInt64.toNat_inj.mp ((head_mask x).trans (by rw [h]; rfl)))
    have noHeader : x &&& 0xffff ≠ 0x2123 := by
      intro header
      have eq := congrArg (fun z : UInt64 => z &&& 255) header
      rw [UInt64.and_assoc, show (0xffff : UInt64) &&& 255 = 255 by decide] at eq
      rcases head with low | low <;> rw [low] at eq <;> contradiction
    have punct : UInt8.ofInt ((byte_info x).toNat : Int) = 7 := by
      rw [read_mask]
      rcases head with low | low <;> rw [low] <;> rfl
    unfold asciiQuestion asciiBang at *
    rcases pair with e | e <;> by_cases atZero : p = 0 <;> by_cases next : byte_of x 1 = 63
    all_goals simp [scan_route, e, noHeader, punct, Id.run, pure, atZero, next, fixedChoice,
      bomRoute, coalesceRoute, requireRoute, show p = 0 → h = 0 from by grind]
  · simp only [not_or] at pair
    unfold asciiQuestion asciiBang at *
    by_cases atZero : p = 0
    · have hzero : h = 0 := by grind
      simp [scan_route, Id.run, pure, pair.1, pair.2, atZero, hzero]
      repeat' first | rfl | split
    · simp [scan_route, Id.run, pure, pair.1, pair.2, atZero]
      repeat' first | rfl | split

def bomWidth : UInt64 := 3
def utf8Mark (b : Array UInt8) : Prop :=
  b[0]? = some 0xef ∧ b[1]? = some 0xbb ∧ b[2]? = some 0xbf

instance (b : Array UInt8) : Decidable (utf8Mark b) := by
  unfold utf8Mark
  infer_instance

theorem bom_bytes (b : Array UInt8) (fits : b.size < 2^32) :
    (bom b = bomWidth ↔ utf8Mark b) ∧ (bom b = 0 ↔ ¬utf8Mark b) := by
  have width : b.size.toUInt64.toNat = b.size := Nat.mod_eq_of_lt (by omega)
  have mask : packed b 0 8 &&& 0xffffff = 0xbfbbef ↔ utf8Mark b := by
    have atByte (i : Nat) (small : i < 8) (v : UInt8) (nz : v ≠ 0) :
        b[i]? = some v ↔ octet (packed b 0 8) i = v.toNat := by
      rw [packed_lane _ _ _ _ small (by decide), ite_eq_left small, Nat.zero_add]
      cases b[i]? with
      | none => simp; exact fun h => nz (UInt8.toNat_inj.mp h.symm)
      | some u => simp [UInt8.toNat_inj]
    rw [utf8Mark, atByte 0 (by decide) _ (by decide), atByte 1 (by decide) _ (by decide),
      atByte 2 (by decide) _ (by decide), ← UInt64.toNat_inj, UInt64.toNat_and]
    change (packed b 0 8).toNat &&& (2^24-1) = 0xbfbbef ↔ _
    rw [Nat.and_two_pow_sub_one_eq_mod]
    simp only [octet, Nat.shiftRight_eq_div_pow]
    generalize (packed b 0 8).toNat = x
    change x % (2^24) = 0xbfbbef ↔ x / 1 % 256 = 239 ∧ x / 256 % 256 = 187 ∧ x / 65536 % 256 = 191
    omega
  have enough (h : utf8Mark b) : b.size.toUInt64 ≥ 3 := by
    have last := (Array.getElem?_eq_some_iff.mp h.2.2).choose
    rw [ge_iff_le, UInt64.le_iff_toNat_le, width]
    exact last
  by_cases h : utf8Mark b
  · simp [bom, bomWidth, enough h, mask.mpr h, h]
  · simp [bom, bomWidth, mask, h]

def sourceChoice (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64) :=
  let first := b[p.toNat]?.getD 0
  let second := b[p.toNat+1]?.getD 0
  if p = 0 ∧ utf8Mark b then (k_bom, bomWidth)
  else if second = asciiQuestion ∧ first = asciiQuestion then (k_coalesce, p + optionBytes)
  else if second = asciiQuestion ∧ first = asciiBang then (k_require_some, p + optionBytes)
  else other

theorem fixed_source (b : Array UInt8) (p : UInt64) (other : UInt8 × UInt64)
    (fits : b.size < 2^32) :
    fixedIR b p other (packed b p.toNat 8) (bom b) =
      readIR b p (sourceChoice b p other) := by
  rw [fixed_factor, fixed_mark, fixed_byte b _ 1 (by decide), fixed_byte b _ 0 (by decide)]
  by_cases h : utf8Mark b
  · rw [(bom_bytes b fits).1.mpr h]
    simp [readIR, sourceChoice, h, bomWidth, (bom_bytes b fits).1.mpr h]
  · rw [(bom_bytes b fits).2.mpr h]
    simp [readIR, sourceChoice, h, (bom_bytes b fits).2.mpr h]

abbrev Recognizer := Array UInt8 → UInt64 → UInt8 × UInt64 →
  UInt64 → UInt64 → Option (UInt64 × UInt8 × UInt64)

def recognizerRead (select : Recognizer) (r : LexerRun) (base : Reader) (n : Nat) : ScanInput := fun p v =>
  some (select r.src p v
    (openW (openR (readLoop base n)) r.src p scanWidth)
    (openB (openW (openR (readLoop base n))) r.src))

noncomputable def recognizerFuel (select : Recognizer) (r : LexerRun) (n : Nat) : ScanInput := fun p v => do
  let header ← «shebang_offset$fuel» n r.src
  if p ≥ r.src.size.toUInt64 then pure none else
    let x ← «word_at$fuel» n r.src p scanWidth
    pure (select r.src p v x header)

theorem recognizer_observed (select : Recognizer) (r : LexerRun) (base : Reader) (p : UInt64) (v : UInt8 × UInt64)
    (stops : ∀ x h, p ≥ r.src.size.toUInt64 → select r.src p v x h = none)
    (fits : r.src.size < 2^32) :
    let choice := select r.src p v (packed r.src p.toNat 8) (bom r.src)
    Settles (fun n => recognizerRead select r base n p v) choice ∧
    Settles (fun n => recognizerFuel select r n p v) choice := by
  dsimp only
  obtain ⟨⟨a, actual⟩, ⟨h, header⟩⟩ := header_exact base r.src
  by_cases stop : p ≥ r.src.size.toUInt64
  · refine ⟨⟨0, fun _ _ => ?_⟩, ⟨h, ?_⟩⟩
    · simp [recognizerRead, fun x h => stops x h stop]
    · intro n bound
      simp [recognizerFuel, header n bound, stop, fun x h => stops x h stop]
  have small : p.toNat + 8 ≤ 2^64 := by
    change ¬ r.src.size.toUInt64 ≤ p at stop
    rw [UInt64.le_iff_toNat_le] at stop
    have size : r.src.size.toUInt64.toNat = r.src.size := Nat.mod_eq_of_lt (by omega)
    omega
  obtain ⟨⟨j, word⟩, ⟨f, fuel⟩⟩ := read_eight base r.src p small
  refine ⟨⟨max a j, ?_⟩, ⟨max h f, ?_⟩⟩
  · intro n bound
    simp only [recognizerRead, scanWidth, Option.some.inj (word n (by omega)),
      Option.some.inj (actual n (by omega))]
  · intro n bound
    simp [recognizerFuel, scanWidth, header n (by omega), stop, fuel n (by omega)]

def fixedRead := recognizerRead fixedIR
noncomputable def fixedFuel := recognizerFuel fixedIR

theorem fixed_observed (r : LexerRun) (base : Reader) (p : UInt64) (v : UInt8 × UInt64)
    (fits : r.src.size < 2^32) :
    let choice := readIR r.src p (sourceChoice r.src p v)
    Settles (fun n => fixedRead r base n p v) choice ∧
    Settles (fun n => fixedFuel r n p v) choice := by
  dsimp only
  rw [← fixed_source _ _ _ fits]
  exact recognizer_observed fixedIR r base p v (fun _ _ stop => by simp [fixedIR, stop]) fits

def fixedRun (r : LexerRun) : LexerRun :=
  { r with other := fun t p => sourceChoice r.src p (r.other t p) }

theorem fixed_table (r : LexerRun) (base : Reader) (d : UInt64) (fits : r.src.size < 2^32) :
    let entry := initIR r.src r.classify
    ∃ out bound, (∀ n ≥ bound, ∀ depth > r.maxTok.toNat,
      lexTable (fixedRun r) d depth = some out ∧
      lexRows r (fixedRead r base n) depth entry.1 entry.2 d = some out ∧
      lexRows r (fixedFuel r n) depth entry.1 entry.2 d = some out) ∧
      Columns out r.classify ∧ out.kind.size ≤ r.maxTok.toNat + 1 ∧
      (out.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag out) := by
  intro entry
  obtain ⟨out,run,cols,size,_,ok⟩ := lex_table_total (fixedRun r) d fits
  have agree := fun t p => fixed_observed r base p (r.other t p) fits
  have eq := run (r.maxTok.toNat + 1) (Nat.lt_succ_self _)
  obtain ⟨a,exec⟩ := transport_rows r (fixedRun r).other (fixedRead r base)
    (fun t p => (agree t p).1) _ _ _ _ out eq
  obtain ⟨b,fuel⟩ := transport_rows r (fixedRun r).other (fixedFuel r)
    (fun t p => (agree t p).2) _ _ _ _ out eq
  exact ⟨out, max a b, fun n hn m hm =>
    ⟨run m hm, exec n (by omega) m hm, fuel n (by omega) m hm⟩, cols, size, ok⟩

end Lookup.Vesper.InternerProof
