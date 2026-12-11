import TensixFormal.Model
import TensixFormal.Lookups
import TensixFormal.Field

/-!
# Traces and what it means for a trace to satisfy the AIR

Trusted statement. A trace is a number of rows `n` and a row function read below `n`. The
constraint kinds are given the meaning starky's `ConstraintConsumer` gives them: an every-row
constraint is checked on every row, the last row's successor being row 0; a transition
constraint on every row but the last; a first-row (last-row) constraint on row 0 (row `n - 1`).

The second part is cell bookkeeping over a trace, defined from the `is_cell_final` column
alone: `stepIdx r` counts the rows of the current cell before row `r`, `cellIdx r` counts the
cell-final rows before row `r`. No constraint is involved in these definitions.
-/

namespace TensixFormal

open Air

/-- A trace: `n` rows of field elements. `row r` is read only for `r < n`. -/
structure Trace where
  n : ℕ
  row : ℕ → Row Fp

/-- The cyclic successor of row `r`. -/
def Trace.next (t : Trace) (r : ℕ) : ℕ := (r + 1) % t.n

/-- starky: `constraint` vanishes on every row (the last row's successor is the first row);
`constraint_transition` on every row but the last; `constraint_first_row` on row 0;
last-row constraints on row `n - 1`. -/
def KindAppliesAt (kd : Air.Kind) (n r : ℕ) : Prop :=
  match kd with
  | .everyRow => True
  | .transition => r + 1 < n
  | .firstRow => r = 0
  | .lastRow => r + 1 = n

/-- Every constraint vanishes on every row its kind applies to. -/
def Trace.SatisfiesConstraints (t : Trace) (pi : Row Fp) : Prop :=
  ∀ r < t.n, ∀ i < Air.numConstraints, KindAppliesAt (Air.kind i) t.n r →
    Air.constraint i (t.row r) (t.row (t.next r)) pi = 0

/-- Every lookup holds on every row (in the sense of `Air.Lookup.Holds`). -/
def Trace.SatisfiesLookups (t : Trace) (pi : Row Fp) : Prop :=
  ∀ r < t.n, ∀ i < Air.numLookups, (Air.lookup i (t.row r) (t.row (t.next r)) pi).Holds

/-- The every-row constraints of one row (what single-row gadget lemmas consume). -/
def RowConstraints (lv nv pi : Row Fp) : Prop :=
  ∀ i < Air.numConstraints, Air.kind i = .everyRow → Air.constraint i lv nv pi = 0

/-- The lookups of one row. -/
def RowLookups (lv nv pi : Row Fp) : Prop :=
  ∀ i < Air.numLookups, (Air.lookup i lv nv pi).Holds

theorem Trace.rowConstraints {t : Trace} {pi : Row Fp} (hC : t.SatisfiesConstraints pi)
    {r : ℕ} (hr : r < t.n) : RowConstraints (t.row r) (t.row (t.next r)) pi :=
  fun i hi hk => hC r hr i hi (by rw [hk]; trivial)

theorem Trace.rowLookups {t : Trace} {pi : Row Fp} (hL : t.SatisfiesLookups pi)
    {r : ℕ} (hr : r < t.n) : RowLookups (t.row r) (t.row (t.next r)) pi :=
  hL r hr

theorem Trace.next_of_lt {t : Trace} {r : ℕ} (hr : r + 1 < t.n) : t.next r = r + 1 :=
  Nat.mod_eq_of_lt hr

/-! ## Cell bookkeeping (definitional, no constraints) -/

/-- Position of row `r` inside its cell: reset after a row with `is_cell_final = 1`. -/
def Trace.stepIdx (t : Trace) : ℕ → ℕ
  | 0 => 0
  | r + 1 => if t.row r Col.is_cell_final = 1 then 0 else t.stepIdx r + 1

/-- Index of the cell row `r` belongs to: the number of cell-final rows before it. -/
def Trace.cellIdx (t : Trace) : ℕ → ℕ
  | 0 => 0
  | r + 1 => if t.row r Col.is_cell_final = 1 then t.cellIdx r + 1 else t.cellIdx r

namespace Trace

variable (t : Trace)

@[simp] theorem stepIdx_zero : t.stepIdx 0 = 0 := rfl
@[simp] theorem cellIdx_zero : t.cellIdx 0 = 0 := rfl

theorem stepIdx_succ_final {r : ℕ} (h : t.row r Col.is_cell_final = 1) : t.stepIdx (r + 1) = 0 := by
  simp [stepIdx, h]

theorem cellIdx_succ_final {r : ℕ} (h : t.row r Col.is_cell_final = 1) :
    t.cellIdx (r + 1) = t.cellIdx r + 1 := by
  simp [cellIdx, h]

theorem stepIdx_succ_not_final {r : ℕ} (h : t.row r Col.is_cell_final ≠ 1) :
    t.stepIdx (r + 1) = t.stepIdx r + 1 := by
  simp [stepIdx, h]

theorem cellIdx_succ_not_final {r : ℕ} (h : t.row r Col.is_cell_final ≠ 1) :
    t.cellIdx (r + 1) = t.cellIdx r := by
  simp [cellIdx, h]

theorem stepIdx_le (r : ℕ) : t.stepIdx r ≤ r := by
  induction r with
  | zero => simp
  | succ r ih =>
    by_cases h : t.row r Col.is_cell_final = 1
    · rw [t.stepIdx_succ_final h]; omega
    · rw [t.stepIdx_succ_not_final h]; omega

theorem cellIdx_le (r : ℕ) : t.cellIdx r ≤ r := by
  induction r with
  | zero => simp
  | succ r ih =>
    by_cases h : t.row r Col.is_cell_final = 1
    · rw [t.cellIdx_succ_final h]; omega
    · rw [t.cellIdx_succ_not_final h]; omega

/-- A row with a positive step index has a non-final predecessor in the same cell. -/
theorem of_stepIdx_pos {q : ℕ} (hq : 0 < t.stepIdx q) :
    ∃ q0, q = q0 + 1 ∧ t.row q0 Col.is_cell_final ≠ 1
      ∧ t.stepIdx q = t.stepIdx q0 + 1 ∧ t.cellIdx q = t.cellIdx q0 := by
  cases q with
  | zero => simp at hq
  | succ q0 =>
    have hnf : t.row q0 Col.is_cell_final ≠ 1 := by
      intro h; rw [t.stepIdx_succ_final h] at hq; omega
    exact ⟨q0, rfl, hnf, t.stepIdx_succ_not_final hnf, t.cellIdx_succ_not_final hnf⟩

/-- Walking back `s'` rows inside the cell: the step index drops by `s'`, the cell index is
unchanged. -/
theorem stepIdx_sub (r : ℕ) : ∀ s' ≤ t.stepIdx r,
    t.stepIdx (r - s') = t.stepIdx r - s' ∧ t.cellIdx (r - s') = t.cellIdx r := by
  intro s' hs'
  induction s' with
  | zero => simp
  | succ s' ih =>
    obtain ⟨ih1, ih2⟩ := ih (by omega)
    obtain ⟨q0, hq0, _, h1, h2⟩ := t.of_stepIdx_pos (q := r - s') (by omega)
    have : r - (s' + 1) = q0 := by omega
    rw [this]
    exact ⟨by omega, by rw [← h2, ih2]⟩

/-- The rows `r - stepIdx r, …, r - 1` are not cell-final. -/
theorem not_final_of_mem_cell (r j : ℕ) (hj1 : r - t.stepIdx r ≤ j) (hj2 : j < r) :
    t.row j Col.is_cell_final ≠ 1 := by
  have hle := t.stepIdx_le r
  have h := (t.stepIdx_sub r (r - j - 1) (by omega)).1
  obtain ⟨q0, hq0, hnf, _, _⟩ := t.of_stepIdx_pos (q := r - (r - j - 1)) (by omega)
  have : q0 = j := by omega
  rwa [← this]

/-- The first row of the cell of `r` is row 0 or follows a cell-final row. -/
theorem cell_start (r : ℕ) :
    r - t.stepIdx r = 0 ∨ ∃ q0, r - t.stepIdx r = q0 + 1 ∧ t.row q0 Col.is_cell_final = 1 := by
  have h := (t.stepIdx_sub r (t.stepIdx r) le_rfl).1
  rw [Nat.sub_self] at h
  rcases hq : r - t.stepIdx r with _ | q0
  · exact Or.inl rfl
  · refine Or.inr ⟨q0, rfl, ?_⟩
    by_contra hnf
    rw [hq, t.stepIdx_succ_not_final hnf] at h
    omega

end Trace

end TensixFormal
