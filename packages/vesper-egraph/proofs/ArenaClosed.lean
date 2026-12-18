namespace Vesper.ArenaCorrespondence

/-- At equal fuel both modules agree even on exhaustion. A successful
answer also survives any increase of fuel in the interner extraction.
This second property lets a short successful run use the insertion
history theorem without a lower bound on the caller's budget. -/
def ExtendsAt {α : Type} (extra : Nat) (a b : Option α) :=
  (extra = 0 → a = b) ∧ ∀ x, a = some x → b = some x

theorem ExtendsAt.same {α : Type} {extra : Nat} {a : Option α} : ExtendsAt extra a a :=
  ⟨fun _ => rfl, fun _ h => h⟩

theorem ExtendsAt.bind {α β : Type} {extra : Nat} {a b : Option α} {f g : α → Option β}
    (left : ExtendsAt extra a b) (right : ∀ x, ExtendsAt extra (f x) (g x)) :
    ExtendsAt extra (a.bind f) (b.bind g) := by
  refine ⟨fun zero => by rw [left.1 zero, show f = g from funext fun x => (right x).1 zero], ?_⟩
  intro x hit
  obtain ⟨y, h, eq⟩ := Option.bind_eq_some_iff.mp hit
  exact Option.bind_eq_some_iff.mpr ⟨y, left.2 _ h, (right y).2 _ eq⟩

/-- Each field names a block in the emitted control-flow graph. The
indices are the compiler's block identifiers. The two separately emitted
interners carry identical fields but have distinct nominal types. -/
structure HashTransfer (extra n : Nat) : Prop where
  block11 : ∀ a b, ExtendsAt extra («$block_hash_bytes_11$fuel» (m := Option) n a b)
    (Lookup.Vesper.«$block_hash_bytes_11$fuel» (m := Option) (extra.add n) a b)
  block12 : ∀ a b, ExtendsAt extra («$block_hash_bytes_12$fuel» (m := Option) n a b)
    (Lookup.Vesper.«$block_hash_bytes_12$fuel» (m := Option) (extra.add n) a b)
  block10 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_10$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_10$fuel» (m := Option) (extra.add n) a b c d)
  block13 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_13$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_13$fuel» (m := Option) (extra.add n) a b c d)
  block14 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_14$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_14$fuel» (m := Option) (extra.add n) a b c d)
  block16 : ∀ a b c d e, ExtendsAt extra («$block_hash_bytes_16$fuel» (m := Option) n a b c d e)
    (Lookup.Vesper.«$block_hash_bytes_16$fuel» (m := Option) (extra.add n) a b c d e)
  block17 : ∀ a b c d e, ExtendsAt extra («$block_hash_bytes_17$fuel» (m := Option) n a b c d e)
    (Lookup.Vesper.«$block_hash_bytes_17$fuel» (m := Option) (extra.add n) a b c d e)
  block18 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_18$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_18$fuel» (m := Option) (extra.add n) a b c d)
  block2 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_2$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_2$fuel» (m := Option) (extra.add n) a b c d)
  block3 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_3$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_3$fuel» (m := Option) (extra.add n) a b c d)
  block1 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_1$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_1$fuel» (m := Option) (extra.add n) a b c d)
  block4 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_4$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_4$fuel» (m := Option) (extra.add n) a b c d)
  block5 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_5$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_5$fuel» (m := Option) (extra.add n) a b c d)
  block7 : ∀ a b c d e, ExtendsAt extra («$block_hash_bytes_7$fuel» (m := Option) n a b c d e)
    (Lookup.Vesper.«$block_hash_bytes_7$fuel» (m := Option) (extra.add n) a b c d e)
  block8 : ∀ a b c d e, ExtendsAt extra («$block_hash_bytes_8$fuel» (m := Option) n a b c d e)
    (Lookup.Vesper.«$block_hash_bytes_8$fuel» (m := Option) (extra.add n) a b c d e)
  block9 : ∀ a b c d, ExtendsAt extra («$block_hash_bytes_9$fuel» (m := Option) n a b c d)
    (Lookup.Vesper.«$block_hash_bytes_9$fuel» (m := Option) (extra.add n) a b c d)
  block0 : ∀ a, ExtendsAt extra («$block_hash_bytes_0$fuel» (m := Option) n a)
    (Lookup.Vesper.«$block_hash_bytes_0$fuel» (m := Option) (extra.add n) a)
  entry : ∀ a, ExtendsAt extra («hash_bytes$fuel» (m := Option) n a)
    (Lookup.Vesper.«hash_bytes$fuel» (m := Option) (extra.add n) a)

