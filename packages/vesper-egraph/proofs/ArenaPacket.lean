namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

-- Instruction decoding consumes three words at the current cursor. The
-- request alone narrows to UInt32. The exact equations also describe
-- truncated input, invalid codes and wraparound of the read cursor.
def advance (w : Words) : Words := ⟨w.args,w.«at»+1+1+1⟩

def received (b : SessionBuilder) (w : Words) (out : Value × SessionBuilder) : Value × SessionBuilder × Words :=
  (out.1,commitRaw b out.2,advance w)

def packetAt (s : Seeds) (n : Nat) := openPacket (planAt s n)

theorem packet_open (plan : SessionBuilder → UInt32 → UInt64 → UInt64 →
    Bool → Value → Value → Value × SessionBuilder) (b : SessionBuilder) (w : Words)
    (opt : Bool) (x y : Value) :
    openPacket plan b w opt x y =
      received b w (plan b (n32 (header w).1) (header w).2.1 (header w).2.2 opt x y) := by
  simp only [openPacket,header,received,commitRaw,advance,«Words::next»,«$block_Words::next_0»,
    Id.run,pure,n32,«$block_n32_0»]

theorem packet_exact (s : Seeds) (n : Nat) (b : SessionBuilder) (w : Words)
    (opt : Bool) (x y : Value) :
    packetAt s n b w opt x y =
      received b w (planAt s n b (n32 (header w).1) (header w).2.1 (header w).2.2 opt x y) ∧
    («planned_packet$fuel» (n+1) b w opt x y : Option _) =
      (do
        let result ← «planned$fuel» n b (n32 (header w).1) (header w).2.1 (header w).2.2 opt x y
        pure (received b w result)) := by
  constructor
  · exact packet_open (planAt s n) b w opt x y
  · simp only [«planned_packet$fuel»,header,received,advance,«Words::next»,
      «$block_Words::next_0»,Id.run,n32,«$block_n32_0»]
    rfl

theorem packet_stable (s : Seeds) (b : SessionBuilder) (w : Words)
    (code arg pack : UInt64) (opt : Bool) (x y : Value)
    (words : header w = (code,arg,pack)) (out : Value × SessionBuilder)
    (run : Stable (fun n => planAt s n b (n32 code) arg pack opt x y)
      (fun n => «planned$fuel» n b (n32 code) arg pack opt x y) out) :
    Stable (fun n => packetAt s n b w opt x y)
      (fun n => «planned_packet$fuel» n b w opt x y) (received b w out) := by
  obtain ⟨bound,done⟩ := run
  refine ⟨bound+1,?_⟩
  rintro (_|n) h
  · omega
  obtain ⟨_,fuel⟩ := packet_exact s n b w opt x y
  obtain ⟨_,reported⟩ := done n (by omega)
  have finished := (done (n+1) (by omega)).1
  rw [words] at fuel
  dsimp only at fuel reported finished ⊢
  refine ⟨?_,?_⟩
  · rw [(packet_exact s (n+1) b w opt x y).1,words]
    exact congrArg (received b w) finished
  · rw [fuel,reported]
    rfl

theorem cursor_after (before after : U) (code arg pack : UInt64)
    (fits : before.size + 3 < 2^64) :
    advance (packet before after code arg pack) =
      ⟨before ++ #[code,arg,pack] ++ after, (before.size+3).toUInt64⟩ := by
  unfold advance packet
  congr 1
  apply UInt64.toNat_inj.mp
  have initial : before.size.toUInt64.toNat = before.size := Nat.mod_eq_of_lt (by omega)
  have final : (before.size+3).toUInt64.toNat = before.size+3 := Nat.mod_eq_of_lt fits
  simp only [UInt64.toNat_add,initial,final,show (1:UInt64).toNat = 1 from rfl]
  omega

-- The success conditions include the actual invalid-sentinel test in
-- Body.inst. No obligation about the surrounding body is folded into
-- this packet theorem.
theorem packet_word (s : Seeds) (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 1) (op : WordOp) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool)
    (before after : U) (fits : before.size + 3 < 2^64) :
    let w := packet before after binaryPlan.toUInt64 (request op) wordKind
    ∃ out, Stable (fun n => packetAt s n b w opt x y)
      (fun n => «planned_packet$fuel» n b w opt x y)
      (out.1,out.2,⟨w.args,(before.size+3).toUInt64⟩) ∧
      is_invalid out.1 = false ∧ out.2.helpers = b.helpers ∧
      out.2.raw.position = b.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  obtain ⟨out,run,ok,helpers,same,read⟩ := planned_word s b free env room op x y l r left right opt
  intro w
  have step := packet_stable s b w binaryPlan.toUInt64 (request op) wordKind opt x y
    (header_exact before after _ _ _ fits) out run
  unfold received commitRaw w at step
  rw [cursor_after _ _ _ _ _ fits,commit_helpers b out.2 helpers] at step
  refine ⟨out,step,?_,helpers,same,read⟩
  change (out.1.id == invalid) = false
  exact beq_eq_false_iff_ne.mpr ok

theorem packet_guard (s : Seeds) (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 2) (op : GuardOp) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool)
    (before after : U) (fits : before.size + 3 < 2^64) :
    let w := packet before after comparePlan.toUInt64 op.tag wordKind
    ∃ last cmp ext, Inputs s b last x y opt ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (fun n => packetAt s n b w opt x y)
        (fun n => «planned_packet$fuel» n b w opt x y)
        ((combine last ext).1,(combine last ext).2,⟨w.args,(before.size+3).toUInt64⟩) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = b.helpers ∧ ext.2.position = b.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  obtain ⟨last,cmp,ext,inputs,saved,wide,run,helpers,same,read⟩ :=
    planned_guard s b free env room op x y l r left right opt
  intro w
  have step := packet_stable s b w comparePlan.toUInt64 op.tag wordKind opt x y
    (header_exact before after _ _ _ fits) (combine last ext) run
  unfold received commitRaw w at step
  rw [cursor_after _ _ _ _ _ fits,commit_helpers b (combine last ext).2 helpers] at step
  refine ⟨last,cmp,ext,inputs,saved,wide,step,?_,helpers,same,read⟩
  change (ext.1 == invalid) = false
  exact beq_eq_false_iff_ne.mpr wide.valid.1

-- A missing request word yields an invalid result. A short record with
-- a present request is different: Words.arg supplies zero for each
-- absent immediate, so it need not be rejected.
theorem packet_exhausted (s : Seeds) (b : SessionBuilder) (w : Words)
    (missing : w.args.size ≤ w.«at».toNat) (opt : Bool) (x y : Value) :
    ∃ bad, Stable (fun n => packetAt s n b w opt x y)
      (fun n => «planned_packet$fuel» n b w opt x y) (bad,b,advance w) ∧
      is_invalid bad = true := by
  have first : (header w).1 = 0 := by
    change «Words::arg» w w.«at» = 0
    simp only [«Words::arg»,«$block_Words::arg_0»,Array.getElem?_eq_none missing]
    rfl
  have noRequest : header w = (0,(header w).2.1,(header w).2.2) := by
    rw [← first]
  refine ⟨⟨invalid⟩,packet_stable s b w 0 _ _ opt x y noRequest (⟨invalid⟩,b) ?_,rfl⟩
  -- The false branch passes the request, comparison, binary, unary
  -- and conversion tests and then returns through the CFG join blocks.
  refine ⟨22,?_⟩
  intro n hn
  obtain ⟨k,rfl⟩ := Nat.exists_eq_add_of_le hn
  rw [Nat.add_comm 22 k]
  constructor <;> rfl

end Resumption.Vesper.Scalar
