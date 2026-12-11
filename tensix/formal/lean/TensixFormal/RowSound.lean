import TensixFormal.Channels
import TensixFormal.Schedule
import TensixFormal.Lanes
import TensixFormal.Step

/-!
# Operand binding: which committed operands a live row holds

The operand channel sends, for each pair of a row's code columns, its flat element index and
the packed pair `code m + 256·code (m+1)`. With both sides bytes (the row's by `lane_sound`, the
committed ones by `OperandCodesAreBytes`) the pair determines both codes. The schedule supplies
the bases; together they identify the row's 32 codes and 32 lambdas of each side.
-/

namespace TensixFormal

open Air

/-! ## Shape of the extracted operand channel instances -/

theorem operandLooking_shape_a (lv nv pi : Row Fp) (q : ℕ) (hq : q < 16) :
    (operandLooking q lv nv pi).columns =
        [((2 * q : ℕ) : Fp) + 32 * lv 2 + lv 7, lv (11 + 2 * q) + 256 * lv (12 + 2 * q),
          lv (278 + 2 * q), lv (279 + 2 * q)]
      ∧ (operandLooking q lv nv pi).filter = 1 - lv 1 := by
  interval_cases q <;> refine ⟨?_, rfl⟩ <;> simp [operandLooking, operandLooking_0, operandLooking_1,
    operandLooking_2, operandLooking_3, operandLooking_4, operandLooking_5, operandLooking_6,
    operandLooking_7, operandLooking_8, operandLooking_9, operandLooking_10, operandLooking_11,
    operandLooking_12, operandLooking_13, operandLooking_14, operandLooking_15]

theorem operandLooking_shape_b (lv nv pi : Row Fp) (q : ℕ) (hq : q < 16) :
    (operandLooking (16 + q) lv nv pi).columns =
        [((2 * q : ℕ) : Fp) + 32 * lv 2 + lv 8, lv (43 + 2 * q) + 256 * lv (44 + 2 * q),
          lv (310 + 2 * q), lv (311 + 2 * q)]
      ∧ (operandLooking (16 + q) lv nv pi).filter = 1 - lv 1 := by
  interval_cases q <;> refine ⟨?_, rfl⟩ <;> simp [operandLooking, operandLooking_16,
    operandLooking_17, operandLooking_18, operandLooking_19, operandLooking_20, operandLooking_21,
    operandLooking_22, operandLooking_23, operandLooking_24, operandLooking_25, operandLooking_26,
    operandLooking_27, operandLooking_28, operandLooking_29, operandLooking_30, operandLooking_31]

/-! ## Byte facts -/

/-- All 64 code columns of a row satisfying the row constraints and lookups are bytes. -/
theorem codes_are_bytes {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi)
    (hL : RowLookups lv nv pi) (u : ℕ) (hu : u < 32) :
    codeA lv u < 256 ∧ codeB lv u < 256 := by
  have := (lane_sound lv nv pi hC hL (u / 8) (by omega)).1 (u % 8) (by omega)
  rwa [Nat.div_add_mod] at this

theorem natCast_val_eq (x : Fp) : ((x.val : ℕ) : Fp) = x := ZMod.natCast_zmod_val x

/-- A packed byte pair below the modulus determines both bytes. -/
theorem byte_pair_eq {x y x' y' : ℕ} (hx : x < 256) (hy : y < 256) (hx' : x' < 256)
    (hy' : y' < 256) (h : ((x + 256 * y : ℕ) : Fp) = ((x' + 256 * y' : ℕ) : Fp)) :
    x = x' ∧ y = y' := by
  have := natCast_inj_lt (by unfold glP; omega) (by unfold glP; omega) h
  omega

theorem lt_glP_of_pairIndex {H W K m : ℕ} (hm : OperandPairIndex H W K m) (hs : H * K + W * K ≤ glP) :
    m < glP := by
  rcases hm with ⟨_, h⟩ | ⟨h1, _, h2⟩ <;> omega

/-! ## One side of one row -/

