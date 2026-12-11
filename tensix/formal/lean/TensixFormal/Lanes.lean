import TensixFormal.LanesCore

/-!
# Lane soundness (groups MT2, MT3 and the lane's lookups)

For each lane `l < 4`: the eight TENSIXALIGN lookups (ctl.rs:96-119, inventory `8l .. 8l+7`),
RC16 of `anchor − live` (ctl.rs:120-127, inventory `32 + l`), MT2 (stark.rs:656-662) and MT3
(stark.rs:663-690) force the lane's operand codes to be bytes, no operand to be rejected, and
the lane's anchor, liveness, aligned products and binades to be the specification's.

The shape lemmas below unfold the extracted `Air.constraint i` and `Air.lookup i` at the lane's
positions; `lane_core` (`LanesCore.lean`) does the rest.
-/

namespace TensixFormal

open Air

/-- The TENSIXALIGN lookup of position `j` of lane `l`, as extracted. -/
theorem lane_align_lookup_eq (lv nv pi : Row Fp) (l : ℕ) (hl : l < 4) (j : ℕ) (hj : j < 8) :
    Air.lookup (8 * l + j) lv nv pi =
      { table := .TensixAlign
        keys := [lv (11 + (8 * l + j)) + 256 * lv (43 + (8 * l + j))
          - 65536 * lv (107 + (8 * l + j)) + 65536 * lv (colLaneAnchor l)]
        values := [lv (colAligned (8 * l + j)), lv (107 + (8 * l + j)), lv (11 + (8 * l + j)),
          lv (43 + (8 * l + j)), lv (139 + (8 * l + j))]
        filter := 1 } := by
  interval_cases l <;> interval_cases j <;> rfl

/-- The RC16 lookup of `anchor − live` of lane `l`, as extracted. -/
theorem lane_rc_lookup_eq (lv nv pi : Row Fp) (l : ℕ) (hl : l < 4) :
    Air.lookup (32 + l) lv nv pi =
      { table := .Range16, keys := [lv (colLaneAnchor l) - lv (colLaneLive l)], values := [],
        filter := 1 } := by
  interval_cases l <;> rfl

/-- MT2 and MT3 of lane `l`, as extracted, in factored form (`attainment[k]` is column
`173 + 6l + k`). -/
theorem lane_constraints_eq (lv nv pi : Row Fp) (l : ℕ) (hl : l < 4) :
    Air.constraint (54 + 8 * l) lv nv pi
        = lv (colLaneLive l) * lv (colLaneLive l) - lv (colLaneLive l)
      ∧ Air.constraint (55 + 8 * l) lv nv pi
        = lv (colLaneAnchor l) * (1 - lv (colLaneLive l))
      ∧ Air.constraint (56 + 8 * l) lv nv pi
        = (lv (colLaneAnchor l) - lv (107 + (8 * l + 0)))
          * (lv (colLaneAnchor l) - lv (107 + (8 * l + 1)))
          * (lv (colLaneAnchor l) - lv (107 + (8 * l + 2))) - lv (173 + 6 * l + 0)
      ∧ Air.constraint (57 + 8 * l) lv nv pi
        = lv (173 + 6 * l + 0) * (lv (colLaneAnchor l) - lv (107 + (8 * l + 3)))
          * (lv (colLaneAnchor l) - lv (107 + (8 * l + 4))) - lv (173 + 6 * l + 1)
      ∧ Air.constraint (58 + 8 * l) lv nv pi
        = lv (173 + 6 * l + 1) * (lv (colLaneAnchor l) - lv (107 + (8 * l + 5)))
          * (lv (colLaneAnchor l) - lv (107 + (8 * l + 6))) - lv (173 + 6 * l + 2)
      ∧ Air.constraint (59 + 8 * l) lv nv pi
        = lv (173 + 6 * l + 2) * (lv (colLaneAnchor l) - lv (107 + (8 * l + 7))) := by
  interval_cases l <;>
    simp only [colLaneAnchor, colLaneLive, Nat.reduceMul, Nat.reduceAdd,
      Air.constraint_at_54, Air.constraint_54, Air.constraint_at_55, Air.constraint_55,
      Air.constraint_at_56, Air.constraint_56, Air.constraint_at_57, Air.constraint_57,
      Air.constraint_at_58, Air.constraint_58, Air.constraint_at_59, Air.constraint_59,
      Air.constraint_at_62, Air.constraint_62, Air.constraint_at_63, Air.constraint_63,
      Air.constraint_at_64, Air.constraint_64, Air.constraint_at_65, Air.constraint_65,
      Air.constraint_at_66, Air.constraint_66, Air.constraint_at_67, Air.constraint_67,
      Air.constraint_at_70, Air.constraint_70, Air.constraint_at_71, Air.constraint_71,
      Air.constraint_at_72, Air.constraint_72, Air.constraint_at_73, Air.constraint_73,
      Air.constraint_at_74, Air.constraint_74, Air.constraint_at_75, Air.constraint_75,
      Air.constraint_at_78, Air.constraint_78, Air.constraint_at_79, Air.constraint_79,
      Air.constraint_at_80, Air.constraint_80, Air.constraint_at_81, Air.constraint_81,
      Air.constraint_at_82, Air.constraint_82, Air.constraint_at_83, Air.constraint_83] <;>
    refine ⟨by ring, by ring, by ring, by ring, by ring, by ring⟩

