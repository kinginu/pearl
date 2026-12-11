import TensixFormal.ScheduleCore

/-!
# MT0: what the shared schedule constraints force about a whole trace

Public inputs `pi = [ROWS_PER_CELL, W, H*W, H*K]` with `ROWS_PER_CELL = rpc = k/32`. For every
trace satisfying the constraints, row `r` is step `stepIdx r` of cell `cellIdx r`, cells are
walked row-major over an `h × w` grid, the operand bases point at the cell's row of A and column
of B, and padding is exactly the suffix of cells at index `≥ h*w`, each a single cell-final row.

Forward induction from row 0: first-row constraints at row 0, then the every-row and transition
constraints of row `r` with `r + 1 < n` (no wrap). The last-row-to-row-0 wrap is not used.
-/

namespace TensixFormal

open Air

/-- What the schedule says about row `r`, with `c = cellIdx r`, `s = stepIdx r`. -/
structure SchedRow (t : Trace) (h w rpc r : ℕ) : Prop where
  padding_bool : t.row r Col.is_padding = 0 ∨ t.row r Col.is_padding = 1
  final_bool : t.row r Col.is_cell_final = 0 ∨ t.row r Col.is_cell_final = 1
  /-- On every row, padding included (where `s = 0`). -/
  cell_step : t.row r Col.cell_step = (t.stepIdx r : Fp)
  out_row : t.row r Col.out_row = ((t.cellIdx r / w : ℕ) : Fp)
  out_col : t.row r Col.out_col = ((t.cellIdx r % w : ℕ) : Fp)
  live_iff : t.row r Col.is_padding = 0 ↔ t.cellIdx r < h * w
  step_lt : t.row r Col.is_padding = 0 → t.stepIdx r < rpc
  final_iff : t.row r Col.is_padding = 0 →
    (t.row r Col.is_cell_final = 1 ↔ t.stepIdx r + 1 = rpc)
  /-- Every padding row is its own single-row cell. -/
  padding_cell : t.row r Col.is_padding = 1 →
    t.row r Col.is_cell_final = 1 ∧ t.stepIdx r = 0
  base_a : t.row r Col.operand_index_base_a = ((32 * rpc * (t.cellIdx r / w) : ℕ) : Fp)
  base_b : t.row r Col.operand_index_base_b =
    ((h * (32 * rpc) + 32 * rpc * (t.cellIdx r % w) : ℕ) : Fp)
  col_carry : t.row r Col.col_carry = if t.cellIdx r % w + 1 = w then 1 else 0

section Induction

variable {t : Trace} {pi : Row Fp} {h w rpc : ℕ}

/-- Row 0. Also yields `0 < h * w`: row 0 is live, so its position `0` is not `H*W`. -/
theorem sched_zero (hrpc : 0 < rpc)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hC : t.SatisfiesConstraints pi) (hn : 0 < t.n) :
    SchedRow t h w rpc 0 ∧ 0 < h * w := by
  have hF : ∀ i < Air.numConstraints, Air.kind i = .firstRow →
      Air.constraint i (t.row 0) (t.row (t.next 0)) pi = 0 :=
    fun i hi hk => hC 0 hn i hi (by rw [hk]; rfl)
  have hR := t.rowConstraints hC hn
  have c0 := hF 0 (by decide) rfl
  have c1 := hF 1 (by decide) rfl
  have c2 := hF 2 (by decide) rfl
  have c3 := hF 3 (by decide) rfl
  have c14 := hF 14 (by decide) rfl
  have c15 := hF 15 (by decide) rfl
  rw [Air.constraint_at_0] at c0; unfold Air.constraint_0 at c0
  rw [Air.constraint_at_1] at c1; unfold Air.constraint_1 at c1
  rw [Air.constraint_at_2] at c2; unfold Air.constraint_2 at c2
  rw [Air.constraint_at_3] at c3; unfold Air.constraint_3 at c3
  rw [Air.constraint_at_14] at c14; unfold Air.constraint_14 at c14
  rw [Air.constraint_at_15] at c15; unfold Air.constraint_15 at c15
  have hpos : 0 < h * w := by
    have hne := sched_live_pos hR c3
    rw [c1, c2, hpi2] at hne
    rcases Nat.eq_zero_or_pos (h * w) with h0 | h0
    · exact absurd (by rw [h0]; simp) hne
    · exact h0
  have hwP : w < glP := lt_of_le_of_lt (Nat.le_mul_of_pos_left w (Nat.pos_of_mul_pos_right hpos)) hhw
  have hw : 0 < w := Nat.pos_of_mul_pos_left hpos
  have hcol : t.row 0 Col.out_col = ((t.cellIdx 0 % w : ℕ) : Fp) := by simp [c2]
  refine ⟨⟨sched_padding_bool hR, sched_final_bool hR, by simp [c0], by simp [c1], hcol,
    by simp [c3, hpos], fun _ => by simpa using hrpc,
    fun hp => sched_final_iff hR hp (by simpa using c0) hpi0 hrpc hrpcP,
    fun hp => absurd (c3.symm.trans hp) zero_ne_one,
    by simp [c14], ?_, sched_col_carry_nat hR hcol hpi1 (Nat.mod_lt _ hw) hwP⟩, hpos⟩
  simp only [Trace.cellIdx_zero, Nat.zero_mod, Nat.mul_zero, Nat.add_zero]
  rw [← hpi3]; linear_combination c15

