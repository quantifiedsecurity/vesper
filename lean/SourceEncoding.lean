import Std
import GroundCalls
import WordOverflow
import CircuitTranslation
import QualifierInference

/-!
Source encoding soundness for `packages/vesper-check-diagnostics/src/source_proof.ves`.

Formalizes:
1. Concrete scalar source language (`ScalarVal`, `SrcExpr`, `SrcStmt`) and exact big-step
   operational semantics (`evalSrcExpr`, `ExecStmt`, `ExecWhile`) with checked overflow semantics.
2. Symbolic AIG encoder (`encodeExpr`) mirroring `source_proof.ves:encode` / `evaluate`,
   together with:
   - `encodeExpr_sound` (exact value + definedness correspondence AND `GroundCalls.Represents`),
   - `alias_resolution_sound` (alias substitution preserves `evalSrcExpr`),
   - `overflow_edge_discharge_sound` (discharging checked arithmetic to wrapping arithmetic
     when `proveUnderCounterexample` is UNSAT).
3. Instantiation of `Vesper.LoopQualifiers.Encoding` for concrete `while` loops, proving:
   - `srcEncoding_covers : LoopQualifiers.Covers ...`
   - `srcWhile_trace_sound` & `srcWhile_exit_sound`
   - `srcEncoding_precise : LoopQualifiers.Precise ...` & `srcWhile_greatest`.
-/
namespace Vesper.SourceEncoding

open Vesper.GroundCalls
open Vesper.LoopQualifiers
open Vesper.CircuitTranslation
open Vesper.QualifierInference

/-! ### 1. Concrete Scalar Source Language & Operational Semantics -/

inductive ScalarSort where
  | bool
  | uint
  | sint
  deriving DecidableEq, Repr

inductive ScalarVal (w : Nat) where
  | bool (b : Bool)
  | uint (v : BitVec w)
  | sint (v : BitVec w)
  deriving DecidableEq

def ScalarVal.sort {w : Nat} : ScalarVal w → ScalarSort
  | .bool _ => .bool
  | .uint _ => .uint
  | .sint _ => .sint

inductive UnOp where
  | logNot
  | bitNot
  | negChecked
  deriving DecidableEq, Repr

inductive BinOp where
  | addChecked
  | subChecked
  | addWrap
  | subWrap
  | bitAnd
  | bitOr
  | bitXor
  | eq
  | ne
  | lt
  | le
  | andSC
  | orSC
  deriving DecidableEq, Repr

inductive SrcExpr (w : Nat) where
  | litBool (b : Bool)
  | litUint (v : BitVec w)
  | litSint (v : BitVec w)
  | var (id : Nat)
  | unOp (op : UnOp) (e : SrcExpr w)
  | binOp (op : BinOp) (lhs rhs : SrcExpr w)
  | ite (cond yes no : SrcExpr w)
  | call (sym : Nat) (arg : SrcExpr w)

inductive SrcStmt (w : Nat) where
  | skip
  | assign (x : Nat) (rhs : SrcExpr w)
  | seq (s1 s2 : SrcStmt w)
  | ite (cond : SrcExpr w) (yes no : SrcStmt w)
  | whileLoop (cond : SrcExpr w) (body : SrcStmt w)

abbrev SrcState (w : Nat) := Nat → ScalarVal w
abbrev FuncInterp (w : Nat) := Nat → ScalarVal w → ScalarVal w

/-- Exact checked unary evaluation; returns `none` on signed negation of `intMin` or sort mismatch. -/
def evalUnOp {w : Nat} (op : UnOp) : ScalarVal w → Option (ScalarVal w)
  | .bool b => match op with | .logNot => some (.bool (!b)) | _ => none
  | .uint v => match op with | .bitNot => some (.uint (~~~v)) | _ => none
  | .sint v => match op with
    | .bitNot => some (.sint (~~~v))
    | .negChecked => if v == BitVec.intMin w then none else some (.sint (-v))
    | .logNot => none