theorem lane_constraints_everyRow (l : ℕ) (hl : l < 4) (k : ℕ) (hk : k < 6) :
    54 + 8 * l + k < Air.numConstraints ∧ Air.kind (54 + 8 * l + k) = .everyRow := by
  refine ⟨by simp only [Air.numConstraints]; omega, ?_⟩
  interval_cases l <;> interval_cases k <;> rfl

/-- **Lane soundness.** On any row satisfying the every-row constraints and the lookups, the
operand codes of lane `l` are bytes, the specification's lane is defined (no operand is
rejected), and the lane's columns represent it (`LaneRep`, `LaneCensusRep`). -/
theorem lane_sound (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (l : ℕ) (hl : l < 4) :
    (∀ j < 8, codeA lv (8 * l + j) < 256 ∧ codeB lv (8 * l + j) < 256)
      ∧ ∃ L : Spec.Lane,
          Spec.lane (fun j => codeA lv (8 * l + j)) (fun j => codeB lv (8 * l + j)) = some L
          ∧ LaneRep lv l L ∧ LaneCensusRep lv l L := by
  have hc : ∀ k < 6, Air.constraint (54 + 8 * l + k) lv nv pi = 0 := fun k hk =>
    hC _ (lane_constraints_everyRow l hl k hk).1 (lane_constraints_everyRow l hl k hk).2
  obtain ⟨e0, e1, e2, e3, e4, e5⟩ := lane_constraints_eq lv nv pi l hl
  have c0 := hc 0 (by norm_num)
  have c1 := hc 1 (by norm_num)
  have c2 := hc 2 (by norm_num)
  have c3 := hc 3 (by norm_num)
  have c4 := hc 4 (by norm_num)
  have c5 := hc 5 (by norm_num)
  rw [show 54 + 8 * l + 0 = 54 + 8 * l by ring, e0] at c0
  rw [show 54 + 8 * l + 1 = 55 + 8 * l by ring, e1] at c1
  rw [show 54 + 8 * l + 2 = 56 + 8 * l by ring, e2] at c2
  rw [show 54 + 8 * l + 3 = 57 + 8 * l by ring, e3] at c3
  rw [show 54 + 8 * l + 4 = 58 + 8 * l by ring, e4] at c4
  rw [show 54 + 8 * l + 5 = 59 + 8 * l by ring, e5] at c5
  have hprod : ∏ j ∈ Finset.range 8, (lv (colLaneAnchor l) - lv (107 + (8 * l + j))) = 0 := by
    simp only [Finset.prod_range_succ, Finset.prod_range_zero, one_mul]
    set A := lv (colLaneAnchor l)
    set E : ℕ → Fp := fun j => lv (107 + (8 * l + j))
    linear_combination c5 + (A - E 7) * c4 + (A - E 5) * (A - E 6) * (A - E 7) * c3
      + (A - E 3) * (A - E 4) * (A - E 5) * (A - E 6) * (A - E 7) * c2
  have hrc : ∃ n : ℕ, n < 65536 ∧ lv (colLaneAnchor l) - lv (colLaneLive l) = (n : Fp) := by
    have h := hL (32 + l) (by simp only [Air.numLookups]; omega)
    rw [lane_rc_lookup_eq lv nv pi l hl] at h
    exact h rfl
  have hlk : ∀ j < 8, InTable .TensixAlign
      [lv (11 + (8 * l + j)) + 256 * lv (43 + (8 * l + j)) - 65536 * lv (107 + (8 * l + j))
        + 65536 * lv (colLaneAnchor l)]
      [lv (colAligned (8 * l + j)), lv (107 + (8 * l + j)), lv (11 + (8 * l + j)),
        lv (43 + (8 * l + j)), lv (139 + (8 * l + j))] := by
    intro j hj
    have h := hL (8 * l + j) (by simp only [Air.numLookups]; omega)
    rw [lane_align_lookup_eq lv nv pi l hl j hj] at h
    exact h rfl
  exact lane_core lv l c0 c1 hprod hrc hlk

end TensixFormal
