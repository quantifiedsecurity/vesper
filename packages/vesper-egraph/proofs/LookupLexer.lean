namespace Lookup.Vesper.InternerProof

/- Read the actual packed punctuation records. The table is a 256-entry
product and the emitted dynamic read projects one entry per branch. -/
section PackedPunctuation
local macro "punctuation_recursion_budget" : command => `(set_option maxRecDepth 4096)
punctuation_recursion_budget

theorem read_plus : byte_info 43 = 1096042755591 := by rfl

theorem read_le : byte_info 60 = 87120160832775 := by rfl

theorem read_mask (x : UInt64) : byte_info x = byte_info (x &&& 255) := by
  unfold byte_info
  dsimp only
  have mask : ((x &&& 255) &&& 255) = (x &&& 255) := by
    rw [UInt64.and_assoc, UInt64.and_self]
  rw [mask]

def lowerClass : UInt8 := 3
def lowerByte (n : Nat) : Bool :=
  ('a'.toNat ≤ n && n ≤ 'z'.toNat) || n == '_'.toNat

def byteClass (x : UInt64) := UInt8.ofInt ((byte_info x).toNat : Int)

theorem lower_class_cover : (List.range UInt8.size).all (fun n =>
    (byteClass n.toUInt64 == lowerClass) == lowerByte n) := by decide

end PackedPunctuation

theorem field_exact (w : UInt64) (i : UInt32) (small : i.toNat < 64) :
    (field w i).toNat = w.toNat / 2^i.toNat % 256 := by
  change (UInt8.ofInt (Int.ofNat (w >>> (UInt64.ofInt ((Int.ofNat i.toNat) % 64))).toNat)).toNat = _
  have shift : (UInt64.ofInt ((Int.ofNat i.toNat) % 64)).toNat = i.toNat := by
    rw [Int.emod_eq_of_lt (a := Int.ofNat i.toNat) (Int.natCast_nonneg _) (show (i.toNat : Int) < 64 by omega), UInt64.ofInt, UInt64.toNat_ofNat',
      Int.toNat_emod (x := Int.ofNat i.toNat) (Int.natCast_nonneg _) (by decide)]
    change i.toNat % 2^64 % 2^64 = _
    rw [Nat.mod_mod, Nat.mod_eq_of_lt (by omega)]
  rw [UInt8.ofInt, UInt8.toNat_ofNat', Int.toNat_emod (x := Int.ofNat (w >>> (UInt64.ofInt ((Int.ofNat i.toNat) % 64))).toNat) (Int.natCast_nonneg _) (by decide),
    UInt64.toNat_shiftRight, shift, Nat.mod_eq_of_lt small, Nat.shiftRight_eq_div_pow]
  exact Nat.mod_mod _ _

theorem lead_le (p x : UInt64) (first : byte_of x 0 = 60) (second : byte_of x 1 = 61) :
    punctuation p x (byte_info 60) = (k_le, p + 2) := by
  rw [read_le]
  simp [punctuation, first, second, Id.run, pure]
  rfl

theorem lead_add (p x : UInt64) (first : byte_of x 0 = 43) (second : byte_of x 1 = 37)
    (info : UInt64) :
    punctuation p x info =
      if byte_of x 2 = 61 then (k_wrap_add_eq, p + 3) else (k_wrap_add, p + 2) := by
  by_cases third : byte_of x 2 = 61
  · simp [punctuation, first, second, third, Id.run, pure]
    rfl
  · simp [punctuation, first, second, third, Id.run, pure]
    rfl

theorem lane (x : UInt64) (i : UInt32) (inside : i.toNat < 8) :
    (byte_of x i).toNat = x.toNat / 2^(i.toNat * 8) % 256 := by
  have shift : (i * 8).toNat = i.toNat * 8 := by
    rw [UInt32.toNat_mul]
    change (i.toNat * 8) % 2^32 = _
    exact Nat.mod_eq_of_lt (by omega)
  have fieldEq : byte_of x i = field x (i * 8) := by rfl
  rw [fieldEq, field_exact x _ (by omega), shift]

theorem head_mask (x : UInt64) : (x &&& 255).toNat = (byte_of x 0).toNat := by
  rw [lane _ _ (by decide), UInt64.toNat_and]
  change x.toNat &&& (2^8-1) = x.toNat / 1 % (2^8)
  rw [Nat.and_two_pow_sub_one_eq_mod, Nat.div_one]

theorem le_scan (p x : UInt64) (first : byte_of x 0 = 60) (second : byte_of x 1 = 61) :
    field (byte_info x) 0 = 7 ∧
    punctuation p x (byte_info x) = (k_le, p + 2) ∧ named_kind k_le = false := by
  have key : x &&& 255 = 60 := UInt64.toNat_inj.mp ((head_mask x).trans (by rw [first]; rfl))
  rw [read_mask, key]
  exact ⟨by rw [read_le]; rfl, lead_le p x first second, rfl⟩

theorem add_scan (p x : UInt64) (first : byte_of x 0 = 43) (second : byte_of x 1 = 37) :
    field (byte_info x) 0 = 7 ∧
    punctuation p x (byte_info x) =
      (if byte_of x 2 = 61 then (k_wrap_add_eq, p + 3) else (k_wrap_add, p + 2)) ∧
    named_kind k_wrap_add = false ∧ named_kind k_wrap_add_eq = false := by
  have key : x &&& 255 = 43 := UInt64.toNat_inj.mp ((head_mask x).trans (by rw [first]; rfl))
  rw [read_mask, key]
  exact ⟨by rw [read_plus]; rfl, lead_add p x first second _, rfl, rfl⟩

/-- The scanner receives a little-endian word, zero padded beyond EOF. -/
def Window (s : String) (p x : UInt64) : Prop :=
  ∀ i : UInt32, i.toNat < 8 →
    x.toNat / 2^(i.toNat * 8) % 256 = (s.toUTF8.data[p.toNat + i.toNat]?.getD 0).toNat

theorem window_byte {s : String} {p x : UInt64} (read : Window s p x)
    (i : UInt32) (inside : i.toNat < 8) :
    byte_of x i = s.toUTF8.data[p.toNat + i.toNat]?.getD 0 :=
  UInt8.toNat_inj.mp ((lane x i inside).trans (read i inside))

theorem window_start (before word after : String) (p x : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ word ++ after) p x)
    (i : UInt32) (inside : i.toNat < 8) :
    byte_of x i = (word.toUTF8.data ++ after.toUTF8.data)[i.toNat]?.getD 0 := by
  rw [window_byte read i inside, String.append_assoc, text_append, text_append,
    start, Array.getElem?_append_right (by omega), Nat.add_sub_cancel_left]

theorem le_bytes (before after : String) (p x : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ "<=" ++ after) p x) :
    byte_of x 0 = 60 ∧ byte_of x 1 = 61 := by
  constructor
  · rw [window_start _ _ _ _ _ start read _ (by decide),
      Array.getElem?_append_left (by decide)]
    rfl
  · rw [window_start _ _ _ _ _ start read _ (by decide),
      Array.getElem?_append_left (by decide)]
    rfl

theorem add_bytes (before after : String) (p x : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ "+%" ++ after) p x) :
    byte_of x 0 = 43 ∧ byte_of x 1 = 37 ∧
    byte_of x 2 = after.toUTF8.data[0]?.getD 0 := by
  refine ⟨?_, ?_, ?_⟩
  · rw [window_start _ _ _ _ _ start read _ (by decide), Array.getElem?_append_left (by decide)]
    rfl
  · rw [window_start _ _ _ _ _ start read _ (by decide), Array.getElem?_append_left (by decide)]
    rfl
  · rw [window_start _ _ _ _ _ start read _ (by decide), Array.getElem?_append_right (by decide)]
    rfl

/-- The longest-match rule reserves the third equals sign for the
assignment operator. A stop at the two-byte prefix would lose this distinction. -/
theorem update_scan (before after : String) (p x : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ "+%" ++ after) p x)
    (update : after.toUTF8.data[0]?.getD 0 = 61) :
    punctuation p x (byte_info x) = (k_wrap_add_eq, p + 3) ∧
    (punctuation p x (byte_info x)).1 ≠ k_wrap_add := by
  obtain ⟨a, b, c⟩ := add_bytes before after p x start read
  have scan := (add_scan p x a b).2.1
  rw [ite_eq_left (c.trans update)] at scan
  rw [scan]
  exact ⟨rfl, by change k_wrap_add_eq ≠ k_wrap_add; decide⟩

def ArithmeticToken (word after : String) (kind : UInt8) : Prop :=
  word = "<=" ∧ kind = k_le ∨
  word = "+%" ∧ kind = k_wrap_add ∧ after.toUTF8.data[0]?.getD 0 ≠ 61

theorem arithmetic_scan (before word after : String) (p x : UInt64) (kind : UInt8)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ word ++ after) p x)
    (operator : ArithmeticToken word after kind) :
    field (byte_info x) 0 = 7 ∧ named_kind kind = false ∧ word.toUTF8.data.size = 2 ∧
    punctuation p x (byte_info x) = (kind, p + 2) := by
  rcases operator with ⟨rfl, rfl⟩ | ⟨rfl, rfl, noUpdate⟩
  · obtain ⟨a, b⟩ := le_bytes before after p x start read
    obtain ⟨classTag, scan, named⟩ := le_scan p x a b
    exact ⟨classTag, named, rfl, scan⟩
  · obtain ⟨a, b, c⟩ := add_bytes before after p x start read
    obtain ⟨classTag, scan, named, _⟩ := add_scan p x a b
    rw [c, ite_eq_right noUpdate] at scan
    exact ⟨classTag, named, rfl, scan⟩

/-- The symbol column has no entry at the new row, or the caller pushes
zero there for a classified punctuation token. The next token can be the
EOF sentinel. Neither case requires a mapped symbol. -/
theorem pushed_registration {t : Interner} {history : List String} (reg : Registered t history)
    (prior : Tokens) (map : Array UInt32) (kind next : UInt8) (p q : UInt64)
    (aligned : prior.kind.size = prior.start.size) (tags : prior.sym.size ≤ prior.kind.size)
    (fit : prior.start.size + 2 < 2^64)
    (lo : p.toNat < 2^32) (hi : q.toNat < 2^32)
    (before word after : String)
    (start : p.toNat = before.toUTF8.data.size)
    (stop : q.toNat = before.toUTF8.data.size + word.toUTF8.data.size)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + word.toUTF8.data.size < 2^64) :
    let two := (push_token (push_token prior kind p).2 next q).2
    let row := token_count prior
    token_kind two row = kind ∧
    ∃ id u, SourceCall (before ++ word ++ after) two map row t id u ∧
      Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  intro two row
  obtain ⟨tag, dispatch⟩ := pushed_span prior map kind next p q aligned fit lo hi
  have n : row.toNat = prior.kind.size := by
    change prior.kind.size.toUInt64.toNat = _
    exact Nat.mod_eq_of_lt (by omega)
  have empty : two.sym[row.toNat]?.getD 0 = 0 := by
    change prior.sym[row.toNat]?.getD 0 = 0
    rw [Array.getElem?_eq_none (by omega)]
    rfl
  have small : word.toUTF8.data.size + 8 < 2^64 := by omega
  obtain ⟨id, u, put, _, present, _⟩ := intern_exact t word reg.1 count small width
  exact ⟨tag, id, u,
    ⟨p, q, word, dispatch empty, slice_exact _ _ _ p q start stop, register_text_exact put⟩,
    .step count small width put (.done _), (registered_step reg count small width put).1, present⟩

/-- Compose the emitted classification with two consecutive writes of
the lexer table and the source arm of AST name registration. The caller
supplies the word loaded at the current lexer cursor. -/
theorem scanned_registration {t : Interner} {history : List String} (reg : Registered t history)
    (prior : Tokens) (map : Array UInt32) (kind next : UInt8)
    (aligned : prior.kind.size = prior.start.size) (tags : prior.sym.size ≤ prior.kind.size)
    (fit : prior.start.size + 2 < 2^64)
    (before word after : String) (p x : UInt64)
    (start : p.toNat = before.toUTF8.data.size)
    (read : Window (before ++ word ++ after) p x)
    (operator : ArithmeticToken word after kind)
    (position : p.toNat + 2 < 2^32)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + 2 < 2^64) :
    let scanned := punctuation p x (byte_info x)
    let two := (push_token (push_token prior scanned.1 p).2 next scanned.2).2
    let row := token_count prior
    field (byte_info x) 0 = 7 ∧ named_kind scanned.1 = false ∧
    token_kind two row = kind ∧
    ∃ id u, SourceCall (before ++ word ++ after) two map row t id u ∧
      Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  obtain ⟨classTag, named, length, scan⟩ := arithmetic_scan before word after p x kind start read operator
  have stop : (p + 2).toNat = p.toNat + 2 := by
    rw [UInt64.toNat_add]
    exact Nat.mod_eq_of_lt (show p.toNat + 2 < 2^64 by omega)
  rw [scan]
  exact ⟨classTag, named, pushed_registration reg prior map kind next p (p + 2) aligned tags fit
    (by omega) (by omega) before word after start (by omega) count (by omega)⟩

end Lookup.Vesper.InternerProof