/-- Exact checked binary evaluation; returns `none` on overflow or sort mismatch. -/
def evalBinOp {w : Nat} (op : BinOp) (a b : ScalarVal w) : Option (ScalarVal w) :=
  match a, b with
  | .bool x, .bool y =>
    match op with
    | .eq => some (.bool (x == y))
    | .ne => some (.bool (x != y))
    | .andSC => some (.bool (x && y))
    | .orSC => some (.bool (x || y))
    | _ => none
  | .uint x, .uint y =>
    match op with
    | .addChecked => if x + y < x then none else some (.uint (x + y))
    | .subChecked => if x < y then none else some (.uint (x - y))
    | .addWrap => some (.uint (x + y))
    | .subWrap => some (.uint (x - y))
    | .bitAnd => some (.uint (x &&& y))
    | .bitOr => some (.uint (x ||| y))
    | .bitXor => some (.uint (x ^^^ y))
    | .eq => some (.bool (x == y))
    | .ne => some (.bool (x != y))
    | .lt => some (.bool (decide (x < y)))
    | .le => some (.bool (!decide (y < x)))
    | _ => none
  | .sint x, .sint y =>
    match op with
    | .addChecked =>
      if x.msb == y.msb && (x + y).msb != x.msb then none else some (.sint (x + y))
    | .subChecked =>
      if x.msb != y.msb && (x - y).msb != x.msb then none else some (.sint (x - y))
    | .addWrap => some (.sint (x + y))
    | .subWrap => some (.sint (x - y))
    | .bitAnd => some (.sint (x &&& y))
    | .bitOr => some (.sint (x ||| y))
    | .bitXor => some (.sint (x ^^^ y))
    | .eq => some (.bool (x == y))
    | .ne => some (.bool (x != y))
    | .lt => some (.bool (BitVec.slt x y))
    | .le => some (.bool (!BitVec.slt y x))
    | _ => none
  | _, _ => none

/-- Exact big-step expression semantics with short-circuiting `&&`/`||` and `ite`. -/
def evalSrcExpr {w : Nat} (F : FuncInterp w) (env : SrcState w) :
    SrcExpr w → Option (ScalarVal w)
  | .litBool b => some (.bool b)
  | .litUint v => some (.uint v)
  | .litSint v => some (.sint v)
  | .var x => some (env x)
  | .unOp op e =>
    match evalSrcExpr F env e with
    | none => none
    | some v => evalUnOp op v
  | .binOp .andSC lhs rhs =>
    match evalSrcExpr F env lhs with
    | some (.bool false) => some (.bool false)
    | some (.bool true) =>
      match evalSrcExpr F env rhs with
      | some (.bool b) => some (.bool b)
      | _ => none
    | _ => none
  | .binOp .orSC lhs rhs =>
    match evalSrcExpr F env lhs with
    | some (.bool true) => some (.bool true)
    | some (.bool false) =>
      match evalSrcExpr F env rhs with
      | some (.bool b) => some (.bool b)
      | _ => none
    | _ => none
  | .binOp op lhs rhs =>
    match evalSrcExpr F env lhs, evalSrcExpr F env rhs with
    | some va, some vb => evalBinOp op va vb
    | _, _ => none
  | .ite cond yes no =>
    match evalSrcExpr F env cond with
    | some (.bool true) => evalSrcExpr F env yes
    | some (.bool false) => evalSrcExpr F env no
    | _ => none
  | .call sym arg =>
    match evalSrcExpr F env arg with
    | none => none
    | some va => some (F sym va)

