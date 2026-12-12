import ExtractorSoundness
import VesperExtracted.WordArithmetic
import VesperExtracted.WordArithmeticInput

namespace VesperProofs.WordArithmetic

open Vesper.Generator.OwnedIR
open Vesper.ExtractorSoundness.Scalar

private def inputs (a b : BitVec bits) : List Value :=
  [.word (encode a), .word (encode b)]

private def returned (value : Value) : Result := ⟨value, [], []⟩

private def wire (value : BitVec bits) : Result := returned (.word (encode value))

private def frame (a b u v w x y z : BitVec bits) : List Value :=
  [a, b, u, v, w, x, y, z].map (Value.word ∘ encode)

private def expected (signed : Bool) (a b : BitVec bits) : Result :=
  ⟨.unit, [a + b, a - b, a * b,
    saturating signed .add a b, saturating signed .sub a b, saturating signed .mul a b].map
      (Value.word ∘ encode), []⟩

private def observed (bitsOf : α → BitVec bits) (value : Unit × α × α × α × α × α × α) : Result :=
  let (_, u, v, w, x, y, z) := value
  ⟨.unit, [u, v, w, x, y, z].map (Value.word ∘ encode ∘ bitsOf), []⟩

private def scalarBody (width : WordWidth) (signed : Bool) (op : ArithOp) (name : String) : Function :=
  ⟨name, [("a", .inArg), ("b", .inArg)],
    [⟨[], [(0, .read .inoutArg ("a", [])), (1, .read .inoutArg ("b", [])),
            (2, .checkedArithmetic width signed op 0 1)], .ret 2⟩]⟩

private theorem scalar_run (width : WordWidth) (signed : Bool) (op : ArithOp) (name : String)
    (a b : BitVec width.bits) (body : sourceProgram.lookup name = some (scalarBody width signed op name)) :
    invoke sourceProgram 1 name (inputs a b) =
      (checked signed op a b).map wire := by
  simp only [invoke, invokeWith, invokeWithSemantics, body]
  generalize sourceProgram = program
  have result : width.checked signed op (encode a) (encode b) =
      (checked signed op a b).map encode := by
    rw [← checked_agrees, narrow_encode, narrow_encode]
  simp [run_succ, runStep, scalarBody, guard, inputs, evalSourceBlock, blockStep, field, List.lookup,
    Option.bind, result]
  cases checked signed op a b <;> rfl

/-- Normalized PlaceIR for the six total operations. Register numbers are
those of the input fixture after the common operand reads are shared. -/
private def totalBody (width : WordWidth) (signed : Bool) (name : String) : Function :=
  let saturate := if signed then WordOp.saturateSigned else WordOp.saturate
  ⟨name, [("a", .inArg), ("b", .inArg), ("sum", .inoutArg), ("difference", .inoutArg),
    ("product", .inoutArg), ("clamped_sum", .inoutArg), ("clamped_difference", .inoutArg),
    ("clamped_product", .inoutArg)], [⟨[],
    [(0, .read .inoutArg ("a", [])), (1, .read .inoutArg ("b", [])),
     (2, .arithmetic width (.wrap .add) 0 1), (3, .write ("sum", []) 2),
     (6, .arithmetic width (.wrap .sub) 0 1), (7, .write ("difference", []) 6),
     (10, .arithmetic width (.wrap .mul) 0 1), (11, .write ("product", []) 10),
     (14, .arithmetic width (saturate .add) 0 1), (15, .write ("clamped_sum", []) 14),
     (18, .arithmetic width (saturate .sub) 0 1), (19, .write ("clamped_difference", []) 18),
     (22, .arithmetic width (saturate .mul) 0 1), (23, .write ("clamped_product", []) 22),
     (24, .unit)], .ret 24⟩]⟩

private theorem total_run (width : WordWidth) (signed : Bool) (name : String)
    (a b u v w x y z : BitVec width.bits) (body : sourceProgram.lookup name = some (totalBody width signed name)) :
    invoke sourceProgram 1 name (frame a b u v w x y z) = some (expected signed a b) := by
  simp only [invoke, invokeWith, invokeWithSemantics, body]
  generalize sourceProgram = program
  have wraps (op : ArithOp) :
      width.apply (.wrap op) (encode a) (encode b) = encode (op.eval a b) := by
    rw [← arithmetic_agrees, arithmetic, narrow_encode, narrow_encode]
  have clamps (op : ArithOp) :
      width.apply ((if signed then WordOp.saturateSigned else WordOp.saturate) op)
        (encode a) (encode b) = encode (saturating signed op a b) := by
    have same := saturating_agrees width signed op (encode a) (encode b)
    rw [narrow_encode, narrow_encode] at same
    cases signed <;> exact same.symm
  change some (Result.mk .unit [
    .word (width.apply (.wrap .add) (encode a) (encode b)),
    .word (width.apply (.wrap .sub) (encode a) (encode b)),
    .word (width.apply (.wrap .mul) (encode a) (encode b)),
    .word (width.apply ((if signed then WordOp.saturateSigned else WordOp.saturate) .add)
      (encode a) (encode b)),
    .word (width.apply ((if signed then WordOp.saturateSigned else WordOp.saturate) .sub)
      (encode a) (encode b)),
    .word (width.apply ((if signed then WordOp.saturateSigned else WordOp.saturate) .mul)
      (encode a) (encode b))] []) = _
  rw [wraps, wraps, wraps, clamps, clamps, clamps]
  rfl