/-- Row `r` to row `r + 1`, for `r + 1 < n`. -/
theorem sched_succ (hrpc : 0 < rpc)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP) (hpos : 0 < h * w)
    (hC : t.SatisfiesConstraints pi) {r : ℕ} (hr : r + 1 < t.n) (ih : SchedRow t h w rpc r) :
    SchedRow t h w rpc (r + 1) := by
  have hwP : w < glP := lt_of_le_of_lt (Nat.le_mul_of_pos_left w (Nat.pos_of_mul_pos_right hpos)) hhw
  have hw : 0 < w := Nat.pos_of_mul_pos_left hpos
  have hR0 : RowConstraints (t.row r) (t.row (r + 1)) pi := by
    have := t.rowConstraints hC (r := r) (by omega); rwa [Trace.next_of_lt hr] at this
  have hR1 := t.rowConstraints hC (r := r + 1) hr
  have hT : ∀ i < Air.numConstraints, Air.kind i = .transition →
      Air.constraint i (t.row r) (t.row (r + 1)) pi = 0 := fun i hi hk => by
    have := hC r (by omega) i hi (by rw [hk]; exact hr); rwa [Trace.next_of_lt hr] at this
  obtain ⟨ihp, ihf, ihs, ihR, ihC, ihlive, ihlt, ihfin, ihpad, ihA, ihB, ihcc⟩ := ih
  have hcle := t.cellIdx_le r
  have hstep := sched_step_next hR0
  have honset := sched_onset (hT 12 (by decide) rfl)
  obtain ⟨hA, hB⟩ := sched_bases (hT 16 (by decide) rfl) (hT 17 (by decide) rfl)
  -- the position of the next row, once its coordinates are known
  have hposn : ∀ c' : ℕ, t.row (r + 1) 4 = ((c' / w : ℕ) : Fp) →
      t.row (r + 1) 5 = ((c' % w : ℕ) : Fp) →
      t.row (r + 1) 4 * pi 1 + t.row (r + 1) 5 = (c' : Fp) := by
    intro c' h4 h5; rw [h4, h5, hpi1, natCast_div_mul_add_mod]
  set c := t.cellIdx r with hc
  set s := t.stepIdx r with hs
  rcases ihf with hf | hf
  · -- inside a cell
    have hnf : t.row r Col.is_cell_final ≠ 1 := by
      show t.row r 0 ≠ 1; rw [hf]; exact zero_ne_one
    have hp0 : t.row r 1 = 0 := ihp.resolve_right fun hp1 => hnf (sched_padding_final hR0 hp1)
    have hlive : c < h * w := ihlive.1 hp0
    have hslt : s < rpc := ihlt hp0
    have hsne : s + 1 ≠ rpc := fun heq => hnf ((ihfin hp0).2 heq)
    obtain ⟨hR', hC'⟩ := sched_freeze hR0 hf
    have hS : t.stepIdx (r + 1) = s + 1 := t.stepIdx_succ_not_final hnf
    have hCi : t.cellIdx (r + 1) = c := t.cellIdx_succ_not_final hnf
    have hnR : t.row (r + 1) 4 = ((c / w : ℕ) : Fp) := hR'.trans ihR
    have hnC : t.row (r + 1) 5 = ((c % w : ℕ) : Fp) := hC'.trans ihC
    have hnp : t.row (r + 1) 1 = 0 := by
      rw [hposn c hnR hnC, hpi2, hp0] at honset
      rcases mul_eq_zero.1 honset with h0 | h0
      · linear_combination h0
      · exact absurd (natCast_inj_lt (a := c) (b := h * w) (by omega) hhw
          (by linear_combination h0)) (by omega)
    have hns : t.row (r + 1) 2 = ((s + 1 : ℕ) : Fp) := by
      rw [hstep, hf]; push_cast; rw [← ihs]; ring
    refine ⟨sched_padding_bool hR1, sched_final_bool hR1, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · rw [hS]; exact hns
    · rw [hCi]; exact hnR
    · rw [hCi]; exact hnC
    · rw [hCi]; exact ⟨fun _ => hlive, fun _ => hnp⟩
    · intro _; rw [hS]; omega
    · intro _; rw [hS]
      exact sched_final_iff hR1 hnp hns hpi0 (by omega) hrpcP
    · intro hp1; exact absurd (hnp.symm.trans hp1) zero_ne_one
    · rw [hCi]; show t.row (r + 1) 7 = _; rw [hA, hR']; simpa using ihA
    · rw [hCi]; show t.row (r + 1) 8 = _; rw [hB, hC']; simpa using ihB
    · rw [hCi]; exact sched_col_carry_nat hR1 hnC hpi1 (Nat.mod_lt _ hw) hwP
  · -- cell boundary
    have hS : t.stepIdx (r + 1) = 0 := t.stepIdx_succ_final hf
    have hCi : t.cellIdx (r + 1) = c + 1 := t.cellIdx_succ_final hf
    obtain ⟨hR', hC'⟩ := sched_advance (hT 20 (by decide) rfl) (hT 21 (by decide) rfl) hf
    have hwalk : t.row (r + 1) 4 = (((c + 1) / w : ℕ) : Fp)
        ∧ t.row (r + 1) 5 = (((c + 1) % w : ℕ) : Fp) := by
      have ihcc' : t.row r 9 = if c % w + 1 = w then 1 else 0 := ihcc
      by_cases hm : c % w + 1 = w
      · obtain ⟨hd, hmo⟩ := divmod_succ_wrap hw hm
        simp only [hm, ↓reduceIte] at ihcc'
        have hmF : ((c % w : ℕ) : Fp) + 1 = (w : Fp) := by exact_mod_cast congrArg (Nat.cast (R := Fp)) hm
        refine ⟨?_, ?_⟩
        · rw [hR', ihR, ihcc', hd]; push_cast; ring
        · rw [hC', ihC, ihcc', hmo, hpi1]; push_cast; linear_combination hmF
      · obtain ⟨hd, hmo⟩ := divmod_succ_nowrap hw hm
        simp only [hm, ↓reduceIte] at ihcc'
        refine ⟨?_, ?_⟩
        · rw [hR', ihR, ihcc', hd]; ring
        · rw [hC', ihC, ihcc', hmo]; push_cast; ring
    obtain ⟨hnR, hnC⟩ := hwalk
    have hpn := hposn (c + 1) hnR hnC
    have hcases : (t.row (r + 1) 1 = 0 ∧ c + 1 < h * w) ∨ (t.row (r + 1) 1 = 1 ∧ h * w ≤ c + 1) := by
      rcases ihp with hp | hp
      · have hlive : c < h * w := ihlive.1 hp
        by_cases hlt : c + 1 < h * w
        · left; refine ⟨?_, hlt⟩
          rw [hpn, hpi2, hp] at honset
          rcases mul_eq_zero.1 honset with h0 | h0
          · linear_combination h0
          · exact absurd (natCast_inj_lt (a := c + 1) (b := h * w) (by omega) hhw
              (by push_cast at h0 ⊢; linear_combination h0)) (by omega)
        · right; refine ⟨?_, by omega⟩
          rcases sched_padding_bool hR1 with h0 | h0
          · exfalso; apply sched_live_pos hR1 h0
            rw [hpn, hpi2]; congr 1; omega
          · exact h0
      · have hdead : h * w ≤ c := by
          by_contra hlt; have := ihlive.2 (by omega); exact zero_ne_one (this.symm.trans hp)
        right; refine ⟨?_, by omega⟩
        rcases sched_padding_bool hR1 with h0 | h0
        · exfalso
          rw [hpn, hpi2, hp, h0] at honset
          have : ((c + 1 : ℕ) : Fp) = ((h * w : ℕ) : Fp) := by linear_combination -honset
          have := natCast_inj_lt (by omega) hhw this
          omega
        · exact h0
    have hns : t.row (r + 1) 2 = ((0 : ℕ) : Fp) := by rw [hstep, hf]; simp
    refine ⟨sched_padding_bool hR1, sched_final_bool hR1, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · rw [hS]; exact hns
    · rw [hCi]; exact hnR
    · rw [hCi]; exact hnC
    · rw [hCi]
      rcases hcases with ⟨h0, hl⟩ | ⟨h0, hl⟩
      · exact ⟨fun _ => hl, fun _ => h0⟩
      · refine ⟨fun h1 => absurd (h1.symm.trans h0) zero_ne_one, fun hl' => by omega⟩
    · intro _; rw [hS]; omega
    · intro hp; rw [hS]
      exact sched_final_iff hR1 hp hns hpi0 hrpc hrpcP
    · intro hp1; exact ⟨sched_padding_final hR1 hp1, hS⟩
    · rw [hCi]; show t.row (r + 1) 7 = _; rw [hA, hnR, ihR, hpi0]
      have := ihA; push_cast at this ⊢; rw [this]; ring
    · rw [hCi]; show t.row (r + 1) 8 = _; rw [hB, hnC, ihC, hpi0]
      have := ihB; push_cast at this ⊢; rw [this]; ring
    · rw [hCi]; exact sched_col_carry_nat hR1 hnC hpi1 (Nat.mod_lt _ hw) hwP

end Induction

/-- **MT0, schedule soundness.** For every trace satisfying the constraints with public inputs
`[rpc, w, h*w, h*(32*rpc)]`, every row is described by `SchedRow`. The size hypotheses are the
no-wrap conditions: `rpc` and `h*w` are read through their field images, and cell indices are
below `n`. `0 < w` is not assumed: row 0 forces `0 < h * w` (`sched_zero`). -/
theorem schedule_sound (t : Trace) (pi : Row Fp) (h w rpc : ℕ) (hrpc : 0 < rpc)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hC : t.SatisfiesConstraints pi) :
    ∀ r < t.n, SchedRow t h w rpc r := by
  intro r hr
  have hn0 : 0 < t.n := by omega
  obtain ⟨h0, hpos⟩ := sched_zero hrpc hpi0 hpi1 hpi2 hpi3 hrpcP hhw hC hn0
  induction r with
  | zero => exact h0
  | succ r ih => exact sched_succ hrpc hpi0 hpi1 hpi2 hn hrpcP hhw hpos hC hr (ih (by omega))


/-! ## Non-vacuity: an honest schedule satisfies the 22 schedule constraints

`h = w = 1`, `rpc = 2`, `n = 4`: one live cell of two rows, then two padding rows. Columns in
index order `is_cell_final, is_padding, cell_step, cell_step_inv, out_row, out_col,
padding_onset_inv, operand_index_base_a, operand_index_base_b, col_carry, col_carry_inv`. -/

namespace ScheduleDemo

def cols : ℕ → List Fp
  | 0 => [0, 0, 0, -1, 0, 0, -1, 0, 64, 1, 0]
  | 1 => [1, 0, 1, 0, 0, 0, -1, 0, 64, 1, 0]
  | 2 => [1, 1, 0, 0, 1, 0, 0, 64, 64, 1, 0]
  | _ => [1, 1, 0, 0, 2, 0, 0, 128, 64, 1, 0]

def trace : Trace := ⟨4, fun r i => (cols r).getD i 0⟩

def pub : Row Fp := fun i => [2, 1, 1, 64].getD i 0

instance (kd : Air.Kind) (n r : ℕ) : Decidable (KindAppliesAt kd n r) := by
  cases kd <;> unfold KindAppliesAt <;> infer_instance

theorem schedule_constraints_hold : ∀ r < trace.n, ∀ i < 22, KindAppliesAt (Air.kind i) trace.n r →
    Air.constraint i (trace.row r) (trace.row (trace.next r)) pub = 0 := by
  decide

end ScheduleDemo

end TensixFormal
