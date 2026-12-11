import TensixFormal.AlignTable
import TensixFormal.Rep

/-!
# Lane soundness: the argument over the columns of one lane

`lane_core` takes the lane's constraints and lookups in a normalised form (`Lanes.lean` derives
that form from the extracted objects) and concludes the target predicates of `Rep.lean`.
-/

namespace TensixFormal

open Spec

/-! ## Field helpers -/

theorem natCast_inj_small {m n : ℕ} (hm : m < 18446744069414584321)
    (hn : n < 18446744069414584321) (h : (m : Fp) = (n : Fp)) :
    m = n := by
  rw [ZMod.natCast_eq_natCast_iff'] at h
  rwa [Nat.mod_eq_of_lt hm, Nat.mod_eq_of_lt hn] at h

theorem val_natCast_small {n : ℕ} (hn : n < 18446744069414584321) : ((n : Fp)).val = n := by
  rw [ZMod.val_natCast, Nat.mod_eq_of_lt hn]

theorem fp_65536_ne_zero : (65536 : Fp) ≠ 0 := by
  intro h
  have : ((65536 : ℕ) : Fp) = ((0 : ℕ) : Fp) := by push_cast; exact h
  have := natCast_inj_small (by norm_num) (by norm_num) this
  omega

/-! ## One TENSIXALIGN row whose exponent is not the reject value -/

/-- A row of `AlignSpec` with `E ≠ 2^32`: neither code is rejected, and the product is either
not live (`A = E = bin = 0`) or live with the specification's sign, `P`, `T`, binade. -/
theorem alignSpec_classify {a b s : ℕ} {A : ℤ} {E bin : ℕ} (ha : a < 256) (hb : b < 256)
    (h : AlignSpec a b s A E bin) (hE : E ≠ 2 ^ 32) :
    decode a ≠ .reject ∧ decode b ≠ .reject ∧ |A| ≤ 3600 ∧
    ((liveProduct a b = none ∧ A = 0 ∧ E = 0 ∧ bin = 0 ∧ productMag a b = 0) ∨
      ∃ p : Product, liveProduct a b = some p ∧ A = signed p.neg (alignA p.P s)
        ∧ (E : ℤ) = p.T + 19 ∧ 1 ≤ E ∧ E ≤ 35
        ∧ (bin : ℤ) = Int.log 2 (productMag a b) + 139 ∧ 121 ≤ bin ∧ bin ≤ 156
        ∧ productMag a b ≠ 0) := by
  obtain ⟨habs, h⟩ := h
  rcases hda : decode a with _ | _ | ⟨sa, qa, Ea⟩ <;>
    rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩ <;>
    simp only [hda, hdb] at h
  · exact absurd h.2.1 hE
  · exact absurd h.2.1 hE
  · exact absurd h.2.1 hE
  · exact absurd h.2.1 hE
  · refine ⟨by simp, by simp, habs, Or.inl ⟨by simp [liveProduct, hda, hdb], h.1, h.2.1, h.2.2,
      by simp [productMag, hda, hdb]⟩⟩
  · refine ⟨by simp, by simp, habs, Or.inl ⟨by simp [liveProduct, hda, hdb], h.1, h.2.1, h.2.2,
      by simp [productMag, hda, hdb]⟩⟩
  · exact absurd h.2.1 hE
  · refine ⟨by simp, by simp, habs, Or.inl ⟨by simp [liveProduct, hda, hdb], h.1, h.2.1, h.2.2,
      by simp [productMag, hda, hdb]⟩⟩
  · obtain ⟨h1, h2, h3, h4, h5, h6, h7⟩ := h
    obtain ⟨hqa, -, -, -⟩ := decode_val_range ha hda
    obtain ⟨hqb, -, -, -⟩ := decode_val_range hb hdb
    refine ⟨by simp, by simp, habs, Or.inr ⟨⟨xor sa sb, 16 * qa * qb, Ea + Eb⟩,
      by simp [liveProduct, hda, hdb], h1, h2, h3, h4, h5, h6, h7, ?_⟩⟩
    have hqa' : (0 : ℚ) < qa := by exact_mod_cast (by omega : 0 < qa)
    have hqb' : (0 : ℚ) < qb := by exact_mod_cast (by omega : 0 < qb)
    simp only [productMag, hda, hdb]
    exact ne_of_gt (by positivity)

/-! ## The specification's lane from per-position facts -/

theorem sum_filterMap_map {α β : Type} (l : List α) (f : α → Option β) (g : β → ℤ) :
    ((l.filterMap f).map g).sum = (l.map fun a => ((f a).map g).getD 0).sum := by
  induction l with
  | nil => rfl
  | cons a t ih => cases h : f a <;> simp [h, ih]

theorem list_range8_sum (f : ℕ → ℤ) :
    ((List.range 8).map f).sum = ∑ j ∈ Finset.range 8, f j := by
  simp only [List.range_succ, Finset.sum_range_succ, List.range_zero, List.map_append,
    List.map_cons, List.map_nil, List.sum_append, List.sum_cons, List.sum_nil, List.nil_append,
    Finset.sum_range_zero]
  ring

/-- Per-position classification of a lane, in the specification's terms. `E j` is the biased
product exponent (0 for a product that is not live), `N` the anchor. -/
def LaneCase (x y : ℕ) (A : ℤ) (E N : ℕ) : Prop :=
  (liveProduct x y = none ∧ A = 0 ∧ E = 0)
    ∨ ∃ p : Product, liveProduct x y = some p ∧ A = signed p.neg (alignA p.P (N - E))
        ∧ (E : ℤ) = p.T + 19 ∧ 1 ≤ E

theorem spec_lane_of (a b : ℕ → ℕ) (A : ℕ → ℤ) (E : ℕ → ℕ) (N : ℕ)
    (hnr : ∀ j < 8, decode (a j) ≠ .reject ∧ decode (b j) ≠ .reject)
    (hcase : ∀ j < 8, LaneCase (a j) (b j) (A j) (E j) N)
    (hle : ∀ j < 8, E j ≤ N) (hatt : ∃ j < 8, E j = N) :
    (N = 0 → lane a b = some ⟨0, 0⟩ ∧ laneMax a b = none
        ∧ ∑ j ∈ Finset.range 8, A j = 0)
      ∧ (N ≠ 0 → lane a b = some ⟨N + 108, ∑ j ∈ Finset.range 8, A j⟩
          ∧ laneMax a b = some ((N : ℤ) - 19)) := by
  have hrej : laneRejects a b = false := by
    simp only [laneRejects, List.any_eq_false, List.mem_range, Bool.or_eq_true, beq_iff_eq,
      not_or]
    intro j hj
    exact hnr j hj
  constructor
  · intro hN
    have hz : ∀ j < 8, liveProduct (a j) (b j) = none ∧ A j = 0 := by
      intro j hj
      rcases hcase j hj with ⟨h1, h2, -⟩ | ⟨p, -, -, -, h⟩
      · exact ⟨h1, h2⟩
      · have := hle j hj; omega
    have hnil : laneProducts a b = [] := by
      rw [laneProducts, List.filterMap_eq_nil_iff]
      intro j hj
      exact (hz j (List.mem_range.1 hj)).1
    have hmax : laneMax a b = none := by simp [laneMax, hnil]
    refine ⟨by simp [lane, hrej, hmax], hmax, ?_⟩
    exact Finset.sum_eq_zero fun j hj => (hz j (Finset.mem_range.1 hj)).2
  · intro hN
    obtain ⟨j0, hj0, hE0⟩ := hatt
    have hmax : laneMax a b = some ((N : ℤ) - 19) := by
      rw [laneMax, List.max?_eq_some_iff]
      constructor
      · rcases hcase j0 hj0 with ⟨-, -, h⟩ | ⟨p, hp, -, hT, -⟩
        · omega
        · simp only [List.mem_map, laneProducts, List.mem_filterMap, List.mem_range]
          exact ⟨p, ⟨j0, hj0, hp⟩, by omega⟩
      · simp only [List.mem_map, laneProducts, List.mem_filterMap, List.mem_range]
        rintro _ ⟨p, ⟨j, hj, hp⟩, rfl⟩
        rcases hcase j hj with ⟨h, -, -⟩ | ⟨p', hp', -, hT, -⟩
        · rw [h] at hp; exact absurd hp (by simp)
        · rw [hp] at hp'
          cases hp'
          have := hle j hj
          omega
    refine ⟨?_, hmax⟩
    simp only [lane, hrej, hmax, Bool.false_eq_true, ↓reduceIte, Option.some.injEq, Lane.mk.injEq]
    constructor
    · omega
    · rw [laneProducts, sum_filterMap_map, list_range8_sum]
      refine Finset.sum_congr rfl fun j hj => ?_
      have hj := Finset.mem_range.1 hj
      rcases hcase j hj with ⟨h1, h2, -⟩ | ⟨p, hp, hA, hT, -⟩
      · simp [h1, h2]
      · have := hle j hj
        have hs : ((N : ℤ) - 19 - p.T).toNat = N - E j := by omega
        simp [hp, hA, hs]

theorem alignSpec_E_le {a b s : ℕ} {A : ℤ} {E bin : ℕ} (h : AlignSpec a b s A E bin) :
    E ≤ 2 ^ 32 := by
  obtain ⟨-, h⟩ := h
  rcases hda : decode a with _ | _ | ⟨sa, qa, Ea⟩ <;>
    rcases hdb : decode b with _ | _ | ⟨sb, qb, Eb⟩ <;> simp only [hda, hdb] at h <;> omega

/-! ## One lane -/

/-- **Lane soundness, normalised hypotheses.** MT2 (`live` boolean, `(1 − live)·anchor = 0`),
MT3 as the vanishing product, RC16 of `anchor − live`, and the eight TENSIXALIGN lookups. -/
theorem lane_core (lv : Row Fp) (l : ℕ)
    (hV : lv (colLaneLive l) * lv (colLaneLive l) - lv (colLaneLive l) = 0)
    (hA : lv (colLaneAnchor l) * (1 - lv (colLaneLive l)) = 0)
    (hprod : ∏ j ∈ Finset.range 8, (lv (colLaneAnchor l) - lv (107 + (8 * l + j))) = 0)
    (hrc : ∃ n : ℕ, n < 65536 ∧ lv (colLaneAnchor l) - lv (colLaneLive l) = (n : Fp))
    (hlk : ∀ j < 8, InTable .TensixAlign
        [lv (11 + (8 * l + j)) + 256 * lv (43 + (8 * l + j)) - 65536 * lv (107 + (8 * l + j))
          + 65536 * lv (colLaneAnchor l)]
        [lv (colAligned (8 * l + j)), lv (107 + (8 * l + j)), lv (11 + (8 * l + j)),
          lv (43 + (8 * l + j)), lv (139 + (8 * l + j))]) :
    (∀ j < 8, codeA lv (8 * l + j) < 256 ∧ codeB lv (8 * l + j) < 256)
      ∧ ∃ L : Spec.Lane,
          Spec.lane (fun j => codeA lv (8 * l + j)) (fun j => codeB lv (8 * l + j)) = some L
          ∧ LaneRep lv l L ∧ LaneCensusRep lv l L := by
  -- The anchor is a natural number `N ≤ 65536`; `live = 0` iff `N = 0`.
  obtain ⟨N, hN65, hancN, hVN⟩ : ∃ N : ℕ, N ≤ 65536 ∧ lv (colLaneAnchor l) = (N : Fp)
      ∧ ((lv (colLaneLive l) = 0 ∧ N = 0) ∨ (lv (colLaneLive l) = 1 ∧ 1 ≤ N)) := by
    obtain ⟨n, hn, hn'⟩ := hrc
    have h0 : lv (colLaneLive l) * (lv (colLaneLive l) - 1) = 0 := by linear_combination hV
    rcases mul_eq_zero.1 h0 with h | h
    · refine ⟨0, by norm_num, ?_, Or.inl ⟨h, rfl⟩⟩
      rw [h] at hA
      simpa using hA
    · have hV1 : lv (colLaneLive l) = 1 := by linear_combination h
      refine ⟨n + 1, by omega, ?_, Or.inr ⟨hV1, by omega⟩⟩
      push_cast
      linear_combination hn' + hV1
  have hlk' := fun j (hj : j < 8) => inTable_tensixAlign (hlk j hj)
  choose! a b s ha hb hs hk hva hvb Aj Ej binj hAj hEj hbinj hspec using hlk'
  -- Each slot: `anchor = E_j + s_j` over the naturals.
  have hNE : ∀ j < 8, N = Ej j + s j := by
    intro j hj
    have hE := alignSpec_E_le (hspec j hj)
    have hkj := hk j hj
    push_cast at hkj
    have h1 : (65536 : Fp) * ((N : Fp) - ((Ej j + s j : ℕ) : Fp)) = 0 := by
      push_cast
      linear_combination hkj - hva j hj - 256 * hvb j hj + 65536 * hEj j hj - 65536 * hancN
    have h2 := (mul_eq_zero.1 h1).resolve_left fp_65536_ne_zero
    have hs := hs j hj
    exact natCast_inj_small (by omega) (by omega) (sub_eq_zero.1 h2)
  have hcl : ∀ j < 8, _ := fun j hj =>
    alignSpec_classify (ha j hj) (hb j hj) (hspec j hj) (by have := hNE j hj; omega)
  have hcA : ∀ j < 8, codeA lv (8 * l + j) = a j := fun j hj => by
    rw [codeA, hva j hj, val_natCast_small (by have := ha j hj; omega)]
  have hcB : ∀ j < 8, codeB lv (8 * l + j) = b j := fun j hj => by
    rw [codeB, hvb j hj, val_natCast_small (by have := hb j hj; omega)]
  have hatt : ∃ j < 8, Ej j = N := by
    obtain ⟨j, hj, h⟩ := Finset.prod_eq_zero_iff.1 hprod
    have hj := Finset.mem_range.1 hj
    refine ⟨j, hj, ?_⟩
    have := hNE j hj
    rw [hancN, hEj j hj] at h
    exact (natCast_inj_small (by omega) (by omega) (sub_eq_zero.1 h)).symm
  have hle : ∀ j < 8, Ej j ≤ N := fun j hj => by have := hNE j hj; omega
  have hN35 : N ≤ 35 := by
    obtain ⟨j, hj, h⟩ := hatt
    rcases (hcl j hj).2.2.2 with ⟨-, -, h0, -⟩ | ⟨p, -, -, -, -, h35, -⟩ <;> omega
  have hcase : ∀ j < 8,
      LaneCase (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) (Aj j) (Ej j) N := by
    intro j hj
    rw [hcA j hj, hcB j hj]
    rcases (hcl j hj).2.2.2 with ⟨h1, h2, h3, -⟩ | ⟨p, h1, h2, h3, h4, -⟩
    · exact Or.inl ⟨h1, h2, h3⟩
    · refine Or.inr ⟨p, h1, ?_, h3, h4⟩
      rw [h2]
      congr 2
      have := hNE j hj
      omega
  have hnr : ∀ j < 8,
      decode (codeA lv (8 * l + j)) ≠ .reject ∧ decode (codeB lv (8 * l + j)) ≠ .reject := by
    intro j hj
    rw [hcA j hj, hcB j hj]
    exact ⟨(hcl j hj).1, (hcl j hj).2.1⟩
  obtain ⟨hzero, hlive⟩ := spec_lane_of _ _ Aj Ej N hnr hcase hle hatt
  -- The binade columns.
  have hbin : ∀ j < 8,
      lv (139 + (8 * l + j)) = (binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) : Fp)
        ∧ binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) ≤ 156
        ∧ (binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) = 0
            ↔ Spec.productMag (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) = 0) := by
    intro j hj
    rw [hcA j hj, hcB j hj, hbinj j hj]
    rcases (hcl j hj).2.2.2 with ⟨-, -, -, h0, hm⟩ | ⟨p, -, -, -, -, -, hb1, hb2, hb3, hm⟩
    · simp [binadeOf, hm, h0]
    · have hbo : binadeOf (a j) (b j) = binj j := by
        simp only [binadeOf, hm, ↓reduceIte]
        omega
      rw [hbo]
      exact ⟨rfl, hb3, by simp [hm]; omega⟩
  have hAcol : ∀ j < 8, |Aj j| ≤ 3600 ∧ lv (colAligned (8 * l + j)) = (Aj j : Fp) :=
    fun j hj => ⟨(hcl j hj).2.2.1, hAj j hj⟩
  refine ⟨fun j hj => ⟨by rw [hcA j hj]; exact ha j hj, by rw [hcB j hj]; exact hb j hj⟩,
    ?_⟩
  rcases hVN with ⟨hV0, hN0⟩ | ⟨hV1, hN1⟩
  · obtain ⟨hl, hm, hS⟩ := hzero hN0
    refine ⟨⟨0, 0⟩, hl, ⟨?_, Or.inl rfl, fun _ => rfl, Aj, hAcol, hS⟩, ?_, ?_, ?_, hbin⟩
    · rw [hancN, hV0, hN0]; simp
    · simp [hV0]
    · rw [hancN, hN0]; simp
    · simpa using hm
  · obtain ⟨hl, hm⟩ := hlive (by omega)
    have hX : N + 108 ≠ 0 := by omega
    refine ⟨⟨N + 108, ∑ j ∈ Finset.range 8, Aj j⟩, hl,
      ⟨?_, Or.inr ⟨by dsimp only; omega, by dsimp only; omega⟩, fun h => absurd h hX, Aj, hAcol,
        rfl⟩, ?_, ?_, ?_, hbin⟩
    · rw [hancN, hV1]; push_cast; ring
    · simp [hV1]
    · rw [hancN]; simp
    · rw [hm]; simp only [hX, ↓reduceIte, Option.some.injEq]; push_cast; ring

end TensixFormal