theorem hash_transfer (extra n : Nat) : HashTransfer extra n := by
  induction n with
  | zero =>
    constructor <;> intros <;> constructor
    all_goals first | intro zero; subst extra; rfl | intro x h; contradiction
  | succ n ih =>
    constructor
    · intros
      simp only [«$block_hash_bytes_11$fuel», Lookup.Vesper.«$block_hash_bytes_11$fuel»]
      exact ExtendsAt.same
    · intros
      simp only [«$block_hash_bytes_12$fuel», Lookup.Vesper.«$block_hash_bytes_12$fuel»]
      apply ih.block11
    · intros
      simp only [«$block_hash_bytes_10$fuel», Lookup.Vesper.«$block_hash_bytes_10$fuel»]
      split <;> first | apply ih.block12 | apply ih.block13
    · intros
      simp only [«$block_hash_bytes_13$fuel», Lookup.Vesper.«$block_hash_bytes_13$fuel»]
      apply ih.block14
    · intros
      simp only [«$block_hash_bytes_14$fuel», Lookup.Vesper.«$block_hash_bytes_14$fuel»]
      split <;> first | apply ih.block17 | apply ih.block18
    · intros
      simp only [«$block_hash_bytes_16$fuel», Lookup.Vesper.«$block_hash_bytes_16$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_hash_bytes_17$fuel», Lookup.Vesper.«$block_hash_bytes_17$fuel»]
      apply ih.block16
    · intros
      simp only [«$block_hash_bytes_18$fuel», Lookup.Vesper.«$block_hash_bytes_18$fuel»]
      apply ih.block16
    · intros
      simp only [«$block_hash_bytes_2$fuel», Lookup.Vesper.«$block_hash_bytes_2$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_hash_bytes_3$fuel», Lookup.Vesper.«$block_hash_bytes_3$fuel»]
      apply ih.block2
    · intros
      simp only [«$block_hash_bytes_1$fuel», Lookup.Vesper.«$block_hash_bytes_1$fuel»]
      split <;> first | apply ih.block3 | apply ih.block4
    · intros
      simp only [«$block_hash_bytes_4$fuel», Lookup.Vesper.«$block_hash_bytes_4$fuel»]
      apply ih.block5
    · intros
      simp only [«$block_hash_bytes_5$fuel», Lookup.Vesper.«$block_hash_bytes_5$fuel»]
      split <;> first | apply ih.block8 | apply ih.block9
    · intros
      simp only [«$block_hash_bytes_7$fuel», Lookup.Vesper.«$block_hash_bytes_7$fuel»]
      apply ih.block1
    · intros
      simp only [«$block_hash_bytes_8$fuel», Lookup.Vesper.«$block_hash_bytes_8$fuel»]
      apply ih.block7
    · intros
      simp only [«$block_hash_bytes_9$fuel», Lookup.Vesper.«$block_hash_bytes_9$fuel»]
      apply ih.block7
    · intros
      simp only [«$block_hash_bytes_0$fuel», Lookup.Vesper.«$block_hash_bytes_0$fuel»]
      apply ih.block1
    · intros
      simp only [«hash_bytes$fuel», Lookup.Vesper.«hash_bytes$fuel»]
      apply ih.block0

theorem range_transfer (t : Interner) (i : UInt64) :
    «Interner::range» t i = Lookup.Vesper.«Interner::range» (lookupTable t) i := rfl