/-- The channel instance `q` of a side pins its two codes and two lambdas, given the column
holding the element index base. Generic over the side's column offsets. -/
theorem operand_pair {H W K : ℕ} {code lam : ℕ → ℕ} (hbytes : OperandCodesAreBytes code)
    (hsize : H * K + W * K ≤ glP) {lv : Row Fp} {ch : Air.Channel Fp}
    (hch : ∃ m, OperandPairIndex H W K m ∧ ch.columns = operandTuple code lam m)
    (cBase cLam q base s : ℕ) (x y : ℕ) (hx : x < 256) (hy : y < 256)
    (hcols : ch.columns = [((2 * q : ℕ) : Fp) + 32 * lv 2 + lv cBase,
        (x : Fp) + 256 * (y : Fp), lv cLam, lv (cLam + 1)])
    (hs : lv 2 = (s : Fp)) (hb : lv cBase = (base : Fp)) (hlt : base + 32 * s + 2 * q < glP) :
    x = code (base + 32 * s + 2 * q) ∧ y = code (base + 32 * s + 2 * q + 1)
      ∧ lv cLam = (lam (base + 32 * s + 2 * q) : Fp)
      ∧ lv (cLam + 1) = (lam (base + 32 * s + 2 * q + 1) : Fp) := by
  obtain ⟨m, hm, hcm⟩ := hch
  rw [hcols] at hcm
  simp only [operandTuple, List.cons.injEq, and_true] at hcm
  obtain ⟨hkey, hcode, hl0, hl1⟩ := hcm
  have hmeq : m = base + 32 * s + 2 * q := by
    refine (natCast_inj_lt (lt_glP_of_pairIndex hm hsize) hlt ?_).symm.symm
    rw [← hkey, hs, hb]; push_cast; ring
  subst hmeq
  have := byte_pair_eq (x' := code (base + 32 * s + 2 * q)) (y' := code (base + 32 * s + 2 * q + 1))
    hx hy (hbytes _) (hbytes _) (by rw [← hcode]; push_cast; ring)
  exact ⟨this.1, this.2, hl0, hl1⟩

/-- **Operand binding, one row.** On a live row whose step index and bases are the naturals
`s`, `baseA`, `baseB` with all 32 element indices of each side below `H·K + W·K ≤ p`, the
row's codes and lambdas are the committed ones at `base + 32·s + u`. -/
theorem operand_binding_row {H W K : ℕ} {code lam : ℕ → ℕ} (hbytes : OperandCodesAreBytes code)
    (hsize : H * K + W * K ≤ glP) {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi)
    (hL : RowLookups lv nv pi) (hOp : OperandChannel H W K code lam lv nv pi)
    (s baseA baseB : ℕ) (hp : lv Col.is_padding = 0) (hs : lv Col.cell_step = (s : Fp))
    (hbA : lv Col.operand_index_base_a = (baseA : Fp))
    (hbB : lv Col.operand_index_base_b = (baseB : Fp))
    (hA : baseA + 32 * s + 32 ≤ H * K + W * K) (hB : baseB + 32 * s + 32 ≤ H * K + W * K) :
    ∀ u < 32, codeA lv u = code (baseA + 32 * s + u) ∧ codeB lv u = code (baseB + 32 * s + u)
      ∧ lv (278 + u) = (lam (baseA + 32 * s + u) : Fp)
      ∧ lv (310 + u) = (lam (baseB + 32 * s + u) : Fp) := by
  have hbyte := codes_are_bytes hC hL
  have hA' : ∀ q < 16, codeA lv (2 * q) = code (baseA + 32 * s + 2 * q)
      ∧ codeA lv (2 * q + 1) = code (baseA + 32 * s + 2 * q + 1)
      ∧ lv (278 + 2 * q) = (lam (baseA + 32 * s + 2 * q) : Fp)
      ∧ lv (278 + 2 * q + 1) = (lam (baseA + 32 * s + 2 * q + 1) : Fp) := by
    intro q hq
    obtain ⟨hcols, hfil⟩ := operandLooking_shape_a lv nv pi q hq
    have hch := hOp q (by unfold numOperandLooking; omega) (by rw [hfil, hp]; ring)
    refine operand_pair hbytes hsize hch 7 (278 + 2 * q) q baseA s
      (codeA lv (2 * q)) (codeA lv (2 * q + 1)) (hbyte _ (by omega)).1 (hbyte _ (by omega)).1
      ?_ hs hbA (by omega)
    rw [hcols]; unfold codeA
    rw [natCast_val_eq, natCast_val_eq]; ring_nf
  have hB' : ∀ q < 16, codeB lv (2 * q) = code (baseB + 32 * s + 2 * q)
      ∧ codeB lv (2 * q + 1) = code (baseB + 32 * s + 2 * q + 1)
      ∧ lv (310 + 2 * q) = (lam (baseB + 32 * s + 2 * q) : Fp)
      ∧ lv (310 + 2 * q + 1) = (lam (baseB + 32 * s + 2 * q + 1) : Fp) := by
    intro q hq
    obtain ⟨hcols, hfil⟩ := operandLooking_shape_b lv nv pi q hq
    have hch := hOp (16 + q) (by unfold numOperandLooking; omega) (by rw [hfil, hp]; ring)
    refine operand_pair hbytes hsize hch 8 (310 + 2 * q) q baseB s
      (codeB lv (2 * q)) (codeB lv (2 * q + 1)) (hbyte _ (by omega)).2 (hbyte _ (by omega)).2
      ?_ hs hbB (by omega)
    rw [hcols]; unfold codeB
    rw [natCast_val_eq, natCast_val_eq]; ring_nf
  intro u hu
  obtain ⟨q, rfl | rfl⟩ : ∃ q, u = 2 * q ∨ u = 2 * q + 1 := ⟨u / 2, by omega⟩
  · obtain ⟨a1, -, a3, -⟩ := hA' q (by omega)
    obtain ⟨b1, -, b3, -⟩ := hB' q (by omega)
    exact ⟨a1, b1, a3, b3⟩
  · obtain ⟨-, a2, -, a4⟩ := hA' q (by omega)
    obtain ⟨-, b2, -, b4⟩ := hB' q (by omega)
    refine ⟨by rw [a2]; congr 1, by rw [b2]; congr 1, by rw [← add_assoc, a4]; congr 2,
      by rw [← add_assoc, b4]; congr 2⟩

