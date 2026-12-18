namespace Vesper.ModalCorrespondence
open TableEquations

abbrev SliceExpr := UInt32 → ExprNode
abbrev SliceNumber := UInt32 → Option UInt64
abbrev SliceRange := ExprNode → Option ExprNode
abbrev SliceResume := Option UInt64 → UInt32 → Option UInt64 →
  SliceExpr → SliceNumber → SliceRange → SliceLocation

/-- The concrete chain followed by the cursor, including its first non-slice base. -/
inductive ParentPath (read : SliceExpr) (num : SliceNumber) (rangeOf : SliceRange) :
    UInt32 → List (Option UInt64) → UInt32 → Prop where
  | stop {i} : rangeOf (read i) = none → ParentPath read num rangeOf i [] i
  | step {i bounds bases root} : rangeOf (read i) = some bounds →
      ParentPath read num rangeOf (read i).a bases root →
      ParentPath read num rangeOf i (num bounds.b :: bases) root

-- Unroll one test, addition and back edge, leaving every later block
-- unconstrained. The proof below works for any continuation at the cut.
def parentSteps : Nat → SliceResume → SliceResume
  | 0, k => k
  | n + 1, k =>
    «open_$block_slice_location_1»
      («open_$block_slice_location_4» («open_$block_slice_location_3» (parentSteps n k)))
      «open_$block_slice_location_5»

def parentFuel (depth : Nat) : Nat := 3 * depth + 2

theorem path_steps (read : SliceExpr) (num : SliceNumber) (rangeOf : SliceRange)
    {i bases root} (path : ParentPath read num rangeOf i bases root)
    (hi lo : Option UInt64) (k : SliceResume) (extra : Nat) :
    let out := SliceLocation.mk root (parentChain lo bases) (parentChain hi bases)
    parentSteps (bases.length + 1 + extra) k hi i lo read num rangeOf = out ∧
    «$block_slice_location_1$fuel» (m := Option) (parentFuel bases.length + extra)
      hi i lo read num rangeOf = some out := by
  induction path generalizing hi lo with
  | stop done =>
    simp only [List.length_nil, parentFuel, Nat.mul_zero, Nat.add_comm 1 extra,
      Nat.add_comm 2 extra, Nat.add_succ, Nat.add_zero, parentChain]
    simp [parentSteps, «open_$block_slice_location_1», «open_$block_slice_location_5»,
      «$block_slice_location_1$fuel», «$block_slice_location_5$fuel», apply_expr_at, apply_slice_range, Id.run, pure, done]
  | @step i bounds bases root found rest ih =>
    have depth : parentFuel (bases.length + 1) + extra = parentFuel bases.length + extra + 3 := by
      unfold parentFuel
      omega
    simp only [List.length_cons, depth, show bases.length + 1 + 1 + extra =
        bases.length + 1 + extra + 1 by omega, parentChain]
    rw [parentSteps, «$block_slice_location_1$fuel»]
    simp only [«$block_apply_expr_at_0», «$block_apply_number_0», «$block_apply_slice_range_0»,
      «open_$block_slice_location_1», apply_expr_at, apply_slice_range, Id.run, pure,
      found, «open_$block_slice_location_4», «open_$block_slice_location_3»,
      «$block_slice_location_4$fuel», «$block_slice_location_3$fuel», apply_number]
    exact ih (parent_bound (num bounds.b) hi) (parent_bound (num bounds.b) lo)

def locationSteps (n : Nat) (k : SliceResume) :=
  «open_slice_location» («open_$block_slice_location_0» (parentSteps n k))

theorem path_location (read : SliceExpr) (num : SliceNumber) (rangeOf : SliceRange)
    {i bases root} (path : ParentPath read num rangeOf i bases root)
    (bounds : ExprNode) (k : SliceResume) (extra : Nat) :
    let out := SliceLocation.mk root (parentChain (num bounds.b) bases)
      (parentChain (num bounds.c) bases)
    locationSteps (bases.length + 1 + extra) k read num rangeOf i bounds = out ∧
    «slice_location$fuel» (m := Option) (parentFuel bases.length + extra + 2)
      read num rangeOf i bounds = some out := by
  exact path_steps read num rangeOf path (num bounds.c) (num bounds.b) k extra

theorem path_separation (read : SliceExpr) (num : SliceNumber) (rangeOf : SliceRange)
    {i j left right root} (l : ParentPath read num rangeOf i left root)
    (r : ParentPath read num rangeOf j right root) (p q : ExprNode)
    (k : SliceResume) (fuel : Nat) (x y : ReapCapture) (missing : UInt32)
    (same : x.owner = y.owner) (exclusive : x.exclusive = true ∨ y.exclusive = true)
    (accepted : let a := locationSteps (left.length + 1 + fuel) k read num rangeOf i p
                let b := locationSteps (right.length + 1 + fuel) k read num rangeOf j q
                reap_conflict x y missing (reap_ranges a.lo a.hi b.lo b.hi) = false)
    (xs ys : List UInt64) (lx : BasesAllow left xs) (ry : BasesAllow right ys)
    (a b c d lo hi first last byte : UInt64)
    (al : BoundAllows (num p.b) a) (ah : BoundAllows (num p.c) b)
    (bl : BoundAllows (num q.b) c) (bh : BoundAllows (num q.c) d)
    (sl : lo.toNat = a.toNat + (xs.map UInt64.toNat).sum)
    (sh : hi.toNat = b.toNat + (xs.map UInt64.toNat).sum)
    (tl : first.toNat = c.toNat + (ys.map UInt64.toNat).sum)
    (th : last.toNat = d.toNat + (ys.map UInt64.toNat).sum)
    (hit : lo ≤ byte ∧ byte < hi) : ¬ (first ≤ byte ∧ byte < last) := by
  simp only [(path_location _ _ _ l p k fuel).1, (path_location _ _ _ r q k fuel).1] at accepted
  exact nested_reap_disjoint x y missing _ _ _ _ _ _ _ _ same exclusive accepted lx ry
    a b c d lo hi first last byte al ah bl bh sl sh tl th hit

end Vesper.ModalCorrespondence