structure SpellsTransfer (extra n : Nat) : Prop where
  block3 : ∀ t b, ExtendsAt extra («$block_Interner::spells_3$fuel» (m := Option) n t b)
    (Lookup.Vesper.«$block_Interner::spells_3$fuel» (m := Option) (extra.add n) (lookupTable t) b)
  block1 : ∀ t, ExtendsAt extra («$block_Interner::spells_1$fuel» (m := Option) n t)
    (Lookup.Vesper.«$block_Interner::spells_1$fuel» (m := Option) (extra.add n) (lookupTable t))
  block21 : ∀ t b, ExtendsAt extra («$block_Interner::spells_21$fuel» (m := Option) n t b)
    (Lookup.Vesper.«$block_Interner::spells_21$fuel» (m := Option) (extra.add n) (lookupTable t) b)
  block22 : ∀ t, ExtendsAt extra («$block_Interner::spells_22$fuel» (m := Option) n t)
    (Lookup.Vesper.«$block_Interner::spells_22$fuel» (m := Option) (extra.add n) (lookupTable t))
  block32 : ∀ t, ExtendsAt extra («$block_Interner::spells_32$fuel» (m := Option) n t)
    (Lookup.Vesper.«$block_Interner::spells_32$fuel» (m := Option) (extra.add n) (lookupTable t))
  block20 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_20$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_20$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block23 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_23$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_23$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block24 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_24$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_24$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block26 : ∀ a b c d e t g, ExtendsAt extra («$block_Interner::spells_26$fuel» (m := Option) n a b c d e t g)
    (Lookup.Vesper.«$block_Interner::spells_26$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t) g)
  block27 : ∀ a b c d e f t, ExtendsAt extra («$block_Interner::spells_27$fuel» (m := Option) n a b c d e f t)
    (Lookup.Vesper.«$block_Interner::spells_27$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t))
  block28 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_28$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_28$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block29 : ∀ a b c d e f t h, ExtendsAt extra («$block_Interner::spells_29$fuel» (m := Option) n a b c d e f t h)
    (Lookup.Vesper.«$block_Interner::spells_29$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t) h)
  block30 : ∀ a b c d e f g t, ExtendsAt extra («$block_Interner::spells_30$fuel» (m := Option) n a b c d e f g t)
    (Lookup.Vesper.«$block_Interner::spells_30$fuel» (m := Option) (extra.add n) a b c d e f g (lookupTable t))
  block31 : ∀ a b c d e f t, ExtendsAt extra («$block_Interner::spells_31$fuel» (m := Option) n a b c d e f t)
    (Lookup.Vesper.«$block_Interner::spells_31$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t))
  block33 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_33$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_33$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block34 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_34$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_34$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block5 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_5$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_5$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block6 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_6$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_6$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block16 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_16$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_16$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block4 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_4$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_4$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block7 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_7$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_7$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block8 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_8$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_8$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block10 : ∀ a b c d e t g, ExtendsAt extra («$block_Interner::spells_10$fuel» (m := Option) n a b c d e t g)
    (Lookup.Vesper.«$block_Interner::spells_10$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t) g)
  block11 : ∀ a b c d e f t, ExtendsAt extra («$block_Interner::spells_11$fuel» (m := Option) n a b c d e f t)
    (Lookup.Vesper.«$block_Interner::spells_11$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t))
  block12 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_12$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_12$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block13 : ∀ a b c d e f t h, ExtendsAt extra («$block_Interner::spells_13$fuel» (m := Option) n a b c d e f t h)
    (Lookup.Vesper.«$block_Interner::spells_13$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t) h)
  block14 : ∀ a b c d e f g t, ExtendsAt extra («$block_Interner::spells_14$fuel» (m := Option) n a b c d e f g t)
    (Lookup.Vesper.«$block_Interner::spells_14$fuel» (m := Option) (extra.add n) a b c d e f g (lookupTable t))
  block15 : ∀ a b c d e f t, ExtendsAt extra («$block_Interner::spells_15$fuel» (m := Option) n a b c d e f t)
    (Lookup.Vesper.«$block_Interner::spells_15$fuel» (m := Option) (extra.add n) a b c d e f (lookupTable t))
  block17 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_17$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_17$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block18 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::spells_18$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::spells_18$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block2 : ∀ a b t, ExtendsAt extra («$block_Interner::spells_2$fuel» (m := Option) n a b t)
    (Lookup.Vesper.«$block_Interner::spells_2$fuel» (m := Option) (extra.add n) a b (lookupTable t))
  block0 : ∀ a b t, ExtendsAt extra («$block_Interner::spells_0$fuel» (m := Option) n a b t)
    (Lookup.Vesper.«$block_Interner::spells_0$fuel» (m := Option) (extra.add n) a b (lookupTable t))
  entry : ∀ t b c, ExtendsAt extra («Interner::spells$fuel» (m := Option) n t b c)
    (Lookup.Vesper.«Interner::spells$fuel» (m := Option) (extra.add n) (lookupTable t) b c)

