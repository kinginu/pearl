import TensixFormal.RowSound

/-!
# The accumulator invariant over the rows of a cell

Row `r` (live, step `s` of its cell) performs the specification's steps `2s` and `2s+1` on the
cell's operand vectors: its incoming accumulator is `cellPrefix (2s)`, its two step outputs are
`cellPrefix (2s+1)` and `cellPrefix (2s+2)`. Induction over the rows: the incoming accumulator is
`+0` at a cell start (first-row constraints at row 0, MT12 after a cell-final row) and the
previous row's step-1 output inside a cell (MT12).
-/

namespace TensixFormal

open Air

/-- `Spec.lane` reads only the first 8 positions of its vectors. -/
theorem lane_congr {a b a' b' : ℕ → ℕ} (h : ∀ j < 8, a j = a' j ∧ b j = b' j) :
    Spec.lane a b = Spec.lane a' b' := by
  have hR : Spec.laneRejects a b = Spec.laneRejects a' b' := by
    unfold Spec.laneRejects
    rw [List.any_eq, List.any_eq]
    congr 1
    apply propext
    constructor <;> rintro ⟨x, hx, hp⟩ <;> refine ⟨x, hx, ?_⟩ <;>
      obtain ⟨h1, h2⟩ := h x (List.mem_range.1 hx)
    · rwa [← h1, ← h2]
    · rwa [h1, h2]
  have hP : Spec.laneProducts a b = Spec.laneProducts a' b' := by
    unfold Spec.laneProducts
    exact List.filterMap_congr fun x hx => by
      obtain ⟨h1, h2⟩ := h x (List.mem_range.1 hx)
      rw [h1, h2]
  unfold Spec.lane Spec.laneMax
  rw [hR, hP]

