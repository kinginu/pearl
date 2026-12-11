import TensixFormal.Trace

/-!
# MT0 schedule: facts about one row and one transition

Each lemma unfolds the extracted constraint at its index and closes with `linear_combination`.
Columns are written as indices (`lv 0` = `is_cell_final`, `lv 1` = `is_padding`, `lv 2` =
`cell_step`, `lv 3` = `cell_step_inv`, `lv 4` = `out_row`, `lv 5` = `out_col`, `lv 6` =
`padding_onset_inv`, `lv 7`/`lv 8` = operand bases, `lv 9` = `col_carry`, `lv 10` =
`col_carry_inv`); public inputs `pi 0..3` = `[ROWS_PER_CELL, W, H*W, H*K]`. Rust references are
to `matmul_b200_stark/stark.rs`, `eval_matmul_schedule_constraints`.
-/

namespace TensixFormal

open Air

/-- No wrap-around for naturals below the modulus. -/
theorem natCast_inj_lt {a b : ℕ} (ha : a < glP) (hb : b < glP) (h : (a : Fp) = (b : Fp)) :
    a = b := by
  rw [ZMod.natCast_eq_natCast_iff'] at h
  rwa [Nat.mod_eq_of_lt ha, Nat.mod_eq_of_lt hb] at h

theorem natCast_div_mul_add_mod (c w : ℕ) :
    ((c / w : ℕ) : Fp) * (w : Fp) + ((c % w : ℕ) : Fp) = (c : Fp) := by
  rw [← Nat.cast_mul, ← Nat.cast_add, Nat.div_add_mod']

/-- One step of the row-major walk. -/
theorem divmod_succ_wrap {c w : ℕ} (hw : 0 < w) (hm : c % w + 1 = w) :
    (c + 1) / w = c / w + 1 ∧ (c + 1) % w = 0 := by
  have h1 := Nat.div_add_mod c w
  refine (Nat.div_mod_unique hw).2 ⟨?_, hw⟩
  rw [Nat.mul_add]; omega

theorem divmod_succ_nowrap {c w : ℕ} (hw : 0 < w) (hm : c % w + 1 ≠ w) :
    (c + 1) / w = c / w ∧ (c + 1) % w = c % w + 1 := by
  have h1 := Nat.div_add_mod c w
  have h2 := Nat.mod_lt c hw
  refine (Nat.div_mod_unique hw).2 ⟨?_, by omega⟩
  omega

section Row

variable {lv nv pi : Row Fp}

theorem RowConstraints.get (hR : RowConstraints lv nv pi) (i : ℕ) (hi : i < Air.numConstraints)
    (hk : Air.kind i = .everyRow) : Air.constraint i lv nv pi = 0 := hR i hi hk

/-- stark.rs:625: `is_padding` is a bit. -/
theorem sched_padding_bool (hR : RowConstraints lv nv pi) : lv 1 = 0 ∨ lv 1 = 1 := by
  have h := hR.get 4 (by decide) rfl
  rw [Air.constraint_at_4] at h; unfold Air.constraint_4 at h
  rcases mul_eq_zero.1 (show lv 1 * (lv 1 - 1) = 0 by linear_combination h) with h | h
  · exact Or.inl h
  · exact Or.inr (by linear_combination h)

/-- stark.rs:657-658 (MS6): a padding row is cell-final. -/
theorem sched_padding_final (hR : RowConstraints lv nv pi) (hp : lv 1 = 1) : lv 0 = 1 := by
  have h := hR.get 8 (by decide) rfl
  rw [Air.constraint_at_8] at h; unfold Air.constraint_8 at h
  linear_combination -h + (1 - lv 0) * hp

/-- stark.rs:648-650 (MS4): on a live row a raised flag forces `cell_step + 1 = ROWS_PER_CELL`. -/
theorem sched_live_final (hR : RowConstraints lv nv pi) (hp : lv 1 = 0) (hf : lv 0 = 1) :
    lv 2 + 1 = pi 0 := by
  have h := hR.get 6 (by decide) rfl
  rw [Air.constraint_at_6] at h; unfold Air.constraint_6 at h
  linear_combination h - (1 + lv 2 - pi 0) * hf + (1 + lv 2 - pi 0) * lv 0 * hp

/-- stark.rs:651-654 (MS5): a suppressed flag forces `cell_step + 1 ≠ ROWS_PER_CELL`. -/
theorem sched_not_final (hR : RowConstraints lv nv pi) (hf : lv 0 ≠ 1) : lv 2 + 1 ≠ pi 0 := by
  intro heq
  have h := hR.get 7 (by decide) rfl
  rw [Air.constraint_at_7] at h; unfold Air.constraint_7 at h
  exact hf (by linear_combination h - (1 - lv 0) * lv 3 * heq)

/-- MS4 to MS6: `is_cell_final` is a bit. -/
theorem sched_final_bool (hR : RowConstraints lv nv pi) : lv 0 = 0 ∨ lv 0 = 1 := by
  rcases sched_padding_bool hR with hp | hp
  · by_cases hf : lv 0 = 1
    · exact Or.inr hf
    · left
      have hne := sched_not_final hR hf
      have h := hR.get 6 (by decide) rfl
      rw [Air.constraint_at_6] at h; unfold Air.constraint_6 at h
      have hm : lv 0 * (lv 2 + 1 - pi 0) = 0 := by
        linear_combination h + lv 0 * (1 + lv 2 - pi 0) * hp
      rcases mul_eq_zero.1 hm with h0 | h0
      · exact h0
      · exact absurd (by linear_combination h0) hne
  · exact Or.inr (sched_padding_final hR hp)

/-- stark.rs:681-686 (MS10): a live row's position `out_row * W + out_col` is not `H*W`. -/
theorem sched_live_pos (hR : RowConstraints lv nv pi) (hp : lv 1 = 0) :
    lv 4 * pi 1 + lv 5 ≠ pi 2 := by
  intro heq
  have h := hR.get 13 (by decide) rfl
  rw [Air.constraint_at_13] at h; unfold Air.constraint_13 at h
  exact one_ne_zero (show (1 : Fp) = 0 by linear_combination -h + (1 - lv 1) * lv 6 * heq + hp)

/-- stark.rs:707-715 (MS13): `col_carry` is the indicator of `out_col + 1 = W`. -/
theorem sched_col_carry (hR : RowConstraints lv nv pi) :
    (lv 9 = 1 ∧ lv 5 + 1 = pi 1) ∨ (lv 9 = 0 ∧ lv 5 + 1 ≠ pi 1) := by
  have h18 := hR.get 18 (by decide) rfl
  rw [Air.constraint_at_18] at h18; unfold Air.constraint_18 at h18
  by_cases hcc : lv 9 = 1
  · exact Or.inl ⟨hcc, by linear_combination h18 - (1 + lv 5 - pi 1) * hcc⟩
  · have hne : lv 5 + 1 ≠ pi 1 := by
      intro heq
      have h19 := hR.get 19 (by decide) rfl
      rw [Air.constraint_at_19] at h19; unfold Air.constraint_19 at h19
      exact hcc (by linear_combination h19 - (1 - lv 9) * lv 10 * heq)
    refine Or.inr ⟨?_, hne⟩
    rcases mul_eq_zero.1 (show lv 9 * (lv 5 + 1 - pi 1) = 0 by linear_combination h18) with h0 | h0
    · exact h0
    · exact absurd (by linear_combination h0) hne

/-- stark.rs:640-644 (MS3, every row): `cell_step' = (cell_step + 1)(1 - is_cell_final)`. -/
theorem sched_step_next (hR : RowConstraints lv nv pi) : nv 2 = (lv 2 + 1) * (1 - lv 0) := by
  have h := hR.get 5 (by decide) rfl
  rw [Air.constraint_at_5] at h; unfold Air.constraint_5 at h
  linear_combination h

/-- stark.rs:668-673 (MS8, every row): inside a cell the coordinates are frozen. -/
theorem sched_freeze (hR : RowConstraints lv nv pi) (hf : lv 0 = 0) :
    nv 4 = lv 4 ∧ nv 5 = lv 5 := by
  have h10 := hR.get 10 (by decide) rfl
  rw [Air.constraint_at_10] at h10; unfold Air.constraint_10 at h10
  have h11 := hR.get 11 (by decide) rfl
  rw [Air.constraint_at_11] at h11; unfold Air.constraint_11 at h11
  exact ⟨by linear_combination h11 + (nv 4 - lv 4) * hf,
    by linear_combination h10 + (nv 5 - lv 5) * hf⟩

end Row

section Transition

variable {lv nv pi : Row Fp}

/-- stark.rs:717-725 (MS14, transitions): at a cell boundary `col' = col + 1 - W*carry` and
`row' = row + carry`. -/
theorem sched_advance (h20 : Air.constraint 20 lv nv pi = 0) (h21 : Air.constraint 21 lv nv pi = 0)
    (hf : lv 0 = 1) : nv 4 = lv 4 + lv 9 ∧ nv 5 = lv 5 + 1 - pi 1 * lv 9 := by
  rw [Air.constraint_at_20] at h20; unfold Air.constraint_20 at h20
  rw [Air.constraint_at_21] at h21; unfold Air.constraint_21 at h21
  exact ⟨by linear_combination h21 - (nv 4 - lv 4 - lv 9) * hf,
    by linear_combination h20 - (nv 5 - lv 5 - 1 + pi 1 * lv 9) * hf⟩

/-- stark.rs:678-680 (MS9, transition): `is_padding` changes only entering position `H*W`. -/
theorem sched_onset (h12 : Air.constraint 12 lv nv pi = 0) :
    (nv 1 - lv 1) * (nv 4 * pi 1 + nv 5 - pi 2) = 0 := by
  rw [Air.constraint_at_12] at h12; unfold Air.constraint_12 at h12
  linear_combination h12

/-- stark.rs:695-704 (MS11/MS12, transitions): the operand bases step by `32 * ROWS_PER_CELL`
times the coordinate deltas. -/
theorem sched_bases (h16 : Air.constraint 16 lv nv pi = 0) (h17 : Air.constraint 17 lv nv pi = 0) :
    nv 7 = lv 7 + 32 * pi 0 * (nv 4 - lv 4) ∧ nv 8 = lv 8 + 32 * pi 0 * (nv 5 - lv 5) := by
  rw [Air.constraint_at_16] at h16; unfold Air.constraint_16 at h16
  rw [Air.constraint_at_17] at h17; unfold Air.constraint_17 at h17
  exact ⟨by linear_combination h16, by linear_combination h17⟩

end Transition

/-! ## Row facts in terms of naturals -/

section Nat

variable {lv nv pi : Row Fp}

/-- On a live row at step `s < rpc`: `is_cell_final = 1 ↔ s + 1 = rpc`. -/
theorem sched_final_iff (hR : RowConstraints lv nv pi) {s rpc : ℕ} (hp : lv 1 = 0)
    (hs : lv 2 = (s : Fp)) (hpi0 : pi 0 = (rpc : Fp)) (hlt : s < rpc) (hrpcP : rpc < glP) :
    (lv 0 = 1 ↔ s + 1 = rpc) := by
  constructor
  · intro hf
    have h := sched_live_final hR hp hf
    rw [hs, hpi0] at h
    exact natCast_inj_lt (by omega) hrpcP (by push_cast; exact h)
  · intro heq
    by_contra hf
    apply sched_not_final hR hf
    rw [hs, hpi0, ← heq]; push_cast; ring

/-- `col_carry` from the column value as a natural `m < W`. -/
theorem sched_col_carry_nat (hR : RowConstraints lv nv pi) {m w : ℕ} (hC : lv 5 = (m : Fp))
    (hpi1 : pi 1 = (w : Fp)) (hm : m < w) (hwP : w < glP) :
    lv 9 = if m + 1 = w then 1 else 0 := by
  rcases sched_col_carry hR with ⟨h1, h2⟩ | ⟨h1, h2⟩
  · rw [hC, hpi1] at h2
    have : m + 1 = w := natCast_inj_lt (by omega) hwP (by push_cast; exact h2)
    simp [this, h1]
  · rw [h1]
    have : m + 1 ≠ w := by
      intro heq; apply h2; rw [hC, hpi1, ← heq]; push_cast; ring
    simp [this]

end Nat

end TensixFormal