theorem spells_transfer (extra n : Nat) : SpellsTransfer extra n := by
  induction n with
  | zero =>
    constructor <;> intros <;> constructor
    all_goals first | intro zero; subst extra; rfl | intro x h; contradiction
  | succ n ih =>
    constructor
    · intros
      simp only [«$block_Interner::spells_3$fuel», Lookup.Vesper.«$block_Interner::spells_3$fuel»]
      exact ExtendsAt.same
    · intros
      simp only [«$block_Interner::spells_1$fuel», Lookup.Vesper.«$block_Interner::spells_1$fuel»]
      apply ih.block3
    · intros
      simp only [«$block_Interner::spells_21$fuel», Lookup.Vesper.«$block_Interner::spells_21$fuel»]
      apply ih.block3
    · intros
      simp only [«$block_Interner::spells_22$fuel», Lookup.Vesper.«$block_Interner::spells_22$fuel»]
      apply ih.block21
    · intros
      simp only [«$block_Interner::spells_32$fuel», Lookup.Vesper.«$block_Interner::spells_32$fuel»]
      apply ih.block21
    · intros
      simp only [«$block_Interner::spells_20$fuel», Lookup.Vesper.«$block_Interner::spells_20$fuel»]
      split <;> first | apply ih.block22 | apply ih.block23
    · intros
      simp only [«$block_Interner::spells_23$fuel», Lookup.Vesper.«$block_Interner::spells_23$fuel»]
      apply ih.block24
    · intros
      simp only [«$block_Interner::spells_24$fuel», Lookup.Vesper.«$block_Interner::spells_24$fuel»]
      split <;> first | apply ih.block27 | apply ih.block28
    · intros
      simp only [«$block_Interner::spells_26$fuel», Lookup.Vesper.«$block_Interner::spells_26$fuel»]
      split <;> first | apply ih.block30 | apply ih.block31
    · intros
      simp only [«$block_Interner::spells_27$fuel», Lookup.Vesper.«$block_Interner::spells_27$fuel»]
      apply ih.block26
    · intros
      simp only [«$block_Interner::spells_28$fuel», Lookup.Vesper.«$block_Interner::spells_28$fuel»]
      apply ih.block26
    · intros
      simp only [«$block_Interner::spells_29$fuel», Lookup.Vesper.«$block_Interner::spells_29$fuel»]
      split <;> first | apply ih.block32 | apply ih.block33
    · intros
      simp only [«$block_Interner::spells_30$fuel», Lookup.Vesper.«$block_Interner::spells_30$fuel»]
      apply ih.block29
    · intros
      simp only [«$block_Interner::spells_31$fuel», Lookup.Vesper.«$block_Interner::spells_31$fuel»]
      apply ih.block29
    · intros
      simp only [«$block_Interner::spells_33$fuel», Lookup.Vesper.«$block_Interner::spells_33$fuel»]
      apply ih.block34
    · intros
      simp only [«$block_Interner::spells_34$fuel», Lookup.Vesper.«$block_Interner::spells_34$fuel»]
      apply ih.block20
    · intros
      simp only [«$block_Interner::spells_5$fuel», Lookup.Vesper.«$block_Interner::spells_5$fuel»]
      apply ih.block20
    · intros
      simp only [«$block_Interner::spells_6$fuel», Lookup.Vesper.«$block_Interner::spells_6$fuel»]
      apply ih.block5
    · intros
      simp only [«$block_Interner::spells_16$fuel», Lookup.Vesper.«$block_Interner::spells_16$fuel»]
      apply ih.block5
    · intros
      simp only [«$block_Interner::spells_4$fuel», Lookup.Vesper.«$block_Interner::spells_4$fuel»]
      split <;> first | apply ih.block6 | apply ih.block7
    · intros
      simp only [«$block_Interner::spells_7$fuel», Lookup.Vesper.«$block_Interner::spells_7$fuel»]
      apply ih.block8
    · intros
      simp only [«$block_Interner::spells_8$fuel», Lookup.Vesper.«$block_Interner::spells_8$fuel»]
      split <;> first | apply ih.block11 | apply ih.block12
    · intros
      simp only [«$block_Interner::spells_10$fuel», Lookup.Vesper.«$block_Interner::spells_10$fuel»]
      split <;> first | apply ih.block14 | apply ih.block15
    · intros
      simp only [«$block_Interner::spells_11$fuel», Lookup.Vesper.«$block_Interner::spells_11$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_Interner::spells_12$fuel», Lookup.Vesper.«$block_Interner::spells_12$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_Interner::spells_13$fuel», Lookup.Vesper.«$block_Interner::spells_13$fuel»]
      split <;> first | apply ih.block16 | apply ih.block17
    · intros
      simp only [«$block_Interner::spells_14$fuel», Lookup.Vesper.«$block_Interner::spells_14$fuel»]
      apply ih.block13
    · intros
      simp only [«$block_Interner::spells_15$fuel», Lookup.Vesper.«$block_Interner::spells_15$fuel»]
      apply ih.block13
    · intros
      simp only [«$block_Interner::spells_17$fuel», Lookup.Vesper.«$block_Interner::spells_17$fuel»]
      apply ih.block18
    · intros
      simp only [«$block_Interner::spells_18$fuel», Lookup.Vesper.«$block_Interner::spells_18$fuel»]
      apply ih.block4
    · intros
      simp only [«$block_Interner::spells_2$fuel», Lookup.Vesper.«$block_Interner::spells_2$fuel»]
      apply ih.block4
    · intros
      simp only [«$block_Interner::spells_0$fuel», Lookup.Vesper.«$block_Interner::spells_0$fuel», range_transfer]
      split <;> rename_i h <;> simp only [h] <;> first | apply ih.block1 | apply ih.block2
    · intros
      simp only [«Interner::spells$fuel», Lookup.Vesper.«Interner::spells$fuel»]
      apply ih.block0