/-! ## The trace-level statement -/

/-- **Operand binding (operand channel and schedule).** On a live row `r` of a trace satisfying
the constraints, the lookups and the operand channel, with `c = cellIdx r`, `s = stepIdx r`,
`i = c / w`, `j = c % w`, `k = 32·rpc`: `i < h`, `j < w`, `s < rpc`, and the row's 32 codes and
lambdas of A are the committed ones at `i·k + 32·s + u`, those of B at `h·k + j·k + 32·s + u`.
`hsize` keeps every flat element index below the modulus; the other size hypotheses are the
schedule's. -/
theorem operand_binding (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi)
    (r : ℕ) (hr : r < t.n) (hp : t.row r Col.is_padding = 0) :
    t.cellIdx r / w < h ∧ t.cellIdx r % w < w ∧ t.stepIdx r < rpc
      ∧ ∀ u < 32,
        codeA (t.row r) u = code (t.cellIdx r / w * (32 * rpc) + 32 * t.stepIdx r + u)
        ∧ codeB (t.row r) u
            = code (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + 32 * t.stepIdx r + u)
        ∧ t.row r (278 + u) = (lam (t.cellIdx r / w * (32 * rpc) + 32 * t.stepIdx r + u) : Fp)
        ∧ t.row r (310 + u)
            = (lam (h * (32 * rpc) + t.cellIdx r % w * (32 * rpc) + 32 * t.stepIdx r + u) : Fp) := by
  have hS := schedule_sound t pi h w rpc hrpc hpi0 hpi1 hpi2 hpi3 hn hrpcP hhw hC r hr
  have hc : t.cellIdx r < h * w := hS.live_iff.1 hp
  have hw : 0 < w := Nat.pos_of_mul_pos_left (by omega : 0 < h * w)
  have hi : t.cellIdx r / w < h := (Nat.div_lt_iff_lt_mul hw).2 hc
  have hj : t.cellIdx r % w < w := Nat.mod_lt _ hw
  have hs : t.stepIdx r < rpc := hS.step_lt hp
  refine ⟨hi, hj, hs, ?_⟩
  have hA : (t.cellIdx r / w) * (32 * rpc) + 32 * t.stepIdx r + 32
      ≤ h * (32 * rpc) + w * (32 * rpc) := by
    have : (t.cellIdx r / w + 1) * (32 * rpc) ≤ h * (32 * rpc) := Nat.mul_le_mul_right _ hi
    nlinarith
  have hB : h * (32 * rpc) + (t.cellIdx r % w) * (32 * rpc) + 32 * t.stepIdx r + 32
      ≤ h * (32 * rpc) + w * (32 * rpc) := by
    have : (t.cellIdx r % w + 1) * (32 * rpc) ≤ w * (32 * rpc) := Nat.mul_le_mul_right _ hj
    nlinarith
  exact operand_binding_row hbytes hsize (t.rowConstraints hC hr) (t.rowLookups hL hr) (hOp r hr)
    (t.stepIdx r) _ _ hp hS.cell_step
    (by rw [hS.base_a, Nat.mul_comm (32 * rpc)]) (by rw [hS.base_b, Nat.mul_comm (32 * rpc)]) hA hB

end TensixFormal