/-- One live row, given the operand codes it holds and its incoming accumulator: its two steps
are the specification's steps `2s` and `2s+1`, and its lanes are the specification's lanes. -/
theorem row_steps {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (a b : ℕ → ℕ) (s : ℕ)
    (hA : ∀ u < 32, codeA lv u = a (32 * s + u)) (hB : ∀ u < 32, codeB lv u = b (32 * s + u))
    (acc0 : ℕ) (h0 : Spec.cellPrefix a b (2 * s) = some acc0)
    (hacc : AccRep (lv 223) (lv 224) (lv 225) acc0) :
    ∃ acc1 acc2 : ℕ,
      Spec.cellPrefix a b (2 * s + 1) = some acc1
        ∧ AccRep (lv (colStep 0).outSign) (lv (colStep 0).outExponent)
            (lv (colStep 0).outSignificand) acc1
      ∧ Spec.cellPrefix a b (2 * s + 2) = some acc2
        ∧ AccRep (lv (colStep 1).outSign) (lv (colStep 1).outExponent)
            (lv (colStep 1).outSignificand) acc2
      ∧ (lv (colStep 0).sumIsZero = 1 ↔ acc1 = 0) ∧ (lv (colStep 1).sumIsZero = 1 ↔ acc2 = 0)
      ∧ ∀ l < 4, ∃ L : Spec.Lane,
          Spec.lane (fun x => a (32 * s + 8 * l + x)) (fun x => b (32 * s + 8 * l + x)) = some L
            ∧ LaneCensusRep lv l L := by
  have conv : ∀ l < 4, ∀ L : Spec.Lane,
      Spec.lane (fun j => codeA lv (8 * l + j)) (fun j => codeB lv (8 * l + j)) = some L →
      ∀ a' b' : ℕ → ℕ, (∀ j < 8, a' j = a (32 * s + 8 * l + j) ∧ b' j = b (32 * s + 8 * l + j)) →
        Spec.lane a' b' = some L := by
    intro l hl L hLl a' b' hab
    rw [← hLl]
    apply lane_congr
    intro j hj
    rw [(hab j hj).1, (hab j hj).2, hA _ (by omega), hB _ (by omega), Nat.add_assoc]
    exact ⟨rfl, rfl⟩
  obtain ⟨-, L0, hl0, hr0, -⟩ := lane_sound lv nv pi hC hL 0 (by norm_num)
  obtain ⟨-, L1, hl1, hr1, -⟩ := lane_sound lv nv pi hC hL 1 (by norm_num)
  obtain ⟨-, L2, hl2, hr2, -⟩ := lane_sound lv nv pi hC hL 2 (by norm_num)
  obtain ⟨-, L3, hl3, hr3, -⟩ := lane_sound lv nv pi hC hL 3 (by norm_num)
  have e0 := conv 0 (by norm_num) L0 hl0 (fun j => a (16 * (2 * s) + j)) (fun j => b (16 * (2 * s) + j))
    (fun j _ => ⟨by congr 1; omega, by congr 1; omega⟩)
  have e1 := conv 1 (by norm_num) L1 hl1 (fun j => a (16 * (2 * s) + (8 + j)))
    (fun j => b (16 * (2 * s) + (8 + j))) (fun j _ => ⟨by congr 1; omega, by congr 1; omega⟩)
  have e2 := conv 2 (by norm_num) L2 hl2 (fun j => a (16 * (2 * s + 1) + j))
    (fun j => b (16 * (2 * s + 1) + j)) (fun j _ => ⟨by congr 1; omega, by congr 1; omega⟩)
  have e3 := conv 3 (by norm_num) L3 hl3 (fun j => a (16 * (2 * s + 1) + (8 + j)))
    (fun j => b (16 * (2 * s + 1) + (8 + j))) (fun j _ => ⟨by congr 1; omega, by congr 1; omega⟩)
  obtain ⟨o0, z0, i0⟩ := step_sound lv nv pi hC hL 0 (by norm_num) L0 L1 hr0 hr1 acc0
    (by simpa [stepInSign, stepInExponent, stepInSignificand] using hacc)
  obtain ⟨o1, z1, i1⟩ := step_sound lv nv pi hC hL 1 (by norm_num) L2 L3 hr2 hr3
    (Spec.stepCore acc0 L0 L1)
    (by simpa [stepInSign, stepInExponent, stepInSignificand] using o0)
  have p1 : Spec.cellPrefix a b (2 * s + 1) = some (Spec.stepCore acc0 L0 L1) := by
    simp only [Spec.cellPrefix, h0, Spec.step, e0, e1, Option.bind_eq_bind, Option.bind_some]
    rfl
  have p2 : Spec.cellPrefix a b (2 * s + 2) =
      some (Spec.stepCore (Spec.stepCore acc0 L0 L1) L2 L3) := by
    show Spec.cellPrefix a b (2 * s + 1 + 1) = _
    simp only [Spec.cellPrefix] at p1 ⊢
    rw [p1]
    simp only [Spec.step, e2, e3, Option.bind_eq_bind, Option.bind_some]
    rfl
  refine ⟨_, _, p1, o0, p2, o1, i0, i1, ?_⟩
  intro l hl
  obtain ⟨-, L, hl', -, hcen⟩ := lane_sound lv nv pi hC hL l hl
  exact ⟨L, conv l hl L hl' _ _ fun j _ => ⟨rfl, rfl⟩, hcen⟩

/-! ## MT12 over the trace -/

/-- MT12 (constraints 130 to 132, every row) between row `r` and row `r + 1 < n`: the next
row's incoming accumulator is step 1's output, or `+0` after a cell-final row. -/
theorem acc_chain {t : Trace} {pi : Row Fp} (hC : t.SatisfiesConstraints pi) {r : ℕ}
    (hr : r + 1 < t.n) :
    t.row (r + 1) 223 = (1 - t.row r 0) * t.row r (colStep 1).outSign
      ∧ t.row (r + 1) 224 = (1 - t.row r 0) * t.row r (colStep 1).outExponent
      ∧ t.row (r + 1) 225 = (1 - t.row r 0) * t.row r (colStep 1).outSignificand := by
  have hR := t.rowConstraints hC (r := r) (by omega)
  rw [Trace.next_of_lt hr] at hR
  have c0 := hR 130 (by decide) rfl
  have c1 := hR 131 (by decide) rfl
  have c2 := hR 132 (by decide) rfl
  rw [Air.constraint_at_130] at c0; unfold Air.constraint_130 at c0
  rw [Air.constraint_at_131] at c1; unfold Air.constraint_131 at c1
  rw [Air.constraint_at_132] at c2; unfold Air.constraint_132 at c2
  refine ⟨?_, ?_, ?_⟩ <;> simp only [colStep] <;> norm_num
  · linear_combination c0
  · linear_combination c1
  · linear_combination c2

/-- The first-row constraints 133 to 135: row 0 starts from `+0`. -/
theorem acc_first {t : Trace} {pi : Row Fp} (hC : t.SatisfiesConstraints pi) (hn : 0 < t.n) :
    t.row 0 223 = 0 ∧ t.row 0 224 = 0 ∧ t.row 0 225 = 0 := by
  have c0 := hC 0 hn 133 (by decide) rfl
  have c1 := hC 0 hn 134 (by decide) rfl
  have c2 := hC 0 hn 135 (by decide) rfl
  rw [Air.constraint_at_133] at c0; unfold Air.constraint_133 at c0
  rw [Air.constraint_at_134] at c1; unfold Air.constraint_134 at c1
  rw [Air.constraint_at_135] at c2; unfold Air.constraint_135 at c2
  exact ⟨c0, c1, c2⟩

theorem accRep_zero : AccRep 0 0 0 0 := Or.inl ⟨rfl, rfl, rfl, rfl⟩

/-- **Cell invariant.** On every live row `r` (cell `c`, step `s`, `i = c / w`, `j = c % w`,
`k = 32·rpc`), with `a`, `b` the cell's operand vectors (row `i` of A, row `j` of B, read from the
committed codes): the row's incoming accumulator is `cellPrefix a b (2s)`, its step outputs are
`cellPrefix a b (2s+1)` and `cellPrefix a b (2s+2)`, each represented by the step's output
columns, the zero flags say whether they are `+0`, and its four lanes are the specification's
lanes of positions `32s … 32s+31`. -/
theorem cell_invariant (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi) :
    ∀ r < t.n, t.row r Col.is_padding = 0 →
      ∃ acc0 acc1 acc2 : ℕ,
        Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
            (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
            (2 * t.stepIdx r) = some acc0
          ∧ AccRep (t.row r 223) (t.row r 224) (t.row r 225) acc0
        ∧ Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
            (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
            (2 * t.stepIdx r + 1) = some acc1
          ∧ AccRep (t.row r (colStep 0).outSign) (t.row r (colStep 0).outExponent)
              (t.row r (colStep 0).outSignificand) acc1
        ∧ Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
            (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
            (2 * t.stepIdx r + 2) = some acc2
          ∧ AccRep (t.row r (colStep 1).outSign) (t.row r (colStep 1).outExponent)
              (t.row r (colStep 1).outSignificand) acc2
        ∧ (t.row r (colStep 0).sumIsZero = 1 ↔ acc1 = 0)
        ∧ (t.row r (colStep 1).sumIsZero = 1 ↔ acc2 = 0)
        ∧ ∀ l < 4, ∃ L : Spec.Lane,
            Spec.lane (fun x => code (t.cellIdx r / w * (32 * rpc) + (32 * t.stepIdx r + 8 * l + x)))
                (fun x => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc)
                  + (32 * t.stepIdx r + 8 * l + x))) = some L
              ∧ LaneCensusRep (t.row r) l L := by
  have hS := schedule_sound t pi h w rpc hrpc hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hC
  -- the row's steps, once its incoming accumulator is known
  have fin : ∀ r < t.n, t.row r Col.is_padding = 0 → ∀ acc0 : ℕ,
      Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
          (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
          (2 * t.stepIdx r) = some acc0 →
      AccRep (t.row r 223) (t.row r 224) (t.row r 225) acc0 →
      ∃ acc1 acc2 : ℕ,
        Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
            (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
            (2 * t.stepIdx r + 1) = some acc1
          ∧ AccRep (t.row r (colStep 0).outSign) (t.row r (colStep 0).outExponent)
              (t.row r (colStep 0).outSignificand) acc1
        ∧ Spec.cellPrefix (fun u => code (t.cellIdx r / w * (32 * rpc) + u))
            (fun u => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + u))
            (2 * t.stepIdx r + 2) = some acc2
          ∧ AccRep (t.row r (colStep 1).outSign) (t.row r (colStep 1).outExponent)
              (t.row r (colStep 1).outSignificand) acc2
        ∧ (t.row r (colStep 0).sumIsZero = 1 ↔ acc1 = 0)
        ∧ (t.row r (colStep 1).sumIsZero = 1 ↔ acc2 = 0)
        ∧ ∀ l < 4, ∃ L : Spec.Lane,
            Spec.lane (fun x => code (t.cellIdx r / w * (32 * rpc) + (32 * t.stepIdx r + 8 * l + x)))
                (fun x => code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc)
                  + (32 * t.stepIdx r + 8 * l + x))) = some L
              ∧ LaneCensusRep (t.row r) l L := by
    intro r hr hp acc0 h0 hacc
    obtain ⟨-, -, -, hb⟩ := operand_binding h w rpc hrpc code lam hbytes t pi hpi0 hpi1 hpi2 hpi3
      hn hrpcP hhw hsize hC hL hOp r hr hp
    exact row_steps (t.rowConstraints hC hr) (t.rowLookups hL hr) _ _ (t.stepIdx r)
      (fun u hu => by rw [(hb u hu).1, Nat.add_assoc])
      (fun u hu => by rw [(hb u hu).2.1, Nat.add_assoc]) acc0 h0 hacc
  intro r
  induction r with
  | zero =>
    intro hr hp
    obtain ⟨a0, a1, a2⟩ := acc_first hC hr
    obtain ⟨acc1, acc2, rest⟩ := fin 0 hr hp 0 (by simp [Spec.cellPrefix])
      (by rw [a0, a1, a2]; exact accRep_zero)
    exact ⟨0, acc1, acc2, by simp [Spec.cellPrefix], by rw [a0, a1, a2]; exact accRep_zero, rest⟩
  | succ r ih =>
    intro hr hp
    obtain ⟨c0, c1, c2⟩ := acc_chain hC hr
    by_cases hf : t.row r Col.is_cell_final = 1
    · have hst : t.stepIdx (r + 1) = 0 := t.stepIdx_succ_final hf
      have hf0 : t.row r 0 = 1 := hf
      rw [hf0, sub_self, zero_mul] at c0 c1 c2
      have h0 : Spec.cellPrefix (fun u => code (t.cellIdx (r + 1) / w * (32 * rpc) + u))
          (fun u => code (h * (32 * rpc) + t.cellIdx (r + 1) % w * (32 * rpc) + u))
          (2 * t.stepIdx (r + 1)) = some 0 := by
        rw [hst]; rfl
      have hacc : AccRep (t.row (r + 1) 223) (t.row (r + 1) 224) (t.row (r + 1) 225) 0 := by
        rw [c0, c1, c2]; exact accRep_zero
      obtain ⟨acc1, acc2, rest⟩ := fin (r + 1) hr hp 0 h0 hacc
      exact ⟨0, acc1, acc2, h0, hacc, rest⟩
    · have hSr := hS r (by omega)
      have hpr : t.row r Col.is_padding = 0 := by
        rcases hSr.padding_bool with h0 | h1
        · exact h0
        · exact absurd (hSr.padding_cell h1).1 hf
      have hf0 : t.row r 0 = 0 := hSr.final_bool.resolve_right hf
      rw [hf0, sub_zero, one_mul] at c0 c1 c2
      have hst : t.stepIdx (r + 1) = t.stepIdx r + 1 := t.stepIdx_succ_not_final hf
      have hci : t.cellIdx (r + 1) = t.cellIdx r := t.cellIdx_succ_not_final hf
      obtain ⟨-, -, acc2, -, -, -, -, p2, o2, -⟩ := ih (by omega) hpr
      have h0 : Spec.cellPrefix (fun u => code (t.cellIdx (r + 1) / w * (32 * rpc) + u))
          (fun u => code (h * (32 * rpc) + t.cellIdx (r + 1) % w * (32 * rpc) + u))
          (2 * t.stepIdx (r + 1)) = some acc2 := by
        rw [hst, hci, show 2 * (t.stepIdx r + 1) = 2 * t.stepIdx r + 2 by ring]; exact p2
      have hacc : AccRep (t.row (r + 1) 223) (t.row (r + 1) 224) (t.row (r + 1) 225) acc2 := by
        rw [c0, c1, c2]; exact o2
      obtain ⟨acc1', acc2', rest⟩ := fin (r + 1) hr hp acc2 h0 hacc
      exact ⟨acc2, acc1', acc2', h0, hacc, rest⟩

end TensixFormal