structure ProbeTransfer (extra n : Nat) : Prop where
  block2 : ∀ t b, ExtendsAt extra («$block_Interner::probe_2$fuel» (m := Option) n t b)
    (Lookup.Vesper.«$block_Interner::probe_2$fuel» (m := Option) (extra.add n) (lookupTable t) b)
  block6 : ∀ a t, ExtendsAt extra («$block_Interner::probe_6$fuel» (m := Option) n a t)
    (Lookup.Vesper.«$block_Interner::probe_6$fuel» (m := Option) (extra.add n) a (lookupTable t))
  block16 : ∀ a t, ExtendsAt extra («$block_Interner::probe_16$fuel» (m := Option) n a t)
    (Lookup.Vesper.«$block_Interner::probe_16$fuel» (m := Option) (extra.add n) a (lookupTable t))
  block1 : ∀ a b c t, ExtendsAt extra («$block_Interner::probe_1$fuel» (m := Option) n a b c t)
    (Lookup.Vesper.«$block_Interner::probe_1$fuel» (m := Option) (extra.add n) a b c (lookupTable t))
  block3 : ∀ a b c t e, ExtendsAt extra («$block_Interner::probe_3$fuel» (m := Option) n a b c t e)
    (Lookup.Vesper.«$block_Interner::probe_3$fuel» (m := Option) (extra.add n) a b c (lookupTable t) e)
  block4 : ∀ a b c d t, ExtendsAt extra («$block_Interner::probe_4$fuel» (m := Option) n a b c d t)
    (Lookup.Vesper.«$block_Interner::probe_4$fuel» (m := Option) (extra.add n) a b c d (lookupTable t))
  block5 : ∀ a b c t, ExtendsAt extra («$block_Interner::probe_5$fuel» (m := Option) n a b c t)
    (Lookup.Vesper.«$block_Interner::probe_5$fuel» (m := Option) (extra.add n) a b c (lookupTable t))
  block7 : ∀ a b c d t, ExtendsAt extra («$block_Interner::probe_7$fuel» (m := Option) n a b c d t)
    (Lookup.Vesper.«$block_Interner::probe_7$fuel» (m := Option) (extra.add n) a b c d (lookupTable t))
  block8 : ∀ a b c d t, ExtendsAt extra («$block_Interner::probe_8$fuel» (m := Option) n a b c d t)
    (Lookup.Vesper.«$block_Interner::probe_8$fuel» (m := Option) (extra.add n) a b c d (lookupTable t))
  block10 : ∀ a b c d t f, ExtendsAt extra («$block_Interner::probe_10$fuel» (m := Option) n a b c d t f)
    (Lookup.Vesper.«$block_Interner::probe_10$fuel» (m := Option) (extra.add n) a b c d (lookupTable t) f)
  block11 : ∀ a b c d e t, ExtendsAt extra («$block_Interner::probe_11$fuel» (m := Option) n a b c d e t)
    (Lookup.Vesper.«$block_Interner::probe_11$fuel» (m := Option) (extra.add n) a b c d e (lookupTable t))
  block12 : ∀ a b c d t, ExtendsAt extra («$block_Interner::probe_12$fuel» (m := Option) n a b c d t)
    (Lookup.Vesper.«$block_Interner::probe_12$fuel» (m := Option) (extra.add n) a b c d (lookupTable t))
  block13 : ∀ a b c d t, ExtendsAt extra («$block_Interner::probe_13$fuel» (m := Option) n a b c d t)
    (Lookup.Vesper.«$block_Interner::probe_13$fuel» (m := Option) (extra.add n) a b c d (lookupTable t))
  block14 : ∀ a b c t, ExtendsAt extra («$block_Interner::probe_14$fuel» (m := Option) n a b c t)
    (Lookup.Vesper.«$block_Interner::probe_14$fuel» (m := Option) (extra.add n) a b c (lookupTable t))
  block15 : ∀ a b c t e, ExtendsAt extra («$block_Interner::probe_15$fuel» (m := Option) n a b c t e)
    (Lookup.Vesper.«$block_Interner::probe_15$fuel» (m := Option) (extra.add n) a b c (lookupTable t) e)
  block17 : ∀ a b c t, ExtendsAt extra («$block_Interner::probe_17$fuel» (m := Option) n a b c t)
    (Lookup.Vesper.«$block_Interner::probe_17$fuel» (m := Option) (extra.add n) a b c (lookupTable t))
  block18 : ∀ a b c t, ExtendsAt extra («$block_Interner::probe_18$fuel» (m := Option) n a b c t)
    (Lookup.Vesper.«$block_Interner::probe_18$fuel» (m := Option) (extra.add n) a b c (lookupTable t))
  block0 : ∀ a b t, ExtendsAt extra («$block_Interner::probe_0$fuel» (m := Option) n a b t)
    (Lookup.Vesper.«$block_Interner::probe_0$fuel» (m := Option) (extra.add n) a b (lookupTable t))
  entry : ∀ t b c, ExtendsAt extra («Interner::probe$fuel» (m := Option) n t b c)
    (Lookup.Vesper.«Interner::probe$fuel» (m := Option) (extra.add n) (lookupTable t) b c)

