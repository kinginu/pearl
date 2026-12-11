import TensixFormal.Lookups
import TensixFormal.Spec

/-!
# The TENSIXALIGN row function is the specification's product and alignment

`tensixAlignRow` (`Lookups.lean`) transcribes the Rust table generator; here it is proved to
compute, for every pair of bytes and every shift `s < 36`, the specification's `DECODE`, the
product exponent `T = Ea + Eb`, the binade of the exact product, and the aligned product
`A_j` of `STEP` at lane shift `s`. The proof does not enumerate the 2,359,296 rows: one
kernel check over the 256 codes relates the two decoders, and the rest is arithmetic over
`(q, E)`.
-/

namespace TensixFormal

open Spec

/-! ## The two decoders agree -/

/-- The per-code agreement of `decodeE4M3` with `Spec.decode`, as a boolean. -/
def decodeAgrees (x : ℕ) : Bool :=
  match decode x with
  | .reject => isRejectedCode x
  | .zero => !isRejectedCode x && decodeE4M3 x == none
  | .val s q E =>
    !isRejectedCode x && decodeE4M3 x == some (s, q, E)
      && 8 ≤ q && q ≤ 15 && -9 ≤ E && E ≤ 8

theorem decodeAgrees_all : ∀ x, x < 256 → decodeAgrees x = true := by decide +kernel

theorem isRejectedCode_iff {x : ℕ} (hx : x < 256) : isRejectedCode x = true ↔ decode x = .reject := by
  have h := decodeAgrees_all x hx
  unfold decodeAgrees at h
  constructor
  · intro hr
    revert h
    cases decode x <;> simp [hr]
  · intro hd
    rw [hd] at h
    exact h

theorem decodeE4M3_of_zero {x : ℕ} (hx : x < 256) (h0 : decode x = .zero) : decodeE4M3 x = none := by
  have h := decodeAgrees_all x hx
  unfold decodeAgrees at h
  rw [h0] at h
  simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq] at h
  exact h.2