private theorem u8_ofInt (n : Int) : (UInt8.ofInt n).toBitVec = BitVec.ofInt 8 n := by
  apply BitVec.toNat_eq.mpr
  rw [UInt8.toNat_toBitVec, UInt8.ofInt, UInt8.toNat_ofNat', BitVec.toNat_ofInt]
  exact Nat.mod_eq_of_lt (BitVec.isLt (BitVec.ofInt 8 n))

theorem arithmetic_u8 (a b u v w x y z : UInt8) :
    invoke sourceProgram 1 "total_u8"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed UInt8.toBitVec (Vesper.total_u8 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_u8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_u8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt8.toBitVec) ∧
    invoke sourceProgram 1 "sub_u8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_u8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt8.toBitVec) ∧
    invoke sourceProgram 1 "mul_u8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_u8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt8.toBitVec) := by
  refine ⟨(total_run .bits8 false "total_u8" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits8 false .add "add_u8" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits8 false .sub "sub_u8" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits8 false .mul "mul_u8" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · simp only [Vesper.total_u8, Vesper.«$block_total_u8_0», observed, List.map_cons, Function.comp_apply, Id.run,
      pure, u8_ofInt]
    rfl
  all_goals
    first | unfold Vesper.add_u8 | unfold Vesper.sub_u8 | unfold Vesper.mul_u8
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

theorem arithmetic_i8 (a b u v w x y z : Int8) :
    invoke sourceProgram 1 "total_i8"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed Int8.toBitVec (Vesper.total_i8 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_i8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_i8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int8.toBitVec) ∧
    invoke sourceProgram 1 "sub_i8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_i8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int8.toBitVec) ∧
    invoke sourceProgram 1 "mul_i8" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_i8 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int8.toBitVec) := by
  refine ⟨(total_run .bits8 true "total_i8" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits8 true .add "add_i8" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits8 true .sub "sub_i8" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits8 true .mul "mul_i8" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · rfl
  all_goals
    first | unfold Vesper.add_i8 | unfold Vesper.sub_i8 | unfold Vesper.mul_i8
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

private theorem u16_ofInt (n : Int) : (UInt16.ofInt n).toBitVec = BitVec.ofInt 16 n := by
  apply BitVec.toNat_eq.mpr
  rw [UInt16.toNat_toBitVec, UInt16.ofInt, UInt16.toNat_ofNat', BitVec.toNat_ofInt]
  exact Nat.mod_eq_of_lt (BitVec.isLt (BitVec.ofInt 16 n))

theorem arithmetic_u16 (a b u v w x y z : UInt16) :
    invoke sourceProgram 1 "total_u16"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed UInt16.toBitVec (Vesper.total_u16 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_u16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_u16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt16.toBitVec) ∧
    invoke sourceProgram 1 "sub_u16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_u16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt16.toBitVec) ∧
    invoke sourceProgram 1 "mul_u16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_u16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt16.toBitVec) := by
  refine ⟨(total_run .bits16 false "total_u16" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits16 false .add "add_u16" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits16 false .sub "sub_u16" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits16 false .mul "mul_u16" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · simp only [Vesper.total_u16, Vesper.«$block_total_u16_0», observed, List.map_cons, Function.comp_apply, Id.run,
      pure, u16_ofInt]
    rfl
  all_goals
    first | unfold Vesper.add_u16 | unfold Vesper.sub_u16 | unfold Vesper.mul_u16
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

theorem arithmetic_i16 (a b u v w x y z : Int16) :
    invoke sourceProgram 1 "total_i16"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed Int16.toBitVec (Vesper.total_i16 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_i16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_i16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int16.toBitVec) ∧
    invoke sourceProgram 1 "sub_i16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_i16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int16.toBitVec) ∧
    invoke sourceProgram 1 "mul_i16" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_i16 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int16.toBitVec) := by
  refine ⟨(total_run .bits16 true "total_i16" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits16 true .add "add_i16" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits16 true .sub "sub_i16" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits16 true .mul "mul_i16" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · rfl
  all_goals
    first | unfold Vesper.add_i16 | unfold Vesper.sub_i16 | unfold Vesper.mul_i16
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

private theorem u32_ofInt (n : Int) : (UInt32.ofInt n).toBitVec = BitVec.ofInt 32 n := by
  apply BitVec.toNat_eq.mpr
  rw [UInt32.toNat_toBitVec, UInt32.ofInt, UInt32.toNat_ofNat', BitVec.toNat_ofInt]
  exact Nat.mod_eq_of_lt (BitVec.isLt (BitVec.ofInt 32 n))

theorem arithmetic_u32 (a b u v w x y z : UInt32) :
    invoke sourceProgram 1 "total_u32"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed UInt32.toBitVec (Vesper.total_u32 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_u32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_u32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt32.toBitVec) ∧
    invoke sourceProgram 1 "sub_u32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_u32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt32.toBitVec) ∧
    invoke sourceProgram 1 "mul_u32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_u32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt32.toBitVec) := by
  refine ⟨(total_run .bits32 false "total_u32" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits32 false .add "add_u32" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits32 false .sub "sub_u32" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits32 false .mul "mul_u32" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · simp only [Vesper.total_u32, Vesper.«$block_total_u32_0», observed, List.map_cons, Function.comp_apply, Id.run,
      pure, u32_ofInt]
    rfl
  all_goals
    first | unfold Vesper.add_u32 | unfold Vesper.sub_u32 | unfold Vesper.mul_u32
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

theorem arithmetic_i32 (a b u v w x y z : Int32) :
    invoke sourceProgram 1 "total_i32"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed Int32.toBitVec (Vesper.total_i32 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_i32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_i32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int32.toBitVec) ∧
    invoke sourceProgram 1 "sub_i32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_i32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int32.toBitVec) ∧
    invoke sourceProgram 1 "mul_i32" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_i32 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int32.toBitVec) := by
  refine ⟨(total_run .bits32 true "total_i32" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits32 true .add "add_i32" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits32 true .sub "sub_i32" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits32 true .mul "mul_i32" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · rfl
  all_goals
    first | unfold Vesper.add_i32 | unfold Vesper.sub_i32 | unfold Vesper.mul_i32
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

private theorem u64_ofInt (n : Int) : (UInt64.ofInt n).toBitVec = BitVec.ofInt 64 n := by
  apply BitVec.toNat_eq.mpr
  rw [UInt64.toNat_toBitVec, UInt64.ofInt, UInt64.toNat_ofNat', BitVec.toNat_ofInt]
  exact Nat.mod_eq_of_lt (BitVec.isLt (BitVec.ofInt 64 n))

theorem arithmetic_u64 (a b u v w x y z : UInt64) :
    invoke sourceProgram 1 "total_u64"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed UInt64.toBitVec (Vesper.total_u64 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_u64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_u64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt64.toBitVec) ∧
    invoke sourceProgram 1 "sub_u64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_u64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt64.toBitVec) ∧
    invoke sourceProgram 1 "mul_u64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_u64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ UInt64.toBitVec) := by
  refine ⟨(total_run .bits64 false "total_u64" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits64 false .add "add_u64" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits64 false .sub "sub_u64" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits64 false .mul "mul_u64" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · simp only [Vesper.total_u64, Vesper.«$block_total_u64_0», observed, List.map_cons, Function.comp_apply, Id.run,
      pure, u64_ofInt]
    rfl
  all_goals
    first | unfold Vesper.add_u64 | unfold Vesper.sub_u64 | unfold Vesper.mul_u64
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

theorem arithmetic_i64 (a b u v w x y z : Int64) :
    invoke sourceProgram 1 "total_i64"
      (frame a.toBitVec b.toBitVec u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec) =
      some (observed Int64.toBitVec (Vesper.total_i64 a b u v w x y z)) ∧
    invoke sourceProgram 1 "add_i64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.add_i64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int64.toBitVec) ∧
    invoke sourceProgram 1 "sub_i64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.sub_i64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int64.toBitVec) ∧
    invoke sourceProgram 1 "mul_i64" (inputs a.toBitVec b.toBitVec) =
      (Vesper.mul_i64 (m := Except Vesper.ArithOverflow) a b).toOption.map (wire ∘ Int64.toBitVec) := by
  refine ⟨(total_run .bits64 true "total_i64" a.toBitVec b.toBitVec
      u.toBitVec v.toBitVec w.toBitVec x.toBitVec y.toBitVec z.toBitVec rfl).trans ?_,
    (scalar_run .bits64 true .add "add_i64" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits64 true .sub "sub_i64" a.toBitVec b.toBitVec rfl).trans ?_,
    (scalar_run .bits64 true .mul "mul_i64" a.toBitVec b.toBitVec rfl).trans ?_⟩
  · rfl
  all_goals
    first | unfold Vesper.add_i64 | unfold Vesper.sub_i64 | unfold Vesper.mul_i64
    simp only [checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not]
    split <;> split <;> first | rfl | contradiction

/- Checked arithmetic in an arbitrary lawful target monad. The operational
   result none denotes arithmetic overflow here. The nonempty entry budget
   and defined operands below rule out exhaustion and failed register reads. -/
namespace Checked

open Vesper (Effect_Fail ArithOverflow)
variable {α β γ δ ε : Type}

abbrev Action (α : Type) :=
  (m : Type → Type) → [Monad m] → [Effect_Fail ArithOverflow m] → m α

def perform {m : Type → Type} [Monad m] [Effect_Fail ArithOverflow m]
    (outcome : Option α) (k : α → m β) : m β :=
  match outcome with
  | some value => k value
  | none => Effect_Fail.raise ArithOverflow.mk >>= fun impossible => nomatch impossible

theorem perform_bind {m : Type → Type} [Monad m] [Effect_Fail ArithOverflow m]
    (outcome : Option α) (next : α → Option β) (k : β → m γ) :
    perform (outcome.bind next) k = perform outcome (fun value => perform (next value) k) := by
  cases outcome <;> rfl

/-- The continuation can itself perform effects. On overflow the only
    action is the supplied handler's raise, whose result type is Empty. -/
def Represents (outcome : Option α) (action : Action β) (toSource : β → α) : Prop :=
  ∀ (m : Type → Type) [Monad m] [LawfulMonad m] [Effect_Fail ArithOverflow m]
    (γ : Type) (k : α → m γ),
    (action m >>= fun value => k (toSource value)) = perform outcome k

theorem Represents.pure (toSource : β → α) (value : β) :
    Represents (some (toSource value)) (fun _ _ _ => pure value) toSource := by
  intro m _ _ _ γ k
  exact pure_bind _ _

theorem Represents.bind {outcome : Option α} {action : Action β} {toSource : β → α}
    (first : Represents outcome action toSource)
    {next : α → Option δ} {thenDo : β → Action ε} {convert : ε → δ}
    (rest : ∀ value, Represents (next (toSource value)) (thenDo value) convert) :
    Represents (outcome.bind next)
      (fun m _ _ => action m >>= fun value => thenDo value m) convert := by
  intro m _ _ _ γ k
  rw [bind_assoc, perform_bind, ← first]
  apply congrArg (Bind.bind (action m))
  funext value
  exact rest value m γ k

/-- Recover the precise source outcome even if a particular handler
    cannot distinguish success from failure. -/
theorem Represents.observe {outcome : Option α} {action : Action β} {toSource : β → α}
    (proof : Represents outcome action toSource) :
    (action (Except ArithOverflow)).toOption.map toSource = outcome := by
  have eq := proof (Except ArithOverflow) α Pure.pure
  cases outcome <;> cases actual : action (Except ArithOverflow) <;>
    rw [actual] at eq <;> exact congrArg Except.toOption eq

theorem Represents.iff {outcome : Option α} {action : Action β} {toSource : β → α}
    (proof : Represents outcome action toSource) (candidate : Option α) :
    Represents candidate action toSource ↔ outcome = candidate := by
  constructor
  · intro other
    exact proof.observe.symm.trans other.observe
  · rintro rfl
    exact proof

/-- Each row stores the actual emitted definitions, with their handler
    dictionaries still polymorphic. -/
abbrev Binary (α : Type) :=
  (m : Type → Type) → [Monad m] → [Effect_Fail ArithOverflow m] → α → α → m α

structure Operations (width : WordWidth) where
  word : Type
  bits : word → BitVec width.bits
  suffix : String
  add : Binary word
  sub : Binary word
  mul : Binary word

def operations : (width : WordWidth) → Bool → Operations width
  | .bits8, false => ⟨UInt8, UInt8.toBitVec, "u8", @Vesper.add_u8, @Vesper.sub_u8, @Vesper.mul_u8⟩
  | .bits8, true => ⟨Int8, Int8.toBitVec, "i8", @Vesper.add_i8, @Vesper.sub_i8, @Vesper.mul_i8⟩
  | .bits16, false => ⟨UInt16, UInt16.toBitVec, "u16", @Vesper.add_u16, @Vesper.sub_u16, @Vesper.mul_u16⟩
  | .bits16, true => ⟨Int16, Int16.toBitVec, "i16", @Vesper.add_i16, @Vesper.sub_i16, @Vesper.mul_i16⟩
  | .bits32, false => ⟨UInt32, UInt32.toBitVec, "u32", @Vesper.add_u32, @Vesper.sub_u32, @Vesper.mul_u32⟩
  | .bits32, true => ⟨Int32, Int32.toBitVec, "i32", @Vesper.add_i32, @Vesper.sub_i32, @Vesper.mul_i32⟩
  | .bits64, false => ⟨UInt64, UInt64.toBitVec, "u64", @Vesper.add_u64, @Vesper.sub_u64, @Vesper.mul_u64⟩
  | .bits64, true => ⟨Int64, Int64.toBitVec, "i64", @Vesper.add_i64, @Vesper.sub_i64, @Vesper.mul_i64⟩

def Operations.action (ops : Operations width) (op : ArithOp) (a b : ops.word) : Action ops.word :=
  fun m _ _ => match op with
    | .add => ops.add m a b
    | .sub => ops.sub m a b
    | .mul => ops.mul m a b

def Operations.name (ops : Operations width) (op : ArithOp) : String :=
  (match op with | .add => "add_" | .sub => "sub_" | .mul => "mul_") ++ ops.suffix

/-- Read the scalar result of an invocation on the freshly extracted
    single-operation body. The following lemma checks every body before
    interpreting absence as overflow. -/
def sourceStep (width : WordWidth) (signed : Bool) (op : ArithOp) (a b : BitVec width.bits) :
    Option (BitVec width.bits) := do
  let ⟨.word result, [], []⟩ ← invoke sourceProgram 1 ((operations width signed).name op)
    (inputs a b) | none
  return narrow width result

theorem sourceStep_agrees (width : WordWidth) (signed : Bool) (op : ArithOp)
    (a b : BitVec width.bits) : sourceStep width signed op a b = checked signed op a b := by
  have body : sourceProgram.lookup ((operations width signed).name op) =
      some (scalarBody width signed op ((operations width signed).name op)) := by
    cases width <;> cases signed <;> cases op <;> rfl
  rw [sourceStep, scalar_run width signed op _ _ _ body]
  cases checked signed op a b with
  | none => rfl
  | some word => exact congrArg some (narrow_encode width word)

/-- Unfold each actual emitted primitive and discharge both sides of its
    guard. Empty eliminates all continuations after a raise. -/
theorem binary_correspondence (width : WordWidth) (signed : Bool) (op : ArithOp)
    (a b : (operations width signed).word) :
    let ops := operations width signed
    Represents (sourceStep width signed op (ops.bits a) (ops.bits b))
      (ops.action op a b) ops.bits := by
  dsimp only
  rw [sourceStep_agrees]
  cases width <;> cases signed <;> cases op
  all_goals
    simp only [operations, WordWidth.bits] at a b ⊢
    intro m _ _ _ γ k
    simp only [Operations.action, checked, Bool.not_eq_true', Bool.eq_false_iff, ite_not,
      Vesper.add_u8, Vesper.sub_u8, Vesper.mul_u8, Vesper.add_i8, Vesper.sub_i8, Vesper.mul_i8,
      Vesper.add_u16, Vesper.sub_u16, Vesper.mul_u16, Vesper.add_i16, Vesper.sub_i16, Vesper.mul_i16,
      Vesper.add_u32, Vesper.sub_u32, Vesper.mul_u32, Vesper.add_i32, Vesper.sub_i32, Vesper.mul_i32,
      Vesper.add_u64, Vesper.sub_u64, Vesper.mul_u64, Vesper.add_i64, Vesper.sub_i64, Vesper.mul_i64]
    split <;> split <;> first | contradiction | simp only [perform, bind_assoc, pure_bind]
  all_goals
    first
    | rfl
    | apply congrArg (Bind.bind (Effect_Fail.raise ArithOverflow.mk : m Empty))
      funext impossible
      cases impossible

inductive Expr (word : Type) where
  | value (x : word)
  | binary (op : ArithOp) (left right : Expr word)

def evalSource (width : WordWidth) (signed : Bool) :
    Expr (operations width signed).word → Option (BitVec width.bits)
  | .value x => some ((operations width signed).bits x)
  | .binary op left right => do
    let a ← evalSource width signed left
    let b ← evalSource width signed right
    sourceStep width signed op a b

def evalTarget (ops : Operations width) : Expr ops.word → Action ops.word
  | .value x => fun _ _ _ => pure x
  | .binary op left right => fun m _ _ => do
    let a ← evalTarget ops left m
    let b ← evalTarget ops right m
    ops.action op a b m

theorem expression_correspondence (width : WordWidth) (signed : Bool)
    (expr : Expr (operations width signed).word) :
    let ops := operations width signed
    Represents (evalSource width signed expr) (evalTarget ops expr) ops.bits := by
  dsimp only
  induction expr with
  | value x => exact Represents.pure _ x
  | binary op left right ihl ihr =>
    rw [evalSource, evalTarget]
    apply ihl.bind
    intro a
    apply ihr.bind
    intro b
    exact binary_correspondence width signed op a b

theorem expression_iff (width : WordWidth) (signed : Bool)
    (expr : Expr (operations width signed).word) (outcome : Option (BitVec width.bits)) :
    let ops := operations width signed
    Represents outcome (evalTarget ops expr) ops.bits ↔ evalSource width signed expr = outcome :=
  (expression_correspondence width signed expr).iff outcome

#print axioms binary_correspondence
#print axioms expression_iff

/-- A linearized expression can share intermediates and overwrite dead
    registers. Its operands must already be defined when they are read. -/
inductive Operand (word : Type) where
  | input (name : String)
  | literal (value : word)
  | binary (op : ArithOp) (left right : Nat)

abbrev Row (word : Type) := Nat × Operand word

def Operand.available (params : List String) (known : List Nat) : Operand α → Prop
  | .input key => key ∈ params
  | .literal _ => True
  | .binary _ left right => left ∈ known ∧ right ∈ known

def defined (params : List String) (out : Nat) : List Nat → List (Row α) → Prop
  | known, [] => out ∈ known
  | known, (dst, operand) :: rows =>
    operand.available params known ∧ defined params out (dst :: known) rows

def Operand.instr (ops : Operations width) (signed : Bool) : Operand ops.word → Instr
  | .input key => .read .inoutArg (key, [])
  | .literal value => .word (ops.bits value).toNat
  | .binary op left right => .checkedArithmetic width signed op left right

def Operand.target (ops : Operations width) (args : String → ops.word) (regs : Nat → ops.word) :
    Operand ops.word → Action ops.word
  | .input key => fun _ _ _ => pure (args key)
  | .literal value => fun _ _ _ => pure value
  | .binary op left right => ops.action op (regs left) (regs right)

def assign (regs : Nat → α) (dst : Nat) (value : α) : Nat → α :=
  fun reg => if reg = dst then value else regs reg

def runRows (ops : Operations width) (args : String → ops.word) (out : Nat) :
    List (Row ops.word) → (Nat → ops.word) → Action ops.word
  | [], regs => fun _ _ _ => pure (regs out)
  | (dst, operand) :: rows, regs => fun m _ _ => do
    let result ← operand.target ops args regs m
    runRows ops args out rows (assign regs dst result) m

def Operations.value (ops : Operations width) (value : ops.word) : Value :=
  .word (encode (ops.bits value))

private def save (s : State) (dst : Nat) (value : BitVec bits) : State :=
  {s with regs := (dst, .word (encode value)) :: s.regs}

def Matches (ops : Operations width) (known : List Nat) (regs : Nat → ops.word) (s : State) :=
  ∀ reg ∈ known, s.regs.lookup reg = some (ops.value (regs reg))

private theorem save_matches (ops : Operations width) (dst : Nat) (value : ops.word)
    (known : List Nat) (regs : Nat → ops.word) (s : State) (matched : Matches ops known regs s) :
    Matches ops (dst :: known) (assign regs dst value) (save s dst (ops.bits value)) := by
  intro reg member
  by_cases same : reg = dst
  · subst reg
    simp [save, assign, Operations.value]
  · have prior : reg ∈ known := (List.mem_cons.mp member).resolve_left same
    simpa [save, List.lookup_cons, assign, same, beq_eq_false_iff_ne.mpr same] using matched reg prior

private theorem operand_step (width : WordWidth) (signed : Bool)
    (params : List String) (known : List Nat) (fuel : Nat) (call : Invoke) (s : State)
    (args : String → (operations width signed).word) (regs : Nat → (operations width signed).word)
    (dst : Nat) (operand : Operand (operations width signed).word)
    (available : operand.available params known)
    (locals : ∀ key ∈ params, s.locals.lookup key = some ((operations width signed).value (args key)))
    (matched : Matches (operations width signed) known regs s) :
    let ops := operations width signed
    ∃ result : Option (BitVec width.bits),
      blockStep fuel call s (dst, operand.instr ops signed) = result.map (save s dst) ∧
      Represents result (operand.target ops args regs) ops.bits := by
  dsimp only
  let ops := operations width signed
  cases operand with
  | input key =>
    refine ⟨some (ops.bits (args key)), ?_, Represents.pure _ _⟩
    simp [Operand.instr, blockStep, locals key available, field, save, ops, Operations.value]
  | literal value =>
    exact ⟨some (ops.bits value), rfl, Represents.pure _ _⟩
  | binary op left right =>
    obtain ⟨first, second⟩ := available
    refine ⟨_, ?_, binary_correspondence width signed op (regs left) (regs right)⟩
    rw [sourceStep_agrees]
    have a := matched left first
    have b := matched right second
    simp only [Operations.value] at a b
    simp only [Operand.instr, blockStep, a, b, Option.bind_apply, Option.bind_some,
      ← checked_agrees, narrow_encode]
    cases checked signed op ((operations width signed).bits (regs left))
      ((operations width signed).bits (regs right)) <;> rfl

def code (ops : Operations width) (signed : Bool) (rows : List (Row ops.word)) : List (Nat × Instr) :=
  rows.map fun (dst, operand) => (dst, operand.instr ops signed)

def sourceRows (ops : Operations width) (signed : Bool) (out : Nat) (fuel : Nat) (call : Invoke)
    (rows : List (Row ops.word)) (s : State) : Option Result := do
  let final ← evalSourceBlock fuel call (code ops signed rows) s
  return ⟨← final.regs.lookup out, [], final.calls⟩

private theorem sourceRows_cons (ops : Operations width) (signed : Bool) (out : Nat)
    (fuel : Nat) (call : Invoke) (s : State) (dst : Nat) (operand : Operand ops.word)
    (rows : List (Row ops.word)) (result : Option (BitVec width.bits))
    (step : blockStep fuel call s (dst, operand.instr ops signed) = result.map (save s dst)) :
    sourceRows ops signed out fuel call ((dst, operand) :: rows) s =
      result.bind fun value => sourceRows ops signed out fuel call rows (save s dst value) := by
  rw [sourceRows, code, List.map_cons, evalSourceBlock, List.foldlM_cons]
  simp only [step]
  cases result <;> rfl

theorem rows_correspondence (width : WordWidth) (signed : Bool)
    (params : List String) (known : List Nat) (fuel : Nat) (call : Invoke) (s : State)
    (args : String → (operations width signed).word) (regs : Nat → (operations width signed).word)
    (out : Nat) (rows : List (Row (operations width signed).word))
    (available : defined params out known rows)
    (locals : ∀ key ∈ params, s.locals.lookup key = some ((operations width signed).value (args key)))
    (matched : Matches (operations width signed) known regs s) :
    let ops := operations width signed
    Represents (sourceRows ops signed out fuel call rows s) (runRows ops args out rows regs)
      (fun value => ⟨ops.value value, [], s.calls⟩) := by
  dsimp only
  let ops := operations width signed
  induction rows generalizing known s regs with
  | nil =>
    have last : sourceRows ops signed out fuel call [] s =
        some ⟨ops.value (regs out), [], s.calls⟩ := by
      simp [sourceRows, evalSourceBlock, code, matched out available, ops]
    rw [last]
    exact Represents.pure _ (regs out)
  | cons row rows ih =>
    obtain ⟨dst, operand⟩ := row
    obtain ⟨head, tail⟩ := available
    obtain ⟨result, step, related⟩ :=
      operand_step width signed params known fuel call s args regs dst operand head locals matched
    rw [sourceRows_cons ops signed out fuel call s dst operand rows result step, runRows]
    apply related.bind
    intro value
    exact ih (dst :: known) _ _ tail locals (save_matches ops dst value known regs s matched)

def signature (params : List String) : List (String × Access) :=
  params.map (fun key => (key, .inArg))

def functionBody (ops : Operations width) (signed : Bool) (name : String) (params : List String)
    (rows : List (Row ops.word)) (out : Nat) : Function :=
  ⟨name, signature params, [⟨[], code ops signed rows, .ret out⟩]⟩

private theorem argument_lookup (params : List String) (args : String → Value)
    (key : String) (member : key ∈ params) :
    (((signature params).map Prod.fst).zip (params.map args)).lookup key = some (args key) := by
  induction params with
  | nil => contradiction
  | cons first rest ih =>
    by_cases same : key = first
    · subst key
      simp [signature]
    · have prior : key ∈ rest := (List.mem_cons.mp member).resolve_left same
      simpa [signature, List.lookup_cons, beq_eq_false_iff_ne.mpr same] using ih prior

private theorem no_outputs (params : List String) :
    (signature params).filter (fun p => p.2 == .inoutArg) = [] := by
  induction params with
  | nil => rfl
  | cons first rest ih => exact ih

/-- Arbitrary one-block PlaceIR functions over one fixed machine type.
    The source-side premises specify the instruction shape and defined
    registers. The target chains the emitted arithmetic actions. The
    initial register assignment may be arbitrary because no read can
    observe an uninitialized register. -/
theorem function_correspondence (width : WordWidth) (signed : Bool) (program : Program)
    (name : String) (params : List String) (out : Nat)
    (rows : List (Row (operations width signed).word))
    (shape : program.lookup name =
      some (functionBody (operations width signed) signed name params rows out))
    (available : defined params out [] rows) (fuel : Nat)
    (args : String → (operations width signed).word)
    (regs : Nat → (operations width signed).word) :
    let ops := operations width signed
    Represents (invoke program (fuel + 1) name (params.map (fun key => ops.value (args key))))
      (runRows ops args out rows regs) (fun value => ⟨ops.value value, [], []⟩) := by
  dsimp only
  let ops := operations width signed
  let state : State :=
    ⟨((signature params).map Prod.fst).zip (params.map (fun key => ops.value (args key))), [], []⟩
  have locals : ∀ key ∈ params, state.locals.lookup key = some (ops.value (args key)) :=
    argument_lookup params (fun key => ops.value (args key))
  have matchesAll : Matches ops [] regs state := by
    intro reg present
    contradiction
  have enough : (signature params).length = params.length := List.length_map _
  simp only [invoke, invokeWith, invokeWithSemantics, shape, Option.bind_apply, Option.bind_some,
    functionBody, List.length_map, enough, beq_self_eq_true, guard, ↓reduceIte, pure, run_succ,
    runStep, List.getElem?_cons_zero, returnValues, no_outputs, List.mapM_nil, Option.bind_assoc]
  exact rows_correspondence width signed params [] (fuel + 1) _ state args regs out rows
    available locals matchesAll

theorem function_tree_iff (width : WordWidth) (signed : Bool) {program : Program}
    {names : List String} {tree : Vesper.Generator.Intake.J}
    (validated : Validation.checkedInput names tree = .ok program)
    (name : String) (params : List String) (out : Nat)
    (rows : List (Row (operations width signed).word))
    (shape : program.lookup name =
      some (functionBody (operations width signed) signed name params rows out))
    (available : defined params out [] rows) (fuel : Nat)
    (args : String → (operations width signed).word)
    (regs : Nat → (operations width signed).word) (outcome : Option Result) :
    let ops := operations width signed
    Represents outcome (runRows ops args out rows regs) (fun value => ⟨ops.value value, [], []⟩) ↔
      Vesper.ExtractorSoundness.invokeInput tree names (fuel + 1) name
        (params.map fun key => ops.value (args key)) = .ok outcome := by
  dsimp only
  rw [(function_correspondence width signed program name params out rows shape available
      fuel args regs).iff,
    Vesper.ExtractorSoundness.invocation_checked (Validation.input_decoded validated),
    Vesper.ExtractorSoundness.invocation_correspondence, Except.ok.injEq]

/-- At zero fuel even a successful addition has no PlaceIR result. -/
theorem exhausted_addition :
    invoke sourceProgram 0 "add_u8" [.word 0, .word 1] = none ∧
    Vesper.add_u8 (m := Except ArithOverflow) 0 1 = .ok 1 := ⟨rfl, rfl⟩

#print axioms function_tree_iff

private def mixNames := ["a", "b", "c", "d"]

private def mixRows : List (Row UInt8) :=
  [(0, .input "a"), (1, .input "b"), (2, .binary .add 0 1),
   (3, .input "c"), (4, .input "d"), (5, .binary .sub 3 4), (6, .binary .mul 2 5)]

private def mixArgs (a b c d : UInt8) (key : String) : UInt8 :=
  if key == "a" then a else if key == "b" then b else if key == "c" then c else d

private theorem mix_shape :
    sourceProgram.lookup "checked_mix_u8" =
      some (functionBody (operations .bits8 false) false "checked_mix_u8" mixNames mixRows 6) := rfl

private theorem mix_defined : defined mixNames 6 [] mixRows := by
  simp [mixRows, defined, Operand.available, mixNames]

/-- The composite expression has its own emitted body. Compare it to
    the sequence of primitive actions, including both early failures
    and the final multiplication guard. -/
private theorem mix_target {m : Type → Type} [Monad m] [LawfulMonad m]
    [Vesper.Effect_Fail Vesper.ArithOverflow m] (a b c d : UInt8) :
    runRows (operations .bits8 false) (mixArgs a b c d) 6 mixRows (fun _ => (0 : UInt8)) m =
      Vesper.checked_mix_u8 (m := m) a b c d := by
  simp [mixRows, runRows, Operand.target, Operations.action, operations, mixArgs, assign,
    Vesper.add_u8, Vesper.sub_u8, Vesper.mul_u8, Vesper.checked_mix_u8]
  by_cases first : 255 < a.toNat + b.toNat
  · simp only [first, ↓reduceIte, bind_assoc]
    apply congrArg (Bind.bind (Vesper.Effect_Fail.raise Vesper.ArithOverflow.mk : m Empty))
    funext impossible
    cases impossible
  simp only [first, ↓reduceIte, pure_bind]
  by_cases second : c < d
  · simp only [second, ↓reduceIte, bind_assoc]
    apply congrArg (Bind.bind (Vesper.Effect_Fail.raise Vesper.ArithOverflow.mk : m Empty))
    funext impossible
    cases impossible
  simp [second]

def toResult (value : UInt8) : Result := ⟨.word (encode value.toBitVec), [], []⟩

def mixInputs (a b c d : UInt8) : List Value :=
  [a, b, c, d].map (fun x => .word (encode x.toBitVec))

theorem mix_correspondence (a b c d : UInt8) :
    Represents (invoke sourceProgram 1 "checked_mix_u8" (mixInputs a b c d))
      (fun m _ _ => Vesper.checked_mix_u8 (m := m) a b c d) toResult := by
  intro m _ _ _ γ k
  dsimp only
  rw [← mix_target (m := m)]
  exact function_correspondence .bits8 false sourceProgram "checked_mix_u8" mixNames 6 mixRows
    mix_shape mix_defined 0 (mixArgs a b c d) (fun _ => (0 : UInt8)) m γ k

theorem mix_tree_iff (a b c d : UInt8) (outcome : Option Result) :
    Represents outcome (fun m _ _ => Vesper.checked_mix_u8 (m := m) a b c d) toResult ↔
      Vesper.ExtractorSoundness.invokeInput sourceTree sourceNames 1 "checked_mix_u8"
        (mixInputs a b c d) = .ok outcome := by
  rw [(mix_correspondence a b c d).iff,
    Vesper.ExtractorSoundness.invocation_checked (Validation.input_decoded sourceProgram_validated),
    Vesper.ExtractorSoundness.invocation_correspondence, Except.ok.injEq]

#print axioms mix_tree_iff

end Checked

end VesperProofs.WordArithmetic