theorem probe_transfer (extra n : Nat) : ProbeTransfer extra n := by
  induction n with
  | zero =>
    constructor <;> intros <;> constructor
    all_goals first | intro zero; subst extra; rfl | intro x h; contradiction
  | succ n ih =>
    constructor
    · intros
      simp only [«$block_Interner::probe_2$fuel», Lookup.Vesper.«$block_Interner::probe_2$fuel»]
      exact ExtendsAt.same
    · intros
      simp only [«$block_Interner::probe_6$fuel», Lookup.Vesper.«$block_Interner::probe_6$fuel»]
      apply ih.block2
    · intros
      simp only [«$block_Interner::probe_16$fuel», Lookup.Vesper.«$block_Interner::probe_16$fuel»]
      apply ih.block2
    · intros
      simp only [«$block_Interner::probe_1$fuel», Lookup.Vesper.«$block_Interner::probe_1$fuel», lookupTable]
      split <;> first | apply ih.block4 | apply ih.block5
    · intros
      simp only [«$block_Interner::probe_3$fuel», Lookup.Vesper.«$block_Interner::probe_3$fuel»]
      split <;> first | apply ih.block6 | apply ih.block7
    · intros
      simp only [«$block_Interner::probe_4$fuel», Lookup.Vesper.«$block_Interner::probe_4$fuel»]
      apply ih.block3
    · intros
      simp only [«$block_Interner::probe_5$fuel», Lookup.Vesper.«$block_Interner::probe_5$fuel»]
      apply ih.block3
    · intros
      simp only [«$block_Interner::probe_7$fuel», Lookup.Vesper.«$block_Interner::probe_7$fuel»]
      apply ih.block8
    · intros
      simp only [«$block_Interner::probe_8$fuel», Lookup.Vesper.«$block_Interner::probe_8$fuel», lookupTable]
      split <;> first | apply ih.block11 | apply ih.block12
    · intros
      simp only [«$block_Interner::probe_10$fuel», Lookup.Vesper.«$block_Interner::probe_10$fuel»]
      split <;> first | apply ih.block13 | apply ih.block14
    · intros
      simp only [«$block_Interner::probe_11$fuel», Lookup.Vesper.«$block_Interner::probe_11$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_Interner::probe_12$fuel», Lookup.Vesper.«$block_Interner::probe_12$fuel»]
      apply ih.block10
    · intros
      simp only [«$block_Interner::probe_13$fuel», Lookup.Vesper.«$block_Interner::probe_13$fuel»]
      apply ExtendsAt.bind
      · apply (spells_transfer extra n).entry
      · intro; apply ih.block15
    · intros
      simp only [«$block_Interner::probe_14$fuel», Lookup.Vesper.«$block_Interner::probe_14$fuel»]
      apply ih.block15
    · intros
      simp only [«$block_Interner::probe_15$fuel», Lookup.Vesper.«$block_Interner::probe_15$fuel»]
      split <;> first | apply ih.block16 | apply ih.block17
    · intros
      simp only [«$block_Interner::probe_17$fuel», Lookup.Vesper.«$block_Interner::probe_17$fuel»]
      apply ih.block18
    · intros
      simp only [«$block_Interner::probe_18$fuel», Lookup.Vesper.«$block_Interner::probe_18$fuel»]
      apply ih.block1
    · intros
      simp only [«$block_Interner::probe_0$fuel», Lookup.Vesper.«$block_Interner::probe_0$fuel»]
      apply ih.block1
    · intros
      simp only [«Interner::probe$fuel», Lookup.Vesper.«Interner::probe$fuel»]
      apply ih.block0

def renameSymbol (s : Symbol) : Lookup.Vesper.Symbol := ⟨s.id⟩

theorem view_transfer (extra n : Nat) (t : Interner) (q : Array UInt8) :
    ExtendsAt extra ((«Interner::lookup_view$fuel» (m := Option) n t q).map (Option.map renameSymbol))
      (Lookup.Vesper.«Interner::lookup_view$fuel» (m := Option) (extra.add n) (lookupTable t) q) := by
  cases n with
  | zero =>
    constructor
    · intro zero; subst extra; rfl
    · intro x h; contradiction
  | succ n =>
    simp only [«Interner::lookup_view$fuel», Lookup.Vesper.«Interner::lookup_view$fuel»]
    have hash := (hash_transfer extra n).entry q
    cases h : «hash_bytes$fuel» (m := Option) n q with
    | none =>
      refine ⟨fun z => ?_, fun x hit => by contradiction⟩
      rw [← hash.1 z, h]
      rfl
    | some value =>
      rw [hash.2 _ h]
      simp only [Option.bind_eq_bind, Option.bind_some]
      have probe := (probe_transfer extra n).entry t q value
      cases hp : «Interner::probe$fuel» (m := Option) n t q value with
      | none =>
        refine ⟨fun z => ?_, fun x hit => by contradiction⟩
        rw [← probe.1 z, hp]
        rfl
      | some slot =>
        rw [probe.2 _ hp]
        simp only [Option.bind_some, lookupTable]
        cases t.slots[slot.toNat]? with
        | none => exact ExtendsAt.same
        | some word => by_cases w : word == 0 <;> simp only [w, ↓reduceIte] <;> exact ExtendsAt.same