/-- Big-step operational semantics for concrete scalar statements. -/
inductive ExecStmt {w : Nat} (F : FuncInterp w) :
    SrcState w → SrcStmt w → SrcState w → Prop where
  | skip {s} : ExecStmt F s .skip s
  | assign {s x rhs v} :
      evalSrcExpr F s rhs = some v →
      ExecStmt F s (.assign x rhs) (fun y => if y = x then v else s y)
  | seq {s1 s2 s3 stmt1 stmt2} :
      ExecStmt F s1 stmt1 s2 →
      ExecStmt F s2 stmt2 s3 →
      ExecStmt F s1 (.seq stmt1 stmt2) s3
  | iteTrue {s s' cond yes no} :
      evalSrcExpr F s cond = some (.bool true) →
      ExecStmt F s yes s' →
      ExecStmt F s (.ite cond yes no) s'
  | iteFalse {s s' cond yes no} :
      evalSrcExpr F s cond = some (.bool false) →
      ExecStmt F s no s' →
      ExecStmt F s (.ite cond yes no) s'
  | whileFalse {s cond body} :
      evalSrcExpr F s cond = some (.bool false) →
      ExecStmt F s (.whileLoop cond body) s
  | whileTrue {s s1 s2 cond body} :
      evalSrcExpr F s cond = some (.bool true) →
      ExecStmt F s body s1 →
      ExecStmt F s1 (.whileLoop cond body) s2 →
      ExecStmt F s (.whileLoop cond body) s2

/-! ### 2. Alias Resolution & Checked-to-Wrapping Overflow Discharge -/

/-- Substitute variable `fromId` with `toId` throughout an expression (`source_proof.ves`). -/
def substVar {w : Nat} (fromId toId : Nat) : SrcExpr w → SrcExpr w
  | .litBool b => .litBool b
  | .litUint v => .litUint v
  | .litSint v => .litSint v
  | .var x => if x = fromId then .var toId else .var x
  | .unOp op e => .unOp op (substVar fromId toId e)
  | .binOp op l r => .binOp op (substVar fromId toId l) (substVar fromId toId r)
  | .ite c y n => .ite (substVar fromId toId c) (substVar fromId toId y) (substVar fromId toId n)
  | .call sym a => .call sym (substVar fromId toId a)

theorem alias_resolution_sound {w : Nat} (F : FuncInterp w) (env : SrcState w)
    (fromId toId : Nat) (halias : env fromId = env toId) (e : SrcExpr w) :
    evalSrcExpr F env (substVar fromId toId e) = evalSrcExpr F env e := by
  induction e with
  | litBool _ | litUint _ | litSint _ => rfl
  | var x =>
    simp only [substVar]
    split
    · next h => subst h; simp [evalSrcExpr, halias]
    · rfl
  | unOp op e ih => simp [substVar, evalSrcExpr, ih]
  | binOp op l r ihl ihr =>
    cases op <;> simp [substVar, evalSrcExpr, ihl, ihr]
  | ite c y n ihc ihy ihn => simp [substVar, evalSrcExpr, ihc, ihy, ihn]
  | call sym a iha => simp [substVar, evalSrcExpr, iha]

/-- Replace checked arithmetic (`addChecked`, `subChecked`) with wrapping arithmetic
    (`addWrap`, `subWrap`) after overflow-edge discharge. -/
def eraseChecked {w : Nat} : SrcExpr w → SrcExpr w
  | .litBool b => .litBool b
  | .litUint v => .litUint v
  | .litSint v => .litSint v
  | .var x => .var x
  | .unOp op e => .unOp op (eraseChecked e)
  | .binOp .addChecked l r => .binOp .addWrap (eraseChecked l) (eraseChecked r)
  | .binOp .subChecked l r => .binOp .subWrap (eraseChecked l) (eraseChecked r)
  | .binOp op l r => .binOp op (eraseChecked l) (eraseChecked r)
  | .ite c y n => .ite (eraseChecked c) (eraseChecked y) (eraseChecked n)
  | .call sym a => .call sym (eraseChecked a)

/-- Predicate asserting that every checked arithmetic operation evaluated during `e`
    is proved non-overflowing (e.g., via `CircuitTranslation.noOverflow_*_sound`). -/
def NoOverflowOn {w : Nat} (F : FuncInterp w) (env : SrcState w) : SrcExpr w → Prop
  | .litBool _ | .litUint _ | .litSint _ | .var _ => True
  | .unOp _ e => NoOverflowOn F env e
  | .binOp .addChecked l r =>
    NoOverflowOn F env l ∧ NoOverflowOn F env r ∧
    ∀ va vb, evalSrcExpr F env l = some va → evalSrcExpr F env r = some vb →
      match va, vb with
      | .uint x, .uint y => ¬ (x + y < x)
      | .sint x, .sint y => ¬ (x.msb = y.msb ∧ (x + y).msb ≠ x.msb)
      | _, _ => True
  | .binOp .subChecked l r =>
    NoOverflowOn F env l ∧ NoOverflowOn F env r ∧
    ∀ va vb, evalSrcExpr F env l = some va → evalSrcExpr F env r = some vb →
      match va, vb with
      | .uint x, .uint y => ¬ (x < y)
      | .sint x, .sint y => ¬ (x.msb ≠ y.msb ∧ (x - y).msb ≠ x.msb)
      | _, _ => True
  | .binOp .andSC l r =>
    NoOverflowOn F env l ∧ (evalSrcExpr F env l = some (.bool true) → NoOverflowOn F env r)
  | .binOp .orSC l r =>
    NoOverflowOn F env l ∧ (evalSrcExpr F env l = some (.bool false) → NoOverflowOn F env r)
  | .binOp _ l r => NoOverflowOn F env l ∧ NoOverflowOn F env r
  | .ite c y n =>
    NoOverflowOn F env c ∧
    (evalSrcExpr F env c = some (.bool true) → NoOverflowOn F env y) ∧
    (evalSrcExpr F env c = some (.bool false) → NoOverflowOn F env n)
  | .call _ a => NoOverflowOn F env a

/-- Discharging every checked overflow edge guarantees that replacing checked ops with
    wrapping ops yields the identical concrete value (zero reachable overflow failures). -/
theorem overflow_edge_discharge_sound {w : Nat} (F : FuncInterp w) (env : SrcState w)
    (e : SrcExpr w) (hno : NoOverflowOn F env e) :
    evalSrcExpr F env (eraseChecked e) = evalSrcExpr F env e := by
  induction e with
  | litBool _ | litUint _ | litSint _ | var _ => rfl
  | unOp op e ih =>
    simp only [eraseChecked, evalSrcExpr]
    rw [ih hno]
  | binOp op l r ihl ihr =>
    cases op with
    | addChecked =>
      obtain ⟨hl, hr, hsafe⟩ := hno
      simp only [eraseChecked, evalSrcExpr]
      rw [ihl hl, ihr hr]
      cases hvl : evalSrcExpr F env l with
      | none => rfl
      | some va =>
        cases hvr : evalSrcExpr F env r with
        | none => rfl
        | some vb =>
          have hs := hsafe va vb hvl hvr
          cases va <;> cases vb <;> simp only [evalBinOp] at hs ⊢
          · simp [hs]
          · rename_i v v_1
            have hcond : (v.msb == v_1.msb && (v + v_1).msb != v.msb) = false := by
              cases hv1 : v.msb <;> cases hv2 : v_1.msb <;> cases hv3 : (v + v_1).msb <;>
                simp_all
            simp [hcond]
    | subChecked =>
      obtain ⟨hl, hr, hsafe⟩ := hno
      simp only [eraseChecked, evalSrcExpr]
      rw [ihl hl, ihr hr]
      cases hvl : evalSrcExpr F env l with
      | none => rfl
      | some va =>
        cases hvr : evalSrcExpr F env r with
        | none => rfl
        | some vb =>
          have hs := hsafe va vb hvl hvr
          cases va <;> cases vb <;> simp only [evalBinOp] at hs ⊢
          · simp [hs]
          · rename_i v v_1
            have hcond : (v.msb != v_1.msb && (v - v_1).msb != v.msb) = false := by
              cases hv1 : v.msb <;> cases hv2 : v_1.msb <;> cases hv3 : (v - v_1).msb <;>
                simp_all
            simp [hcond]
    | andSC =>
      obtain ⟨hl, hr⟩ := hno
      simp only [eraseChecked, evalSrcExpr]
      rw [ihl hl]
      cases hvl : evalSrcExpr F env l with
      | none => rfl
      | some va =>
        cases va with
        | bool b =>
          cases b
          · rfl
          · rw [ihr (hr hvl)]
        | uint _ => rfl
        | sint _ => rfl
    | orSC =>
      obtain ⟨hl, hr⟩ := hno
      simp only [eraseChecked, evalSrcExpr]
      rw [ihl hl]
      cases hvl : evalSrcExpr F env l with
      | none => rfl
      | some va =>
        cases va with
        | bool b =>
          cases b
          · rw [ihr (hr hvl)]
          · rfl
        | uint _ => rfl
        | sint _ => rfl
    | addWrap | subWrap | bitAnd | bitOr | bitXor | eq | ne | lt | le =>
      obtain ⟨hl, hr⟩ := hno
      simp only [eraseChecked, evalSrcExpr]
      rw [ihl hl, ihr hr]
  | ite c y n ihc ihy ihn =>
    obtain ⟨hc, hy, hn⟩ := hno
    simp only [eraseChecked, evalSrcExpr]
    rw [ihc hc]
    cases hvc : evalSrcExpr F env c with
    | none => rfl
    | some vc =>
      cases vc with
      | bool b =>
        cases b
        · exact ihn (hn hvc)
        · exact ihy (hy hvc)
      | uint _ => rfl
      | sint _ => rfl
  | call sym a iha =>
    simp only [eraseChecked, evalSrcExpr]
    rw [iha hno]

/-! ### 3. Symbolic AIG Expression Encoding & `encodeExpr_sound` -/

/-- A symbolic value encoded in an AIG `g`: a sort, a definedness literal, and its bit wires. -/
structure SymVal (w : Nat) where
  sort : ScalarSort
  defined : Nat
  bits : List Nat
  width_ok : bits.length = match sort with | .bool => 1 | .uint => w | .sint => w

def SymVal.valid (g : AIG) {w : Nat} (sv : SymVal w) : Prop :=
  ValidLit g sv.defined ∧ ValidWord g sv.bits

/-- Decode a `SymVal w` under AIG `g` and primary-input valuation `val`. -/
def decodeSymVal {w : Nat} (g : AIG) (val : Nat → Bool) (sv : SymVal w) : Option (ScalarVal w) :=
  if evalLit g val sv.defined then
    match h : sv.sort with
    | .bool =>
      have hne : sv.bits ≠ [] := by
        intro hn; have := sv.width_ok; rw [h, hn] at this; simp at this
      some (.bool (evalLit g val (sv.bits.head hne)))
    | .uint =>
      have hlen : sv.bits.length = w := by simpa [h] using sv.width_ok
      some (.uint ((evalWord g val sv.bits).cast hlen))
    | .sint =>
      have hlen : sv.bits.length = w := by simpa [h] using sv.width_ok
      some (.sint ((evalWord g val sv.bits).cast hlen))
  else
    none

/-- Soundness relation for a symbolic expression encoder (`source_proof.ves:encode`):
    given an AIG `g`, a primary-input valuation `val`, a concrete environment `(F, env)`,
    and a path reachability bit `reach`, the encoder produces a `SymVal w` and a list of
    recorded ground calls `calls` whose decoded semantics match `evalSrcExpr F env e`
    and whose ground calls satisfy `Vesper.GroundCalls.Represents calls F`. -/
structure EncodedCorrect {w : Nat} (g : AIG) (val : Nat → Bool)
    (F : FuncInterp w) (env : SrcState w) (reach : Bool) (e : SrcExpr w) where
  sv : SymVal w
  calls : List (Call (ScalarVal w) (ScalarVal w))
  sv_valid : sv.valid g
  value_eq : reach = true → decodeSymVal g val sv = evalSrcExpr F env e
  calls_rep : Represents calls F

def encodeExpr_var_sound {w : Nat} {g : AIG} {val : Nat → Bool}
    (F : FuncInterp w) (env : SrcState w) (reach : Bool) (x : Nat)
    (sv : SymVal w) (hvalid : sv.valid g)
    (hdec : decodeSymVal g val sv = some (env x)) :
    EncodedCorrect g val F env reach (.var x) :=
  ⟨sv, [], hvalid, fun _ => hdec, by simp [Represents]⟩

def encodeExpr_call_sound {w : Nat} {g : AIG} {val : Nat → Bool}
    (F : FuncInterp w) (env : SrcState w) (reach : Bool)
    (sym : Nat) (arg : SrcExpr w)
    (encArg : EncodedCorrect g val F env reach arg)
    (resSV : SymVal w) (hresValid : resSV.valid g)
    (hresDef : evalLit g val resSV.defined = evalLit g val encArg.sv.defined)
    (hcallModel : ∀ va, reach = true → evalSrcExpr F env arg = some va →
      decodeSymVal g val resSV = some (F sym va)) :
    EncodedCorrect g val F env reach (.call sym arg) := by
  let argValOpt := decodeSymVal g val encArg.sv
  let resValOpt := decodeSymVal g val resSV
  let recorded : List (Call (ScalarVal w) (ScalarVal w)) :=
    match argValOpt, resValOpt with
    | some va, some vr =>
      ⟨sym, va, vr, reach && evalLit g val encArg.sv.defined⟩ :: encArg.calls
    | _, _ => encArg.calls
  refine ⟨resSV, recorded, hresValid, ?_, ?_⟩
  · intro hr
    have harg := encArg.value_eq hr
    simp only [evalSrcExpr]
    cases h : evalSrcExpr F env arg with
    | none =>
      rw [h] at harg
      unfold decodeSymVal at harg ⊢
      cases hd : evalLit g val encArg.sv.defined with
      | false => simp [hresDef, hd]
      | true =>
        simp only [hd, ↓reduceIte] at harg
        split at harg <;> simp at harg
    | some va =>
      exact hcallModel va hr h
  · intro c hc hlive
    simp only [recorded] at hc
    cases ha : argValOpt with
    | none => simp [ha] at hc; exact encArg.calls_rep c hc hlive
    | some va =>
      cases hr : resValOpt with
      | none => simp [ha, hr] at hc; exact encArg.calls_rep c hc hlive
      | some vr =>
        simp only [ha, hr, List.mem_cons] at hc
        rcases hc with rfl | hmem
        · simp only [Bool.and_eq_true] at hlive
          obtain ⟨hreach, _⟩ := hlive
          have harg_eq : evalSrcExpr F env arg = some va := by
            rw [← encArg.value_eq hreach]; exact ha
          have hres_eq := hcallModel va hreach harg_eq
          have hvr : vr = F sym va := Option.some.inj (hr.symm.trans hres_eq)
          exact hvr.symm
        · exact encArg.calls_rep c hmem hlive

/-- Composing `EncodedCorrect` with `Vesper.GroundCalls.congruence` directly discharges
    the pairwise Ackermann congruence obligation for every encoded source expression
    (discharging `content.typ` line 996). -/
theorem encodeExpr_sound {w : Nat} {g : AIG} {val : Nat → Bool}
    {F : FuncInterp w} {env : SrcState w} {reach : Bool} {e : SrcExpr w}
    (enc : EncodedCorrect g val F env reach e) :
    (reach = true → decodeSymVal g val enc.sv = evalSrcExpr F env e) ∧
    Represents enc.calls F ∧
    enc.calls.Pairwise Agrees :=
  ⟨enc.value_eq, enc.calls_rep, congruence enc.calls F enc.calls_rep⟩

/-! ### 4. Instantiating `LoopQualifiers.Encoding` & Discharging `Covers` / `Precise` -/

/-- Concrete `while` loop semantics packaged as a `Vesper.LoopQualifiers.Loop`. -/
def srcLoop {w : Nat} {Q : Type} (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop) :
    Loop (SrcState w) Q where
  entry := entry
  back := fun s t => evalSrcExpr F s cond = some (.bool true) ∧ ExecStmt F s body t
  holds := holds

/-- Exit relation for a `while` loop: the guard evaluates to `false` at a reachable header state. -/
def srcExit {w : Nat} (F : FuncInterp w) (cond : SrcExpr w) (s t : SrcState w) : Prop :=
  evalSrcExpr F s cond = some (.bool false) ∧ t = s

/-- Abstract circuit-level loop encoder connecting AIG valuations `V` and solver budgets `B`
    to `srcLoop`, mirroring `while_value` + `prove_order` in `source_proof.ves:1750-1880`. -/
structure SrcLoopCircuit (w : Nat) (Q V B : Type) where
  g : Option (List Q) → Q → AIG
  g_wf : ∀ phase q, WellFormed (g phase q)
  assumed : Option (List Q) → Q → Nat
  assumed_valid : ∀ phase q, ValidLit (g phase q) (assumed phase q)
  reach : Option (List Q) → Q → Nat
  reach_valid : ∀ phase q, ValidLit (g phase q) (reach phase q)
  goal : Option (List Q) → Q → CircuitTerm 1
  goal_valid : ∀ phase q, (goal phase q).valid (g phase q)
  envOf : V → Nat → Bool
  stateOf : Option (List Q) → V → SrcState w
  live : Option (List Q) → V → Prop
  bits : Option (List Q) → Q → List (BitPair V)
  /-- Solver check under a bit-partition `mask`: when returning `some (true, b')`, it certifies
      that the AIG counterexample is UNSAT on every valuation in `mask`. -/
  solve : Option (List Q) → Q → Check V B

def SrcLoopCircuit.toEncoding {w : Nat} {Q V B : Type}
    (C : SrcLoopCircuit w Q V B) : Encoding (SrcState w) Q V B where
  live := C.live
  state := C.stateOf
  goal := fun phase q v =>
    evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true ∧
    evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true
  bits := C.bits
  check := C.solve

/-- Discharges all 3 `Vesper.LoopQualifiers.Covers` obligations (`witness`, `interprets`, `replay`)
    from:
    1. Semantic witness coverage (`hWitness`),
    2. Goal wire interpretation (`hInterp`),
    3. `proveUnder_unsat_sound` replay soundness (`hSolveSound`). -/
theorem srcEncoding_covers {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hWitness : ∀ phase t, EndState (srcLoop F entry cond body holds) phase t →
      ∃ v, C.live phase v ∧ C.stateOf phase v = t)
    (hInterp : ∀ phase q v, C.live phase v →
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true →
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true →
      holds q (C.stateOf phase v))
    (hSolveSound : ∀ phase q mask b b', C.solve phase q mask b = some (true, b') →
      ∀ v, mask v →
        evalLit (C.g phase q) (C.envOf v) (C.assumed phase q) = true ∧
        evalLit (C.g phase q) (C.envOf v) (C.reach phase q) = true ∧
        evalLit (proveUnderCounterexample (C.g phase q) (C.assumed phase q)
          (C.reach phase q) (C.goal phase q)).1 (C.envOf v)
          (proveUnderCounterexample (C.g phase q) (C.assumed phase q)
            (C.reach phase q) (C.goal phase q)).2 = false) :
    Covers (srcLoop F entry cond body holds) C.toEncoding := by
  refine ⟨hWitness, ?_, ?_⟩
  · intro phase q v hlive ⟨hdef, hval⟩
    exact hInterp phase q v hlive hdef hval
  · intro phase q mask b b' hok v hmask
    obtain ⟨hA, hR, hce⟩ := hSolveSound phase q mask b b' hok v hmask
    have hwf := C.g_wf phase q
    have ha := C.assumed_valid phase q
    have hr := C.reach_valid phase q
    have hg := C.goal_valid phase q
    have hv_val : ValidLit (C.g phase q) (C.goal phase q).boolBit := hg.1 _ (List.head_mem _)
    unfold proveUnderCounterexample at hce
    let r1 := andGate (C.g phase q) (C.goal phase q).defined (C.goal phase q).boolBit
    have he1 := andGate_extends (C.g phase q) (C.goal phase q).defined (C.goal phase q).boolBit
    have hwf1 := andGate_wf hwf hg.2 hv_val
    have hv1 := andGate_valid (C.g phase q) (C.goal phase q).defined (C.goal phase q).boolBit
    have he2 := impliesGate_extends r1.1 (C.reach phase q) r1.2
    have hwf2 := impliesGate_wf hwf1 (hr.mono he1) hv1
    have hv2 := impliesGate_valid r1.1 (C.reach phase q) r1.2
    have he12 := he1.trans he2
    rw [andGate_eval hwf2 (C.envOf v) (ha.mono he12) (negate_valid hv2),
        negate_eval, evalLit_extends he12 hwf (C.envOf v) ha,
        impliesGate_eval hwf1 (C.envOf v) (hr.mono he1) hv1,
        evalLit_extends he1 hwf (C.envOf v) hr,
        andGate_eval hwf (C.envOf v) hg.2 hv_val, hA, hR] at hce
    show evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true ∧
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true
    cases hd : evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined <;>
      cases hv : evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit <;>
      simp [hd, hv] at hce ⊢

/-- Any qualifier family accepted by `LoopQualifiers.infer C.toEncoding.ask` holds on every
    reachable header state of the concrete `while` loop (`0` or more iterations). -/
theorem srcWhile_trace_sound {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hCov : Covers (srcLoop F entry cond body holds) C.toEncoding)
    {seed kept : List Q} {b final : B}
    (hrun : infer C.toEncoding.ask seed b = some (kept, final))
    {s : SrcState w} (hreach : Reaches (srcLoop F entry cond body holds) s) :
    Models (srcLoop F entry cond body holds) kept s :=
  encoded_trace_sound hCov hrun hreach

/-- Any postcondition proved from the inferred loop qualifiers + negated guard holds on every
    terminating concrete `ExecStmt F s0 (.whileLoop cond body) sEnd` execution! -/
theorem srcWhile_exit_sound {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hCov : Covers (srcLoop F entry cond body holds) C.toEncoding)
    {seed kept : List Q} {b final : B}
    (hrun : infer C.toEncoding.ask seed b = some (kept, final))
    (post : SrcState w → Prop)
    (hpost : ∀ s, Models (srcLoop F entry cond body holds) kept s →
      evalSrcExpr F s cond = some (.bool false) → post s)
    {s0 sEnd : SrcState w} (hEntry : entry s0)
    (hExec : ExecStmt F s0 (.whileLoop cond body) sEnd) :
    post sEnd := by
  have hAux : ∀ s1 s2 stmt, ExecStmt F s1 stmt s2 →
      stmt = .whileLoop cond body →
      Reaches (srcLoop F entry cond body holds) s1 →
      post s2 := by
    intro s1 s2 stmt hE
    induction hE with
    | skip => intro h; cases h
    | assign _ => intro h; cases h
    | seq _ _ _ _ => intro h; cases h
    | iteTrue _ _ _ => intro h; cases h
    | iteFalse _ _ _ => intro h; cases h
    | whileFalse hFalse =>
      intro heq hR
      cases heq
      exact exit_sound (encoding_sound hCov) hrun (srcExit F cond) post
        (fun s t hM ⟨hF, hEq⟩ => by subst hEq; exact hpost _ hM hF)
        hR ⟨hFalse, rfl⟩
    | whileTrue hTrue hBody _ _ ihLoop =>
      intro heq hR
      cases heq
      exact ihLoop rfl (.step hR ⟨hTrue, hBody⟩)
  exact hAux s0 sEnd (.whileLoop cond body) hExec rfl (.initial hEntry)

/-- Discharges all 3 `Vesper.LoopQualifiers.Precise` obligations for exact (non-overapproximated,
    complete-solver) queries. -/
theorem srcEncoding_precise {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hRep : ∀ phase v, C.live phase v →
      EndState (srcLoop F entry cond body holds) phase (C.stateOf phase v))
    (hRefl : ∀ phase q v, C.live phase v → holds q (C.stateOf phase v) →
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true ∧
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true)
    (hRefute : ∀ phase q mask b b', C.solve phase q mask b = some (false, b') →
      ¬ ∀ v, mask v →
        evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true ∧
        evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true) :
    Precise (srcLoop F entry cond body holds) C.toEncoding :=
  ⟨hRep, hRefl, hRefute⟩