theorem decodeE4M3_of_val {x : ℕ} (hx : x < 256) {s : Bool} {q : ℕ} {E : ℤ}
    (hv : decode x = .val s q E) :
    isRejectedCode x = false ∧ decodeE4M3 x = some (s, q, E)
      ∧ 8 ≤ q ∧ q ≤ 15 ∧ -9 ≤ E ∧ E ≤ 8 := by
  have h := decodeAgrees_all x hx
  unfold decodeAgrees at h
  rw [hv] at h
  simp only [Bool.and_eq_true, Bool.not_eq_true', beq_iff_eq, decide_eq_true_eq] at h
  obtain ⟨⟨⟨⟨⟨h1, h2⟩, h3⟩, h4⟩, h5⟩, h6⟩ := h
  exact ⟨h1, h2, h3, h4, h5, h6⟩

/-- `DECODE` gives `q ∈ [8, 15]` and `E ∈ [−9, 8]`, as the PIP states. -/
theorem decode_val_range {x : ℕ} (hx : x < 256) {s : Bool} {q : ℕ} {E : ℤ}
    (hv : decode x = .val s q E) : 8 ≤ q ∧ q ≤ 15 ∧ -9 ≤ E ∧ E ≤ 8 :=
  (decodeE4M3_of_val hx hv).2.2

/-! ## Arithmetic over `(q, E)` -/

/-- The bit length of a significand product `n = qa·qb ∈ [64, 225]`, as a boolean check. -/
def bitLengthOK (n : ℕ) : Bool :=
  7 ≤ bitLength n && bitLength n ≤ 8 && 2 ^ (bitLength n - 1) ≤ n && n < 2 ^ bitLength n

theorem bitLengthOK_all : ∀ n, n < 256 → 64 ≤ n → bitLengthOK n = true := by decide +kernel

theorem bitLength_qq (qa qb : ℕ) (ha : 8 ≤ qa) (ha' : qa ≤ 15) (hb : 8 ≤ qb) (hb' : qb ≤ 15) :
    7 ≤ bitLength (qa * qb) ∧ bitLength (qa * qb) ≤ 8
      ∧ 2 ^ (bitLength (qa * qb) - 1) ≤ qa * qb ∧ qa * qb < 2 ^ bitLength (qa * qb) := by
  have h := bitLengthOK_all (qa * qb) (by nlinarith) (by nlinarith)
  simp only [bitLengthOK, Bool.and_eq_true, decide_eq_true_eq] at h
  exact ⟨h.1.1.1, h.1.1.2, h.1.2, h.2⟩

/-- The PIP's `A_j` is 0 from shift 13 on, since `P ≤ 3600 < 2^12`. -/
theorem alignA_eq_zero {P s : ℕ} (hP : P ≤ 3600) (hs : 13 ≤ s) : alignA P s = 0 := by
  unfold alignA
  have hs0 : s ≠ 0 := by omega
  simp only [hs0, ↓reduceIte]
  apply Nat.div_eq_of_lt
  have h1 : 2 ^ 12 ≤ 2 ^ (s - 1) := Nat.pow_le_pow_right (by norm_num) (by omega)
  have h2 : 2 ^ s = 2 * 2 ^ (s - 1) := by
    rw [← pow_succ']; congr 1; omega
  omega

theorem alignA_le (P s : ℕ) : alignA P s ≤ P := by
  unfold alignA
  split_ifs with h
  · exact le_rfl
  · have h1 : 2 ^ (s - 1) < 2 ^ s := Nat.pow_lt_pow_right (by norm_num) (by omega)
    have h2 : P ≤ P * 2 ^ s := Nat.le_mul_of_pos_right P (by positivity)
    have : (P + 2 ^ (s - 1)) / 2 ^ s < P + 1 :=
      (Nat.div_lt_iff_lt_mul (by positivity)).2 (by rw [add_mul, one_mul]; omega)
    omega

/-- `TensixProduct::aligned` is the PIP's signed `A_j` for every shift. -/
theorem aligned_eq (sa sb : Bool) (P s : ℕ) (hP : P ≤ 3600) :
    TensixProduct.aligned ⟨P, sa != sb, e, bin⟩ s = signed (xor sa sb) (alignA P s) := by
  have hmag : (if s = 0 then (P : ℤ) else if s ≥ 13 then 0
      else (((P + (1 <<< (s - 1))) >>> s : ℕ) : ℤ)) = ((alignA P s : ℕ) : ℤ) := by
    by_cases h0 : s = 0
    · simp [h0, alignA]
    · by_cases h13 : s ≥ 13
      · simp [h0, h13, alignA_eq_zero hP h13]
      · simp [h0, h13, alignA, Nat.shiftLeft_eq, Nat.shiftRight_eq_div_pow]
  unfold TensixProduct.aligned signed
  simp only
  rw [hmag]

/-- The binade of an exact product: `Int.log 2 (qa·2^(Ea−3) · qb·2^(Eb−3))`. -/
theorem log_productMag (qa qb : ℕ) (Ea Eb : ℤ) (ha : 8 ≤ qa) (ha' : qa ≤ 15) (hb : 8 ≤ qb)
    (hb' : qb ≤ 15) :
    Int.log 2 (((qa : ℚ) * 2 ^ (Ea - 3)) * ((qb : ℚ) * 2 ^ (Eb - 3)))
      = Ea + Eb + (bitLength (qa * qb) : ℤ) - 7 := by
  obtain ⟨h7, h8, hlo, hhi⟩ := bitLength_qq qa qb ha ha' hb hb'
  set L := bitLength (qa * qb) with hL
  have hmag : ((qa : ℚ) * 2 ^ (Ea - 3)) * ((qb : ℚ) * 2 ^ (Eb - 3))
      = ((qa * qb : ℕ) : ℚ) * 2 ^ (Ea + Eb - 6) := by
    rw [show Ea + Eb - 6 = (Ea - 3) + (Eb - 3) by ring, zpow_add₀ (by norm_num)]
    push_cast; ring
  have hpos : (0 : ℚ) < ((qa * qb : ℕ) : ℚ) * 2 ^ (Ea + Eb - 6) := by
    have : 0 < qa * qb := by positivity
    positivity
  rw [hmag]
  have hlo' : ((2 : ℕ) : ℚ) ^ (Ea + Eb + (L : ℤ) - 7) ≤ ((qa * qb : ℕ) : ℚ) * 2 ^ (Ea + Eb - 6) := by
    rw [show Ea + Eb + (L : ℤ) - 7 = ((L - 1 : ℕ) : ℤ) + (Ea + Eb - 6) by omega,
      zpow_add₀ (by norm_num), zpow_natCast]
    push_cast
    apply mul_le_mul_of_nonneg_right _ (by positivity)
    exact_mod_cast hlo
  have hhi' : ((qa * qb : ℕ) : ℚ) * 2 ^ (Ea + Eb - 6) < ((2 : ℕ) : ℚ) ^ (Ea + Eb + (L : ℤ) - 7 + 1) := by
    rw [show Ea + Eb + (L : ℤ) - 7 + 1 = (L : ℤ) + (Ea + Eb - 6) by omega,
      zpow_add₀ (by norm_num), zpow_natCast]
    push_cast
    apply mul_lt_mul_of_pos_right _ (by positivity)
    exact_mod_cast hhi
  have h1 := (Int.zpow_le_iff_le_log (by norm_num) hpos).1 hlo'
  have h2 := (Int.lt_zpow_iff_log_lt (by norm_num) hpos).1 hhi'
  omega

/-! ## The row function -/

/-- The row of two live operands, in terms of the decoded values. -/
theorem tensixAlignRow_val {a b s : ℕ} (ha : a < 256) (hb : b < 256) {sa sb : Bool} {qa qb : ℕ}
    {Ea Eb : ℤ} (hda : decode a = .val sa qa Ea) (hdb : decode b = .val sb qb Eb) :
    tensixAlignRow a b s
      = (signed (xor sa sb) (alignA (16 * qa * qb) s), (Ea + Eb + 19).toNat, a, b,
          (Ea + Eb + (bitLength (qa * qb) : ℤ) - 7 + 139).toNat) := by
  obtain ⟨hra, hea, hqa, hqa', -, -⟩ := decodeE4M3_of_val ha hda
  obtain ⟨hrb, heb, hqb, hqb', -, -⟩ := decodeE4M3_of_val hb hdb
  have hP : 16 * qa * qb ≤ 3600 := by nlinarith
  unfold tensixAlignRow
  simp only [hra, hrb, Bool.false_or, Bool.false_eq_true, ite_false, TensixProduct.new, hea, heb]
  rw [show 16 * (qa * qb) = 16 * qa * qb by ring, aligned_eq sa sb _ s hP]

/-- (a) A rejected operand gives the product exponent `2^32`, with `A = 0` and binade 0. -/
theorem tensixAlignRow_reject {a b : ℕ} (s : ℕ) (ha : a < 256) (hb : b < 256)
    (h : decode a = .reject ∨ decode b = .reject) :
    tensixAlignRow a b s = (0, 2 ^ 32, a, b, 0) := by
  have h' : (isRejectedCode a || isRejectedCode b) = true := by
    rcases h with h | h
    · simp [(isRejectedCode_iff ha).2 h]
    · simp [(isRejectedCode_iff hb).2 h]
  simp [tensixAlignRow, h']

/-- (b) Neither operand rejected and one of them zero: the row is `(0, 0, a, b, 0)`. -/
theorem tensixAlignRow_zero {a b : ℕ} (s : ℕ) (ha : a < 256) (hb : b < 256)
    (hra : decode a ≠ .reject) (hrb : decode b ≠ .reject)
    (h : decode a = .zero ∨ decode b = .zero) :
    tensixAlignRow a b s = (0, 0, a, b, 0) := by
  have hra' : isRejectedCode a = false := by
    simpa [Bool.not_eq_true] using mt (isRejectedCode_iff ha).1 hra
  have hrb' : isRejectedCode b = false := by
    simpa [Bool.not_eq_true] using mt (isRejectedCode_iff hb).1 hrb
  have hnone : decodeE4M3 a = none ∨ decodeE4M3 b = none := by
    rcases h with h | h
    · exact Or.inl (decodeE4M3_of_zero ha h)
    · exact Or.inr (decodeE4M3_of_zero hb h)
  have hnew : TensixProduct.new a b = ⟨0, false, 0, 0⟩ := by
    unfold TensixProduct.new
    rcases hnone with h | h
    · rw [h]
    · rw [h]; cases decodeE4M3 a <;> rfl
  have hal : TensixProduct.aligned ⟨0, false, 0, 0⟩ s = 0 := by
    unfold TensixProduct.aligned
    by_cases h0 : s = 0
    · simp [h0]
    · have : 2 ^ (s - 1) < 2 ^ s := Nat.pow_lt_pow_right (by norm_num) (by omega)
      simp [Nat.shiftLeft_eq, Nat.shiftRight_eq_div_pow, Nat.div_eq_of_lt this]
  unfold tensixAlignRow
  simp only [hra', hrb', Bool.false_or, Bool.false_eq_true, ↓reduceIte, hnew, hal]

/-- (c) Two live operands: the product exponent is `Ea + Eb + 19 ∈ [1, 35]`, the binade is
`Int.log 2 |product| + 139 ∈ [121, 156]`, and `A` is the PIP's signed `A_j` at shift `s`
(`Spec.prodMag a b u = Spec.productMag (a u) (b u)`). -/
theorem tensixAlignRow_live {a b s : ℕ} (ha : a < 256) (hb : b < 256) {sa sb : Bool}
    {qa qb : ℕ} {Ea Eb : ℤ} (hda : decode a = .val sa qa Ea) (hdb : decode b = .val sb qb Eb) :
    (tensixAlignRow a b s).1 = signed (xor sa sb) (alignA (16 * qa * qb) s)
      ∧ ((tensixAlignRow a b s).2.1 : ℤ) = Ea + Eb + 19
      ∧ 1 ≤ (tensixAlignRow a b s).2.1 ∧ (tensixAlignRow a b s).2.1 ≤ 35
      ∧ (tensixAlignRow a b s).2.2.1 = a ∧ (tensixAlignRow a b s).2.2.2.1 = b
      ∧ ((tensixAlignRow a b s).2.2.2.2 : ℤ) = Int.log 2 (productMag a b) + 139
      ∧ 121 ≤ (tensixAlignRow a b s).2.2.2.2 ∧ (tensixAlignRow a b s).2.2.2.2 ≤ 156 := by
  obtain ⟨-, -, hqa, hqa', hEa, hEa'⟩ := decodeE4M3_of_val ha hda
  obtain ⟨-, -, hqb, hqb', hEb, hEb'⟩ := decodeE4M3_of_val hb hdb
  obtain ⟨h7, h8, -, -⟩ := bitLength_qq qa qb hqa hqa' hqb hqb'
  have hlog : Int.log 2 (productMag a b) = Ea + Eb + (bitLength (qa * qb) : ℤ) - 7 := by
    simp only [productMag, hda, hdb]
    exact log_productMag qa qb Ea Eb hqa hqa' hqb hqb'
  rw [tensixAlignRow_val ha hb hda hdb, hlog]
  refine ⟨rfl, ?_, ?_, ?_, rfl, rfl, ?_, ?_, ?_⟩ <;> dsimp only <;> omega

/-- The PIP's `A_j` for `P ≤ 3600`, in the Rust's case split: from shift 13 on it is 0. -/
theorem alignA_eq_rust {P s : ℕ} (hP : P ≤ 3600) :
    alignA P s = if s = 0 then P else if 13 ≤ s then 0 else (P + 2 ^ (s - 1)) / 2 ^ s := by
  by_cases h0 : s = 0
  · simp [h0, alignA]
  · by_cases h13 : 13 ≤ s
    · simp [h0, h13, alignA_eq_zero hP h13]
    · simp [h0, h13, alignA]

/-- (d) Every aligned product has magnitude at most 3600. -/
theorem tensixAlignRow_abs_le {a b : ℕ} (s : ℕ) (ha : a < 256) (hb : b < 256) :
    |(tensixAlignRow a b s).1| ≤ 3600 := by
  rcases hda : decode a with _ | _ | ⟨sa, qa, Ea⟩
  · rw [tensixAlignRow_reject s ha hb (Or.inl hda)]; norm_num
  · rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩
    · rw [tensixAlignRow_reject s ha hb (Or.inr hdb)]; norm_num
    · rw [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inl hda)]; norm_num
    · rw [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inl hda)]; norm_num
  · rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩
    · rw [tensixAlignRow_reject s ha hb (Or.inr hdb)]; norm_num
    · rw [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inr hdb)]; norm_num
    · obtain ⟨-, -, hqa, hqa', -, -⟩ := decodeE4M3_of_val ha hda
      obtain ⟨-, -, hqb, hqb', -, -⟩ := decodeE4M3_of_val hb hdb
      have hP : 16 * qa * qb ≤ 3600 := by nlinarith
      have hA := alignA_le (16 * qa * qb) s
      rw [(tensixAlignRow_live (s := s) ha hb hda hdb).1]
      unfold signed
      split_ifs <;> simp only [abs_neg, Nat.abs_cast] <;> exact_mod_cast hA.trans hP

/-! ## A TENSIXALIGN lookup in the specification's terms -/

/-- What a TENSIXALIGN row `(A, E, code_a, code_b, bin)` at shift `s` says about the two
codes, in terms of `Spec.decode`. -/
def AlignSpec (a b s : ℕ) (A : ℤ) (E bin : ℕ) : Prop :=
  |A| ≤ 3600 ∧
  match decode a, decode b with
  | .reject, _ => A = 0 ∧ E = 2 ^ 32 ∧ bin = 0
  | _, .reject => A = 0 ∧ E = 2 ^ 32 ∧ bin = 0
  | .val sa qa Ea, .val sb qb Eb =>
      A = signed (xor sa sb) (alignA (16 * qa * qb) s)
        ∧ (E : ℤ) = Ea + Eb + 19 ∧ 1 ≤ E ∧ E ≤ 35
        ∧ (bin : ℤ) = Int.log 2 (productMag a b) + 139 ∧ 121 ≤ bin ∧ bin ≤ 156
  | _, _ => A = 0 ∧ E = 0 ∧ bin = 0

theorem tensixAlignRow_alignSpec {a b s : ℕ} (ha : a < 256) (hb : b < 256) :
    AlignSpec a b s (tensixAlignRow a b s).1 (tensixAlignRow a b s).2.1
      (tensixAlignRow a b s).2.2.2.2 := by
  refine ⟨tensixAlignRow_abs_le s ha hb, ?_⟩
  rcases hda : decode a with _ | _ | ⟨sa, qa, Ea⟩
  · simp [tensixAlignRow_reject s ha hb (Or.inl hda)]
  · rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩
    · simp [tensixAlignRow_reject s ha hb (Or.inr hdb)]
    · simp [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inl hda)]
    · simp [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inl hda)]
  · rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩
    · simp [tensixAlignRow_reject s ha hb (Or.inr hdb)]
    · simp [tensixAlignRow_zero s ha hb (by simp [hda]) (by simp [hdb]) (Or.inr hdb)]
    · obtain ⟨h1, h2, h3, h4, -, -, h5, h6, h7⟩ := tensixAlignRow_live (s := s) ha hb hda hdb
      exact ⟨h1, h2, h3, h4, h5, h6, h7⟩

