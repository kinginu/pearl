import TensixFormal.CellSound

/-!
# The value part of the soundness theorem

Every tuple the table exports on the cell-result channel carries, for its cell `(i, j)`, the
specification's `CELL` of row `i` of A and row `j` of B, read from the committed operands.
-/

namespace TensixFormal

open Air

/-- MT13 (constraint 136) with the two RC16 limb checks (lookups 94, 95) and the zero flag's
bit constraint (113), on a cell-final row: the limbs are the word the step-1 output represents. -/
theorem cell_word {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (hf : lv Col.is_cell_final = 1) (acc : ℕ)
    (hrep : AccRep (lv (colStep 1).outSign) (lv (colStep 1).outExponent)
      (lv (colStep 1).outSignificand) acc)
    (hz : lv (colStep 1).sumIsZero = 1 ↔ acc = 0) :
    acc < 2 ^ 32 ∧ lv 274 = ((acc % 65536 : ℕ) : Fp) ∧ lv 275 = ((acc / 65536 : ℕ) : Fp) := by
  have c136 := hC 136 (by decide) rfl
  have c113 := hC 113 (by decide) rfl
  rw [Air.constraint_at_136] at c136; unfold Air.constraint_136 at c136
  rw [Air.constraint_at_113] at c113; unfold Air.constraint_113 at c113
  have l94 := hL 94 (by decide)
  have l95 := hL 95 (by decide)
  rw [Air.lookup_at_94] at l94
  rw [Air.lookup_at_95] at l95
  simp only [Air.lookup_94, Air.lookup_95, Air.Lookup.Holds, InTable, forall_const] at l94 l95
  obtain ⟨lo, hlo, elo⟩ := l94
  obtain ⟨hi, hhi, ehi⟩ := l95
  have hf0 : lv 0 = 1 := hf
  simp only [colStep, Nat.reduceMul, Nat.reduceAdd] at hrep hz
  rw [hf0] at c136
  -- the limbs recompose to the word, as naturals
  suffices hw : acc < 2 ^ 32 ∧ ((lo + 65536 * hi : ℕ) : Fp) = (acc : Fp) by
    obtain ⟨hlt, hcast⟩ := hw
    have heq : lo + 65536 * hi = acc :=
      natCast_inj_lt (by unfold glP; omega) (by unfold glP; omega) hcast
    refine ⟨hlt, ?_, ?_⟩
    · rw [elo]; congr 1; omega
    · rw [ehi]; congr 1; omega
  rcases hrep with ⟨hs, he, hm, hacc⟩ | ⟨s, R, m, hs1, hR1, hR2, hm1, hm2, hs, he, hm, hacc⟩
  · have hz1 : lv 260 = 1 := hz.2 hacc
    subst hacc
    refine ⟨by norm_num, ?_⟩
    rw [hs, he, hm, hz1] at c136
    push_cast; rw [← elo, ← ehi]; linear_combination c136
  · have hpos : acc ≠ 0 := by rw [hacc]; omega
    have hz0 : lv 260 = 0 := by
      rcases mul_eq_zero.1 (show lv 260 * (lv 260 - 1) = 0 by linear_combination c113) with h | h
      · exact h
      · exact absurd (hz.1 (by linear_combination h)) hpos
    have hlt : acc < 2 ^ 32 := by rw [hacc]; interval_cases s <;> omega
    refine ⟨hlt, ?_⟩
    rw [hs, he, hm, hz0] at c136
    have hcast : (acc : Fp) = (s : Fp) * 2147483648 + (R : Fp) * 8388608 + (m : Fp) - 8388608 := by
      rw [hacc, Nat.cast_add, Nat.cast_add, Nat.cast_sub hm1]; push_cast; ring
    rw [hcast]; push_cast; rw [← elo, ← ehi]; linear_combination c136

/-- **Value soundness of the Tensix matmul AIR.** For every trace satisfying all constraints,
all lookups and the operand channel on every row, with public inputs `[rpc, w, h·w, h·32·rpc]`:
every exported tuple is the cell `(i, j)` of row `r`, exported on its last step, and its two
limbs are the 16-bit halves of `CELL(A[i, ·], B[j, ·])` of the specification, the operands being
the committed codes (`k = 32·rpc`). Size hypotheses: those of the schedule (`n`, `rpc`, `h·w`
below the modulus) and `h·k + w·k ≤ p` for the flat operand indices. -/
theorem matmul_tensix_value_sound (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi) :
    ∀ r < t.n, Exports (t.row r) (t.row (t.next r)) pi →
      ∃ i j : ℕ, i < h ∧ j < w ∧ exportedKey (t.row r) (t.row (t.next r)) pi = ((i * w + j : ℕ) : Fp)
        ∧ t.cellIdx r = i * w + j ∧ t.stepIdx r + 1 = rpc
        ∧ ∃ word : ℕ, Spec.cell (32 * rpc) (fun u => code (i * (32 * rpc) + u))
              (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u)) = some word
            ∧ word < 2 ^ 32
            ∧ exportedWordLo (t.row r) (t.row (t.next r)) pi = ((word % 65536 : ℕ) : Fp)
            ∧ exportedWordHi (t.row r) (t.row (t.next r)) pi = ((word / 65536 : ℕ) : Fp) := by
  intro r hr hex
  have hS := schedule_sound t pi h w rpc hrpc hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hC r hr
  have hex' : t.row r 0 * (1 - t.row r 1) = 1 := hex
  have hf : t.row r Col.is_cell_final = 1 := by
    rcases hS.final_bool with h0 | h1
    · exfalso; have h0' : t.row r 0 = 0 := h0; rw [h0', zero_mul] at hex'; exact zero_ne_one hex'
    · exact h1
  have hp : t.row r Col.is_padding = 0 := by
    rcases hS.padding_bool with h0 | h1
    · exact h0
    · exfalso; have h1' : t.row r 1 = 1 := h1; rw [h1', sub_self, mul_zero] at hex'
      exact zero_ne_one hex'
  obtain ⟨hi, hj, -, -⟩ := operand_binding h w rpc hrpc code lam hbytes t pi hpi0 hpi1 hpi2 hpi3
    hn hrpcP hhw hsize hC hL hOp r hr hp
  have hlast : t.stepIdx r + 1 = rpc := (hS.final_iff hp).1 hf
  have hcw : t.cellIdx r / w * w + t.cellIdx r % w = t.cellIdx r := Nat.div_add_mod' _ _
  obtain ⟨-, -, acc2, -, -, -, -, p2, o2, -, z2, -⟩ := cell_invariant h w rpc hrpc code lam hbytes
    t pi hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hsize hC hL hOp r hr hp
  obtain ⟨hlt, hlo, hhi⟩ := cell_word (t.rowConstraints hC hr) (t.rowLookups hL hr) hf acc2 o2 z2
  refine ⟨t.cellIdx r / w, t.cellIdx r % w, hi, hj, ?_, hcw.symm, hlast, acc2, ?_, hlt, hlo, hhi⟩
  · show t.row r 5 + t.row r 4 * pi 1 = _
    rw [show t.row r 5 = _ from hS.out_col, show t.row r 4 = _ from hS.out_row, hpi1]
    push_cast; ring
  · unfold Spec.cell
    rw [show 32 * rpc / 16 = 2 * t.stepIdx r + 2 by omega]
    exact p2

end TensixFormal