theorem ids_extend (extra n : Nat) (t : Interner) :
    ExtendsAt extra («arena_operator_ids$fuel» (m := Option) n t)
      (Lookup.Vesper.«arena_operator_ids$fuel» (m := Option) (extra.add n) (lookupTable t)) := by
  cases n with
  | zero =>
    constructor
    · intro zero; subst extra; rfl
    · intro x h; contradiction
  | succ n =>
    simp only [«arena_operator_ids$fuel», Lookup.Vesper.«arena_operator_ids$fuel»]
    have first := view_transfer extra n t "<=".toUTF8.data
    cases h : «Interner::lookup_view$fuel» (m := Option) n t "<=".toUTF8.data with
    | none =>
      refine ⟨fun z => ?_, fun x hit => by contradiction⟩
      rw [← first.1 z, h]
      rfl
    | some choice =>
      rw [first.2 _ (congrArg (Option.map (Option.map renameSymbol)) h)]
      cases choice with
      | none => exact ExtendsAt.same
      | some le =>
        have second := view_transfer extra n t "+%".toUTF8.data
        cases k : «Interner::lookup_view$fuel» (m := Option) n t "+%".toUTF8.data with
        | none =>
          refine ⟨fun z => ?_, fun x hit => by contradiction⟩
          rw [← second.1 z, k]
          rfl
        | some next =>
          rw [second.2 _ (congrArg (Option.map (Option.map renameSymbol)) k)]
          cases next <;> exact ExtendsAt.same

theorem ids_transfer (n : Nat) (t : Interner) :
    «arena_operator_ids$fuel» (m := Option) n t =
      Lookup.Vesper.«arena_operator_ids$fuel» (m := Option) n (lookupTable t) := by
  simpa using (ids_extend 0 n t).1 rfl

theorem closed_run (a : Ast) (codes : Array UInt64) (n : Nat) :
    «closed_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes =
      (do
        let t ← «checked_type_rows$fuel» (m := Option) n codes
        if t.1 && «Arena::len» a.effect_decls != 0 then
          let pair ← Lookup.Vesper.«arena_operator_ids$fuel» (m := Option) n (lookupTable a.names)
          let out ← «bound_specialize_operators$fuel» (m := Option) n a t.2 pair .Search
          pure ((out.1, t.2), out.2)
        else pure ((false, t.2), a)) := by
  simp only [«closed_specialize_tail_arenas$fuel», «closed_specialize_checked$fuel», ids_transfer]
  cases «checked_type_rows$fuel» (m := Option) n codes with
  | none => rfl
  | some t =>
    rcases t with ⟨ok, rows⟩
    simp only [Option.bind_eq_bind, Option.bind_some]
    by_cases guard : (ok && «Arena::len» a.effect_decls != 0) = true
    · simp only [guard, ↓reduceIte]
      cases Lookup.Vesper.«arena_operator_ids$fuel» (m := Option) n (lookupTable a.names) with
      | none => rfl
      | some pair =>
        simp only [Option.bind_some]
        cases «bound_specialize_operators$fuel» (m := Option) n a rows pair .Search <;> rfl
    · simp only [guard]
      rfl

theorem closed_entry (a : Ast) (codes : Array UInt64) (lookup : OperatorLookup) (n : Nat)
    (ids : «arena_operator_ids$fuel» (m := Option) n a.names = some (lookup a.names)) :
    «closed_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes =
      «bound_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes lookup := by
  rw [closed_run, bound_entry, ← ids_transfer, ids]
  simp only [Option.bind_eq_bind, Option.bind_some]

open _root_.Lookup.Vesper.InternerProof


theorem closed_lookup (a : Ast) (codes : Array UInt64) (n : Nat) (rows : Array TypeRow) (after : Ast)
    (changed : «closed_specialize_tail_arenas$fuel» (m := Option) (n+2) a codes =
      some ((true, rows), after)) :
    ∃ answer, «arena_operator_ids$fuel» (m := Option) n a.names = some answer := by
  rw [closed_run] at changed
  simp only [Option.bind_eq_bind, Option.bind_eq_some_iff] at changed
  obtain ⟨t, _, hit⟩ := changed
  split at hit
  · rw [Option.bind_eq_some_iff] at hit
    obtain ⟨answer, found, _⟩ := hit
    exact ⟨answer, (ids_transfer _ _).trans found⟩
  · simp at hit