/-- A TENSIXALIGN lookup that holds: its key and values are those of a row for two bytes and a
shift `s < 36`, and the row means what `AlignSpec` says. -/
theorem inTable_tensixAlign {F : Type} [CommRing F] {k vA vE va vb vbin : F}
    (h : InTable .TensixAlign [k] [vA, vE, va, vb, vbin]) :
    ∃ a b s : ℕ, a < 256 ∧ b < 256 ∧ s < 36 ∧ k = ((a + 256 * b + 65536 * s : ℕ) : F)
      ∧ va = (a : F) ∧ vb = (b : F)
      ∧ ∃ (A : ℤ) (E bin : ℕ), vA = (A : F) ∧ vE = (E : F) ∧ vbin = (bin : F)
        ∧ AlignSpec a b s A E bin := by
  obtain ⟨a, b, s, ha, hb, hs, hk, hA, hE, hva, hvb, hbin⟩ := h
  have hra : (tensixAlignRow a b s).2.2.1 = a := by
    unfold tensixAlignRow; split <;> rfl
  have hrb : (tensixAlignRow a b s).2.2.2.1 = b := by
    unfold tensixAlignRow; split <;> rfl
  refine ⟨a, b, s, ha, hb, hs, hk, by rw [hva, hra], by rw [hvb, hrb], _, _, _, hA, hE, hbin,
    tensixAlignRow_alignSpec ha hb⟩

end TensixFormal