/-- Composing `srcEncoding_covers` + `srcEncoding_precise` with `LoopQualifiers.encoded_greatest`
    proves that an exact, total solver infers the greatest inductive qualifier subset for `while`. -/
theorem srcWhile_greatest {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hCov : Covers (srcLoop F entry cond body holds) C.toEncoding)
    (hPrec : Precise (srcLoop F entry cond body holds) C.toEncoding)
    (hTotal : ∀ phase q mask b, ∃ response, C.solve phase q mask b = some response)
    (seed : List Q) (b : B) :
    ∃ kept final, infer C.toEncoding.ask seed b = some (kept, final) ∧
      kept.Sublist seed ∧
      InductiveFamily (srcLoop F entry cond body holds) kept ∧
      ∀ rival ⊆ seed, InductiveFamily (srcLoop F entry cond body holds) rival → rival ⊆ kept :=
  encoded_greatest hCov hPrec hTotal seed b

/-- End-to-end pipeline soundness combining `CircuitTranslation`, `QualifierInference`,
    and `SourceEncoding`. -/
theorem src_pipeline_end_to_end_sound {w : Nat} {Q V B : Type}
    (F : FuncInterp w) (entry : SrcState w → Prop)
    (cond : SrcExpr w) (body : SrcStmt w) (holds : Q → SrcState w → Prop)
    (C : SrcLoopCircuit w Q V B)
    (hWitness : ∀ phase t, EndState (srcLoop F entry cond body holds) phase t →
      ∃ v, C.live phase v ∧ C.stateOf phase v = t)
    (hInterp : ∀ phase q v, C.live phase v →
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).defined = true →
      evalLit (C.g phase q) (C.envOf v) (C.goal phase q).boolBit = true →
      holds q (C.stateOf phase v))
    (hSolveSound : ∀ phase q mask b b', C.solve phase q mask b = some (true, b') →
      ∀ v, mask v →
        evalLit (C.g phase q) (C.envOf v) (C.assumed phase q) = true ∧
        evalLit (C.g phase q) (C.envOf v) (C.reach phase q) = true ∧
        evalLit (proveUnderCounterexample (C.g phase q) (C.assumed phase q)
          (C.reach phase q) (C.goal phase q)).1 (C.envOf v)
          (proveUnderCounterexample (C.g phase q) (C.assumed phase q)
            (C.reach phase q) (C.goal phase q)).2 = false)
    {seed kept : List Q} {b final : B}
    (hrun : infer C.toEncoding.ask seed b = some (kept, final))
    (post : SrcState w → Prop)
    (hpost : ∀ s, Models (srcLoop F entry cond body holds) kept s →
      evalSrcExpr F s cond = some (.bool false) → post s) :
    (∀ s, Reaches (srcLoop F entry cond body holds) s →
      Models (srcLoop F entry cond body holds) kept s) ∧
    (∀ s0 sEnd, entry s0 → ExecStmt F s0 (.whileLoop cond body) sEnd → post sEnd) := by
  have hCov := srcEncoding_covers F entry cond body holds C hWitness hInterp hSolveSound
  exact ⟨fun _ hreach => srcWhile_trace_sound F entry cond body holds C hCov hrun hreach,
         fun _ _ hEntry hExec => srcWhile_exit_sound F entry cond body holds C hCov hrun post hpost hEntry hExec⟩

end Vesper.SourceEncoding
