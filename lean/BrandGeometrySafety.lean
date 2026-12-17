-- Brand geometry colinearity and disjointness proofs (website/brand/BRAND.md).
--
-- What is proved, and about which model:
-- * `OnLeftOuterVWall` models the 2:1 V-cone outer boundary ray
--   `y - 34 = 2 * (x - 30)` across the left half `[30, 128]` of the 256x256
--   canonical prism grid. `canonical_prism_outer_vertices_colinear` checks that
--   every integer outer left vertex of the Root Chevron `(30, 34)`, `(50, 74)`
--   and Center Apex Blade `(113, 200)`, `(128, 230)` lies on this ray.
-- * `OnScaledOuterVWall3` models the same 2:1 V-cone walls scaled by 3 so exact
--   `(1/3) Z` rational intersections with the `±1/2` refraction rays—specifically
--   the Port outer shoulder `(178/3, 278/3)` and Starboard outer shoulder
--   `(590/3, 278/3)`—are checked without rounding in `Nat`.
-- * `prism_three_blades_pairwise_disjoint` proves that for any positive channel
--   gap `gap > 0` fitting inside the cone (`halfC + gap < 98`), the horizontal
--   bands of the Port, Center, and Starboard projection blades are pairwise
--   disjoint; `canonical_refract_cone_fit` proves the tighter `y_refract = 127`
--   bound (`halfC + gap <= 68`) guarantees `x_outer_L < x_inner_L` (`178 < 3 * x_inner_L`).
--
-- These theorems depend only on core Lean 4 (`omega`), with no `sorry` and no
-- extra axioms.

namespace Vesper.BrandGeometry

def OnLeftOuterVWall (x y : Nat) : Prop :=
  y - 34 = 2 * (x - 30) ∧ 30 ≤ x ∧ x ≤ 128

def OnScaledLeftOuterVWall3 (x3 y3 : Nat) : Prop :=
  y3 - 102 = 2 * (x3 - 90) ∧ 90 ≤ x3 ∧ x3 ≤ 384

def OnScaledRightOuterVWall3 (x3 y3 : Nat) : Prop :=
  y3 - 102 = 2 * (678 - x3) ∧ 384 ≤ x3 ∧ x3 ≤ 678

theorem canonical_prism_outer_vertices_colinear :
    OnLeftOuterVWall 30 34 ∧
    OnLeftOuterVWall 50 74 ∧
    OnLeftOuterVWall 113 200 ∧
    OnLeftOuterVWall 128 230 := by
  unfold OnLeftOuterVWall
  omega

theorem canonical_prism_rational_shoulders_colinear :
    OnScaledLeftOuterVWall3 178 278 ∧
    OnScaledRightOuterVWall3 590 278 := by
  unfold OnScaledLeftOuterVWall3 OnScaledRightOuterVWall3
  omega

theorem prism_three_blades_pairwise_disjoint
    (halfC gap x : Nat)
    (h_gap : gap > 0)
    (h_fit : halfC + gap < 98) :
    let portMax   := 128 - halfC - gap
    let centerMin := 128 - halfC
    let centerMax := 128 + halfC
    let starMin   := 128 + halfC + gap
    ¬(x ≤ portMax ∧ centerMin ≤ x ∧ x ≤ centerMax) ∧
    ¬(centerMin ≤ x ∧ x ≤ centerMax ∧ starMin ≤ x) ∧
    ¬(x ≤ portMax ∧ starMin ≤ x) := by
  dsimp only
  refine ⟨?_, ?_, ?_⟩ <;> omega

theorem canonical_refract_cone_fit
    (halfC gap : Nat)
    (h_gap : gap > 0)
    (h_refract_fit : halfC + gap ≤ 68) :
    178 < 3 * (128 - halfC - gap) := by
  omega

end Vesper.BrandGeometry
