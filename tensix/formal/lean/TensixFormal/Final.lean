import TensixFormal.CensusCell

/-!
# The soundness theorem: value and census

The census half walks the rows `r − s, …, r` of the exporting row's cell (`s = stepIdx r`):
`cell_skips` accumulates the set skip flags of these rows (MT16), `e_cell` is constant across
them (MT14), and by `census_cell_row` and `not_skippable` every summand the specification calls
skippable has its flag set, so the specification's count is at most the exported one.
-/

namespace TensixFormal

open Air

/-- The number of set skip flags of a row. -/
def skipCount (lv : Row Fp) : ℕ := ((Finset.range 32).filter (fun p => lv (342 + p) = 1)).card

/-- **Census soundness of one exported cell.** For an exporting row `r` of cell `i·w + j`
(`j < w`), the exported skip count is a natural `n ≤ k` and the specification's census count of
the cell is at most `n` (`k = 32·rpc`, operands and lambdas read from the committed data). -/
theorem census_sound (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (hlam : ∀ m, lam m < 65536) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi)
    (r : ℕ) (hr : r < t.n) (hex : Exports (t.row r) (t.row (t.next r)) pi)
    (i j : ℕ) (hj : j < w) (hcell : t.cellIdx r = i * w + j) :
    ∃ n : ℕ, exportedSkips (t.row r) (t.row (t.next r)) pi = (n : Fp) ∧ n ≤ 32 * rpc
      ∧ Spec.censusSkips (32 * rpc) (fun u => code (i * (32 * rpc) + u))
          (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u))
          (fun u => lam (i * (32 * rpc) + u))
          (fun u => lam (h * (32 * rpc) + j * (32 * rpc) + u)) ≤ n := by
  set a : ℕ → ℕ := fun u => code (i * (32 * rpc) + u) with ha
  set b : ℕ → ℕ := fun u => code (h * (32 * rpc) + j * (32 * rpc) + u) with hb
  set lamA : ℕ → ℕ := fun u => lam (i * (32 * rpc) + u) with hla
  set lamB : ℕ → ℕ := fun u => lam (h * (32 * rpc) + j * (32 * rpc) + u) with hlb
  have hS := schedule_sound t pi h w rpc hrpc hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hC
  -- the exporting row is final and live (as in `matmul_tensix_value_sound`)
  have hSr := hS r hr
  have hex' : t.row r 0 * (1 - t.row r 1) = 1 := hex
  have hf : t.row r Col.is_cell_final = 1 := by
    rcases hSr.final_bool with h0 | h1
    · exfalso; have h0' : t.row r 0 = 0 := h0; rw [h0', zero_mul] at hex'; exact zero_ne_one hex'
    · exact h1
  have hp : t.row r Col.is_padding = 0 := by
    rcases hSr.padding_bool with h0 | h1
    · exact h0
    · exfalso; have h1' : t.row r 1 = 1 := h1; rw [h1', sub_self, mul_zero] at hex'
      exact zero_ne_one hex'
  have hlast : t.stepIdx r + 1 = rpc := (hSr.final_iff hp).1 hf
  have hsr : t.stepIdx r ≤ r := t.stepIdx_le r
  have hw : 0 < w := by omega
  have hci : t.cellIdx r / w = i := by
    rw [hcell, Nat.add_comm, Nat.add_mul_div_right _ _ hw, Nat.div_eq_of_lt hj, zero_add]
  have hcj : t.cellIdx r % w = j := by
    rw [hcell, Nat.add_comm, Nat.add_mul_mod_self_right, Nat.mod_eq_of_lt hj]
  set s := t.stepIdx r with hs
  -- the rows `r - s + d`, `d ≤ s`, of the cell
  have hrow : ∀ d ≤ s, t.stepIdx (r - s + d) = d ∧ t.cellIdx (r - s + d) = t.cellIdx r := by
    intro d hd
    obtain ⟨h1, h2⟩ := t.stepIdx_sub r (s - d) (by omega)
    rw [show r - (s - d) = r - s + d by omega] at h1 h2
    exact ⟨by rw [h1]; omega, h2⟩
  have hnf : ∀ d < s, t.row (r - s + d) Col.is_cell_final = 0 := by
    intro d hd
    have h := t.not_final_of_mem_cell r (r - s + d) (by omega) (by omega)
    exact ((hS _ (by omega)).final_bool).resolve_right h
  have hlive : ∀ d ≤ s, t.row (r - s + d) Col.is_padding = 0 := by
    intro d hd
    rcases Nat.lt_or_ge d s with hd' | hd'
    · have h := t.not_final_of_mem_cell r (r - s + d) (by omega) (by omega)
      rcases (hS (r - s + d) (by omega)).padding_bool with h0 | h1
      · exact h0
      · exact absurd ((hS (r - s + d) (by omega)).padding_cell h1).1 h
    · rw [show r - s + d = r by omega]; exact hp
  have hnext : ∀ d < s, t.next (r - s + d) = r - s + d + 1 := fun d hd =>
    Trace.next_of_lt (by omega)
  -- (1) `cell_skips` counts the set flags of the cell's rows so far (MT16)
  have hcount : ∀ d ≤ s, t.row (r - s + d) 374
      = ((∑ d' ∈ Finset.range (d + 1), skipCount (t.row (r - s + d')) : ℕ) : Fp) := by
    intro d hd
    induction d with
    | zero =>
      simp only [zero_add, Finset.sum_range_one, add_zero]
      have hR := t.rowConstraints hC (r := r - s) (by omega)
      rw [skipCount, ← skip_sum_eq_card_of_row _ _ _ hR]
      rcases t.cell_start r with h0 | ⟨q0, hq0, hfq⟩
      · rw [h0]
        exact skips_first_row _ _ _ (hC 0 (by omega) 240 (by decide) (by rw [kind_240]; rfl))
      · rw [hq0]
        have hR0 := t.rowConstraints hC (r := q0) (by omega)
        rw [Trace.next_of_lt (by omega)] at hR0
        exact skips_next_reset _ _ _ hR0 hfq
    | succ d ih =>
      rw [Finset.sum_range_succ, Nat.cast_add, ← ih (by omega)]
      have hR0 := t.rowConstraints hC (r := r - s + d) (by omega)
      rw [hnext d (by omega)] at hR0
      have hR1 := t.rowConstraints hC (r := r - s + (d + 1)) (by omega)
      rw [skipCount, ← skip_sum_eq_card_of_row _ _ _ hR1]
      exact skips_next_step _ _ _ hR0 (hnf d (by omega))
  -- (2) `e_cell` is constant across the cell (MT14)
  have hEc : ∀ d ≤ s, t.row (r - s + d) 276 = t.row (r - s) 276 := by
    intro d hd
    induction d with
    | zero => rfl
    | succ d ih =>
      have hR0 := t.rowConstraints hC (r := r - s + d) (by omega)
      rw [hnext d (by omega)] at hR0
      rw [← ih (by omega)]
      exact ecell_next _ _ _ hR0 (hnf d (by omega))
  -- (3) the census facts of every row of the cell
  have hfacts : ∀ d ≤ s, ∃ E : ℕ, t.row (r - s + d) 276 = (E : Fp) ∧ E ≤ 411
      ∧ (∀ p < 32, Spec.prodMag a b (32 * d + p) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.prodMag a b (32 * d + p)) + 139 ≤ E)
      ∧ (∀ e < 2, Spec.accMag a b (2 * d + e + 1) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.accMag a b (2 * d + e + 1)) + 139 ≤ E)
      ∧ ∀ p < 32, (t.row (r - s + d) (342 + p) = 0 ∨ t.row (r - s + d) (342 + p) = 1)
          ∧ (t.row (r - s + d) (342 + p) = 0 → E = 0 ∨ ∃ G : ℕ, E ≤ G
              ∧ (∀ M, Spec.laneAnchor a b (4 * d + p / 8) = some M → M + 147 ≤ G)
              ∧ 128 * G + 45952 ≤ lamA (32 * d + p) + lamB (32 * d + p)) := by
    intro d hd
    obtain ⟨hsd, hcd⟩ := hrow d hd
    have hrd : r - s + d < t.n := by omega
    obtain ⟨-, -, -, hbind⟩ := operand_binding h w rpc hrpc code lam hbytes t pi hpi0 hpi1 hpi2
      hpi3 hn hrpcP hhw hsize hC hL hOp (r - s + d) hrd (hlive d hd)
    obtain ⟨-, acc1, acc2, -, -, p1, o1, p2, o2, z1, z2, hlanes⟩ := cell_invariant h w rpc hrpc
      code lam hbytes t pi hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hsize hC hL hOp (r - s + d) hrd
      (hlive d hd)
    rw [hsd, hcd, hci, hcj] at hbind p1 p2
    refine census_cell_row (t.rowConstraints hC hrd) (t.rowLookups hL hrd) a b lamA lamB
      (fun m => hlam _) (fun m => hlam _) d ?_ ?_ acc1 acc2 p1 o1 p2 o2 z1 z2
    · intro u hu
      obtain ⟨e1, e2, e3, e4⟩ := hbind u hu
      refine ⟨?_, ?_, ?_, ?_⟩
      · rw [e1, Nat.add_assoc]
      · rw [e2, Nat.add_assoc]
      · rw [e3, Nat.add_assoc]
      · rw [e4, Nat.add_assoc]
    · intro l hl
      obtain ⟨L, -, hL'⟩ := hlanes l hl
      exact ⟨L, hL'⟩
  obtain ⟨E, hE0, hE0le, -⟩ := hfacts 0 (Nat.zero_le _)
  have hfacts' : ∀ d ≤ s,
      (∀ p < 32, Spec.prodMag a b (32 * d + p) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.prodMag a b (32 * d + p)) + 139 ≤ E)
      ∧ (∀ e < 2, Spec.accMag a b (2 * d + e + 1) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.accMag a b (2 * d + e + 1)) + 139 ≤ E)
      ∧ ∀ p < 32, (t.row (r - s + d) (342 + p) = 0 ∨ t.row (r - s + d) (342 + p) = 1)
          ∧ (t.row (r - s + d) (342 + p) = 0 → E = 0 ∨ ∃ G : ℕ, E ≤ G
              ∧ (∀ M, Spec.laneAnchor a b (4 * d + p / 8) = some M → M + 147 ≤ G)
              ∧ 128 * G + 45952 ≤ lamA (32 * d + p) + lamB (32 * d + p)) := by
    intro d hd
    obtain ⟨Ed, hEd, hEdle, rest⟩ := hfacts d hd
    have : Ed = E := by
      apply natCast_inj_of_lt (by omega) (by omega)
      rw [← hEd, ← hE0, hEc d hd, Nat.add_zero]
    subst this
    exact rest
  -- (4) every skippable summand has its flag set
  have hP : ∀ u < 32 * rpc, Spec.prodMag a b u ≠ 0 →
      0 < E ∧ Int.log 2 (Spec.prodMag a b u) + 139 ≤ E := by
    intro u hu
    have := (hfacts' (u / 32) (by omega)).1 (u % 32) (Nat.mod_lt _ (by norm_num))
    rwa [Nat.div_add_mod] at this
  have hA : ∀ n < 32 * rpc / 16, Spec.accMag a b (n + 1) ≠ 0 →
      0 < E ∧ Int.log 2 (Spec.accMag a b (n + 1)) + 139 ≤ E := by
    intro n hn'
    have := (hfacts' (n / 2) (by omega)).2.1 (n % 2) (Nat.mod_lt _ (by norm_num))
    rwa [Nat.div_add_mod] at this
  have hab : ∀ v, a v < 256 ∧ b v < 256 := fun v => ⟨hbytes _, hbytes _⟩
  have hskip : ∀ u < 32 * rpc, Spec.skippable (32 * rpc) a b lamA lamB u →
      t.row (r - s + u / 32) (342 + u % 32) = 1 := by
    intro u hu hsk
    obtain ⟨hbit, hclr⟩ := (hfacts' (u / 32) (by omega)).2.2 (u % 32) (Nat.mod_lt _ (by norm_num))
    rcases hbit with h0 | h1
    · exfalso
      refine not_skippable rpc a b lamA lamB E hab hP hA u hu ?_ hsk
      rcases hclr h0 with hE | ⟨G, hEG, hG, hlamG⟩
      · exact Or.inl hE
      · right
        refine ⟨G, hEG, fun M hM => hG M ?_, ?_⟩
        · rwa [show 4 * (u / 32) + u % 32 / 8 = u / 8 by omega]
        · rwa [Nat.div_add_mod] at hlamG
    · exact h1
  -- (5) counting
  refine ⟨∑ d ∈ Finset.range (s + 1), skipCount (t.row (r - s + d)), ?_, ?_, ?_⟩
  · show t.row r 374 = _
    have := hcount s le_rfl
    rwa [show r - s + s = r by omega] at this
  · calc ∑ d ∈ Finset.range (s + 1), skipCount (t.row (r - s + d))
        ≤ ∑ d ∈ Finset.range (s + 1), 32 := Finset.sum_le_sum fun d _ => skip_card_le _
      _ = 32 * rpc := by simp; omega
  · unfold Spec.censusSkips
    rw [hlast]
    exact census_count rpc _ (fun d p => t.row (r - s + d) (342 + p) = 1) hskip

/-- **Soundness of the Tensix matmul AIR.** For every trace satisfying all constraints, all
lookups and the operand channel on every row, with public inputs `[rpc, w, h·w, h·32·rpc]`,
committed operand codes that are bytes and committed lambdas below `2^16`: every exported tuple
is the cell `(i, j)` of row `r`; its two limbs are the 16-bit halves of
`CELL(A[i, ·], B[j, ·])`; and its skip count is a natural `n ≤ k` at least the specification's
census count of the cell (`k = 32·rpc`). Size hypotheses as in `matmul_tensix_value_sound`. -/
theorem matmul_tensix_sound (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (hlam : ∀ m, lam m < 65536) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi) :
    ∀ r < t.n, Exports (t.row r) (t.row (t.next r)) pi →
      ∃ i j : ℕ, i < h ∧ j < w ∧ exportedKey (t.row r) (t.row (t.next r)) pi = ((i * w + j : ℕ) : Fp)
        ∧ (∃ word : ℕ, Spec.cell (32 * rpc) (fun u => code (i * (32 * rpc) + u))
              (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u)) = some word
            ∧ word < 2 ^ 32
            ∧ exportedWordLo (t.row r) (t.row (t.next r)) pi = ((word % 65536 : ℕ) : Fp)
            ∧ exportedWordHi (t.row r) (t.row (t.next r)) pi = ((word / 65536 : ℕ) : Fp))
        ∧ ∃ n : ℕ, exportedSkips (t.row r) (t.row (t.next r)) pi = (n : Fp) ∧ n ≤ 32 * rpc
            ∧ Spec.censusSkips (32 * rpc) (fun u => code (i * (32 * rpc) + u))
                (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u))
                (fun u => lam (i * (32 * rpc) + u))
                (fun u => lam (h * (32 * rpc) + j * (32 * rpc) + u)) ≤ n := by
  intro r hr hex
  obtain ⟨i, j, hi, hj, hkey, hcell, -, hval⟩ := matmul_tensix_value_sound h w rpc hrpc code lam
    hbytes t pi hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hsize hC hL hOp r hr hex
  exact ⟨i, j, hi, hj, hkey, hval, census_sound h w rpc hrpc code lam hbytes hlam t pi hpi0 hpi1
    hpi2 hpi3 hn hrpcP hhw hsize hC hL hOp r hr hex i j hj hcell⟩

end TensixFormal