/-- A changed traversal must pass both entry blocks, the four blocks
that select the specialization and the two module entry blocks. -/
theorem closed_depth (a : Ast) (codes : Array UInt64) (size : codes.size < 2^64)
    (n : Nat) (rows : Array TypeRow) (after : Ast)
    (changed : «closed_specialize_tail_arenas$fuel» (m := Option) n a codes =
      some ((true, rows), after)) : 8 ≤ n := by
  match n with
  | 0 | 1 => contradiction
  | m+2 =>
    obtain ⟨answer, found⟩ := closed_lookup a codes m rows after changed
    rw [closed_entry a codes (fun _ => answer) m found] at changed
    obtain ⟨⟨ge, _, _⟩, _, chosen⟩ := bound_changed a codes (fun _ => answer) size m rows after changed
    have pos : 4 ≤ m := by omega
    obtain ⟨k, rfl⟩ : ∃ k, m = k + 4 := ⟨m - 4, by omega⟩
    match k with
    | 0 | 1 =>
      cases answer with
      | none =>
        change some (false, a) = some (true, after) at chosen
        simp at chosen
      | some ids =>
        change none = some (true, after) at chosen
        contradiction
    | _+2 => omega

/-- This entry receives only the AST and encoded rows. The recovered
lookup uses the actual depth of this traversal and its original names,
even at visits following earlier writes. -/
theorem closed_history (a : Ast) (codes : Array UInt64) {capacity : UInt64} {initial : Lookup.Vesper.Interner}
    {history : List String} (start : Initializes capacity initial)
    (added : Added initial history (lookupTable a.names))
    (size : codes.size < 2^64) (fit : a.m_items.size < 2^64) (width : FitsAst a) :
    ∀ budget rows after,
      «closed_specialize_tail_arenas$fuel» (m := Option) budget a codes =
        some ((true, rows), after) →
      ∃ n, budget = n+8 ∧ Prefix codes rows ∧ codes.size = rows.size * 3 ∧
      "<=" ∈ history ∧ "+%" ∈ history ∧
      let le := (history.eraseDups.idxOf "<=").toUInt32
      let add := (history.eraseDups.idxOf "+%").toUInt32
      let p := selectedPass rows le add n
      ∃ xs, xs.Pairwise (fun x y : RowVisit => x.1 < y.1) ∧
        (∀ j b, (j, b) ∈ xs ↔ Eligible (p.read a) j b) ∧
        BoundRun p n xs a false (true, after) ∧
        driveAt p n xs a false = (true, after) ∧ after.names = a.names ∧
        ∀ pre post j body, xs = pre ++ (j, body) :: post →
          let before := (driveAt p n pre a false).2
          let left := n - 5 * pre.length
          let visit := boundPass p (left-9)
          before.names = a.names ∧
          «arena_operator_ids$fuel» (n+6) before.names =
            some (some (le, add)) ∧
          boundAttempt p before body (left-3) = some (visit.step before body) ∧
          ((visit.step before body).1 = true → ∀ caller cont,
            LinkedAttempt visit before body caller cont ∧
            ∃ id r b depth plan, tail_at before.exprs.items before.lists.items p.syn body = some id ∧
              interner_request before p.k rows p.syn p.keys id = some r ∧
              left-9 = depth+9 ∧
              «production_proposal$fuel» (m := Option) (left-9) .Search r = some (some b) ∧
              graphSearch (depth+2) r (arena_candidate r) = some (some plan) ∧
              readPlan r plan = some b) := by
  obtain ⟨proofLimit, run⟩ := bound_history a codes start added emptyBase size fit width
  obtain ⟨lookupLimit, lookup⟩ := history_lookup a start added emptyBase
  intro budget rows after changed
  have minimum := closed_depth a codes size budget rows after changed
  obtain ⟨n, rfl⟩ : ∃ n, budget = n+8 := ⟨budget-8, by omega⟩
  obtain ⟨answer, found⟩ := closed_lookup a codes (n+6) rows after changed
  let extra := max proofLimit lookupLimit
  let d := extra + (n+6)
  have higher : Lookup.Vesper.«arena_operator_ids$fuel» (m := Option) d (lookupTable a.names) =
      some answer := (ids_extend extra (n+6) a.names).2 _ found
  obtain ⟨fuel, opened⟩ := lookup d (by unfold d extra; omega)
  have link : «arena_operator_ids$fuel» (m := Option) (n+6) a.names =
      some (lookupFrom emptyBase d a.names) := by rw [found, ← higher, fuel, opened]
  rw [closed_entry a codes (lookupFrom emptyBase d) (n+6) link] at changed
  obtain ⟨pref, len, le, add, xs, order, all, trace, drive, same, visits⟩ :=
    run d (by unfold d extra; omega) n rows after changed
  refine ⟨n, rfl, pref, len, le, add, xs, order, all, trace, drive, same, ?_⟩
  intro pre post j body split before left visit
  obtain ⟨names, ids, attempt, hit⟩ := visits pre post j body split
  refine ⟨names, ?_, attempt, hit⟩
  rw [show before.names = a.names from names, found, ← higher]
  rw [names] at ids
  exact ids

end Vesper.ArenaCorrespondence
