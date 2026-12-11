import TensixFormal.CensusRow
import TensixFormal.Main

/-!
# The census over a whole cell

From the row facts of `census_row` to the specification's census: every summand the
specification calls skippable has its skip flag set. The specification side (`gridQ`,
`cellMaxMag`, `laneAnchor`) is bounded by the cell exponent `E`: every product binade and every
nonzero accumulator's binade is at most `E − 139`, a live lane's anchor clears its grid.
-/

namespace TensixFormal

open Air

/-! ## Specification facts -/

/-- `Spec.laneMax` reads only the first 8 positions of its vectors. -/
theorem laneMax_congr {a b a' b' : ℕ → ℕ} (h : ∀ j < 8, a j = a' j ∧ b j = b' j) :
    Spec.laneMax a b = Spec.laneMax a' b' := by
  have hP : Spec.laneProducts a b = Spec.laneProducts a' b' := by
    unfold Spec.laneProducts
    exact List.filterMap_congr fun x hx => by
      obtain ⟨h1, h2⟩ := h x (List.mem_range.1 hx)
      rw [h1, h2]
  unfold Spec.laneMax
  rw [hP]

/-- A lane with a maximum has a live product. -/
theorem laneMax_live {a b : ℕ → ℕ} {M : ℤ} (h : Spec.laneMax a b = some M) :
    ∃ j < 8, ∃ p, Spec.liveProduct (a j) (b j) = some p := by
  obtain ⟨p, hp, -⟩ := List.mem_map.1 (List.max?_mem h)
  obtain ⟨j, hj, hj'⟩ := List.mem_filterMap.1 hp
  exact ⟨j, List.mem_range.1 hj, p, hj'⟩

/-- A live product of two bytes has a nonzero magnitude. -/
theorem productMag_ne_zero_of_live {x y : ℕ} (hx : x < 256) (hy : y < 256) {p : Spec.Product}
    (h : Spec.liveProduct x y = some p) : Spec.productMag x y ≠ 0 := by
  unfold Spec.liveProduct at h
  unfold Spec.productMag
  split at h
  · next sa qa Ea sb qb Eb ha hb =>
    have h1 := decode_val_range hx ha
    have h2 := decode_val_range hy hb
    have hqa : (qa : ℚ) ≠ 0 := by exact_mod_cast (show qa ≠ 0 by omega)
    have hqb : (qb : ℚ) ≠ 0 := by exact_mod_cast (show qb ≠ 0 by omega)
    positivity
  · cases h

/-- The magnitude of a normal accumulator word, and its binade `R − 127`. -/
theorem fp32Mag_normal (s R m : ℕ) (hR1 : 1 ≤ R) (hR : R < 256) (hm1 : 2 ^ 23 ≤ m)
    (hm2 : m < 2 ^ 24) :
    Spec.fp32Mag (s * 2 ^ 31 + R * 2 ^ 23 + (m - 2 ^ 23)) = (m : ℚ) * 2 ^ ((R : ℤ) - 150)
      ∧ Int.log 2 (Spec.fp32Mag (s * 2 ^ 31 + R * 2 ^ 23 + (m - 2 ^ 23))) = (R : ℤ) - 127 := by
  obtain ⟨f1, f2, -⟩ := word_fields s R (m - 2 ^ 23) hR (by omega)
  have hmag : Spec.fp32Mag (s * 2 ^ 31 + R * 2 ^ 23 + (m - 2 ^ 23))
      = (m : ℚ) * 2 ^ ((R : ℤ) - 150) := by
    unfold Spec.fp32Mag
    simp only [f1, f2, show R ≠ 0 by omega, ↓reduceIte]
    rw [show 2 ^ 23 + (m - 2 ^ 23) = m by omega]
    congr 2; ring
  refine ⟨hmag, ?_⟩
  rw [hmag]
  have hpos : (0 : ℚ) < (m : ℚ) * 2 ^ ((R : ℤ) - 150) := by
    have : (0 : ℚ) < m := by exact_mod_cast (show 0 < m by omega)
    positivity
  have hlo : ((2 : ℕ) : ℚ) ^ ((R : ℤ) - 127) ≤ (m : ℚ) * 2 ^ ((R : ℤ) - 150) := by
    rw [show (R : ℤ) - 127 = ((23 : ℕ) : ℤ) + ((R : ℤ) - 150) by omega, zpow_add₀ (by norm_num),
      zpow_natCast]
    push_cast
    apply mul_le_mul_of_nonneg_right _ (by positivity)
    exact_mod_cast hm1
  have hhi : (m : ℚ) * 2 ^ ((R : ℤ) - 150) < ((2 : ℕ) : ℚ) ^ ((R : ℤ) - 127 + 1) := by
    rw [show (R : ℤ) - 127 + 1 = ((24 : ℕ) : ℤ) + ((R : ℤ) - 150) by omega, zpow_add₀ (by norm_num),
      zpow_natCast]
    push_cast
    apply mul_lt_mul_of_pos_right _ (by positivity)
    exact_mod_cast hm2
  have h1 := (Int.zpow_le_iff_le_log (by norm_num) hpos).1 hlo
  have h2 := (Int.lt_zpow_iff_log_lt (by norm_num) hpos).1 hhi
  omega

theorem fp32Mag_zero : Spec.fp32Mag 0 = 0 := by
  simp [Spec.fp32Mag]

/-- `foldr max 0` over a list is 0 or one of its elements. -/
theorem foldr_max_mem (l : List ℚ) : l.foldr max 0 = 0 ∨ l.foldr max 0 ∈ l := by
  induction l with
  | nil => left; rfl
  | cons x l ih =>
    rw [List.foldr_cons]
    rcases max_choice x (l.foldr max 0) with h | h
    · right; rw [h]; exact List.mem_cons_self
    · rw [h]
      rcases ih with h' | h'
      · left; exact h'
      · right; exact List.mem_cons_of_mem _ h'

/-- `M_ij`, if nonzero, is a nonzero product or accumulator magnitude. -/
theorem cellMaxMag_cases (k : ℕ) (a b : ℕ → ℕ) (h : Spec.cellMaxMag k a b ≠ 0) :
    (∃ u < k, Spec.cellMaxMag k a b = Spec.prodMag a b u)
      ∨ ∃ n < k / 16, Spec.cellMaxMag k a b = Spec.accMag a b (n + 1) := by
  unfold Spec.cellMaxMag at h ⊢
  rcases foldr_max_mem _ with h0 | hm
  · exact absurd h0 h
  · rcases List.mem_append.1 hm with hm | hm
    · obtain ⟨u, hu, he⟩ := List.mem_map.1 hm
      exact Or.inl ⟨u, List.mem_range.1 hu, he.symm⟩
    · obtain ⟨n, hn, he⟩ := List.mem_map.1 hm
      exact Or.inr ⟨n, List.mem_range.1 hn, he.symm⟩

/-! ## The cell-level argument, with the cell exponent `E` abstract -/

/-- The cell exponent bounds `M_ij`'s binade. -/
theorem cellMaxMag_le (k : ℕ) (a b : ℕ → ℕ) (E : ℕ)
    (hP : ∀ u < k, Spec.prodMag a b u ≠ 0 → 0 < E ∧ Int.log 2 (Spec.prodMag a b u) + 139 ≤ E)
    (hA : ∀ n < k / 16, Spec.accMag a b (n + 1) ≠ 0 →
      0 < E ∧ Int.log 2 (Spec.accMag a b (n + 1)) + 139 ≤ E)
    (h : Spec.cellMaxMag k a b ≠ 0) :
    0 < E ∧ Int.log 2 (Spec.cellMaxMag k a b) + 139 ≤ E := by
  rcases cellMaxMag_cases k a b h with ⟨u, hu, he⟩ | ⟨n, hn, he⟩
  · rw [he] at h ⊢; exact hP u hu h
  · rw [he] at h ⊢; exact hA n hn h

/-- **An unset skip flag means not skippable.** For summand `u` of a cell whose exponent `E`
bounds every product and accumulator binade: either `E = 0`, or the summand's lane grid `G`
is at least `E` and clears the lane's anchor, and `λ_a + λ_b ≥ 128·G + 45952`. -/
theorem not_skippable (rpc : ℕ) (a b lamA lamB : ℕ → ℕ) (E : ℕ)
    (hbytes : ∀ v, a v < 256 ∧ b v < 256)
    (hP : ∀ u < 32 * rpc, Spec.prodMag a b u ≠ 0 →
      0 < E ∧ Int.log 2 (Spec.prodMag a b u) + 139 ≤ E)
    (hA : ∀ n < 32 * rpc / 16, Spec.accMag a b (n + 1) ≠ 0 →
      0 < E ∧ Int.log 2 (Spec.accMag a b (n + 1)) + 139 ≤ E)
    (u : ℕ) (hu : u < 32 * rpc)
    (hclear : E = 0 ∨ ∃ G : ℕ, E ≤ G
      ∧ (∀ M, Spec.laneAnchor a b (u / 8) = some M → M + 147 ≤ G)
      ∧ 128 * G + 45952 ≤ lamA u + lamB u) :
    ¬ Spec.skippable (32 * rpc) a b lamA lamB u := by
  have hM := cellMaxMag_le (32 * rpc) a b E hP hA
  -- a live lane has a nonzero product, so `E > 0`
  have hlane : ∀ M, Spec.laneAnchor a b (u / 8) = some M → 0 < E := by
    intro M hM'
    obtain ⟨j, hj, p, hp⟩ := laneMax_live hM'
    have := productMag_ne_zero_of_live (hbytes _).1 (hbytes _).2 hp
    exact (hP (8 * (u / 8) + j) (by omega) this).1
  unfold Spec.skippable Spec.gridQ
  rcases hclear with hE | ⟨G, hEG, hG, hlam⟩
  · subst hE
    have h1 : Spec.laneAnchor a b (u / 8) = none := by
      rcases hx : Spec.laneAnchor a b (u / 8) with _ | M
      · rfl
      · exact absurd (hlane M hx) (lt_irrefl 0)
    have h2 : Spec.cellMaxMag (32 * rpc) a b = 0 := by
      by_contra h; exact absurd (hM h).1 (lt_irrefl 0)
    simp [h1, h2]
  · have h2 : Spec.cellMaxMag (32 * rpc) a b ≠ 0 →
        Int.log 2 (Spec.cellMaxMag (32 * rpc) a b) - 18 + 157 ≤ (G : ℤ) := by
      intro h; have := (hM h).2; omega
    rcases hx : Spec.laneAnchor a b (u / 8) with _ | M <;>
      by_cases hz : Spec.cellMaxMag (32 * rpc) a b = 0 <;> simp only [hz, Option.map_none,
        Option.map_some, ↓reduceIte, not_false_eq_true, not_lt]
    all_goals first
      | (have := h2 hz; push_cast; omega)
      | (have := hG _ hx; have := h2 hz; push_cast; omega)
      | (have := hG _ hx; push_cast; omega)

/-- Counting: if every summand with `P` has its flag `Q (u / 32) (u % 32)` set, the number of
summands with `P` is at most the number of set flags. -/
theorem census_count (R : ℕ) (P : ℕ → Prop) [DecidablePred P] (Q : ℕ → ℕ → Prop)
    [∀ d p, Decidable (Q d p)] (h : ∀ u < 32 * R, P u → Q (u / 32) (u % 32)) :
    ((List.range (32 * R)).filter fun u => decide (P u)).length
      ≤ ∑ d ∈ Finset.range R, ((Finset.range 32).filter (Q d)).card := by
  have e1 : ((List.range (32 * R)).filter fun u => decide (P u)).length
      = ((Finset.range (32 * R)).filter P).card := by
    rw [← List.toFinset_card_of_nodup (List.nodup_range.filter _)]
    congr 1; ext u; simp
  have e2 : ∑ d ∈ Finset.range R, ((Finset.range 32).filter (Q d)).card
      = ((Finset.range R ×ˢ Finset.range 32).filter (fun x => Q x.1 x.2)).card := by
    rw [Finset.card_filter, Finset.sum_product]
    exact Finset.sum_congr rfl fun d _ => Finset.card_filter _ _
  rw [e1, e2]
  apply Finset.card_le_card_of_injOn (fun u => (u / 32, u % 32))
  · intro u hu
    simp only [Finset.coe_filter, Finset.mem_range, Set.mem_ofPred_eq, Finset.mem_product] at hu ⊢
    exact ⟨⟨by omega, by omega⟩, h u hu.1 hu.2⟩
  · intro u1 _ u2 _ he
    simp only [Prod.mk.injEq] at he
    omega

/-! ## One row of the cell -/

/-- A nonzero accumulator output of step `s` has binade `R − 127` with `R + 12 ≤ E`. -/
theorem acc_binade_le {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (E : ℕ)
    (hstep : ∀ s < 2, ∀ R : ℕ, R ≤ 254 → lv (colStep s).sumIsZero = 0 →
      lv (colStep s).outExponent = (R : Fp) → R + 12 ≤ E)
    (s : ℕ) (hs : s < 2) (a b : ℕ → ℕ) (n acc : ℕ) (hp : Spec.cellPrefix a b n = some acc)
    (hrep : AccRep (lv (colStep s).outSign) (lv (colStep s).outExponent)
      (lv (colStep s).outSignificand) acc)
    (hz : lv (colStep s).sumIsZero = 1 ↔ acc = 0) (hne : Spec.accMag a b n ≠ 0) :
    0 < E ∧ Int.log 2 (Spec.accMag a b n) + 139 ≤ E := by
  unfold Spec.accMag at hne ⊢
  rw [hp] at hne ⊢
  simp only at hne ⊢
  rcases hrep with ⟨-, -, -, h0⟩ | ⟨sg, R, m, -, hR1, hR2, hm1, hm2, -, he, -, hacc⟩
  · rw [h0, fp32Mag_zero] at hne; exact absurd rfl hne
  · obtain ⟨-, hlog⟩ := fp32Mag_normal sg R m (by omega) (by omega) hm1 hm2
    rw [← hacc] at hlog
    have hbit := (step_row_facts lv nv pi hC hL s hs).2.2.2.1
    have hz0 : lv (colStep s).sumIsZero = 0 := by
      rcases bit_of_mul hbit with h | h
      · exact h
      · exfalso; have := hz.1 h; rw [hacc] at this; omega
    have := hstep s hs R hR2 hz0 he
    rw [hlog]
    constructor <;> omega

/-- **The census, one row of a cell.** Row `d` of a cell with operand vectors `a`, `b` and
lambdas `lamA`, `lamB`: its `e_cell` is a natural `E` bounding the binade of every nonzero
product of positions `32d … 32d+31` and of the two accumulators it outputs (steps `2d+1`,
`2d+2`); its skip flags are bits, and an unset flag means `E = 0` or a grid `G ≥ E` that clears
the summand's lane anchor and `λ_a + λ_b ≥ 128·G + 45952`. -/
theorem census_cell_row {lv nv pi : Row Fp} (hC : RowConstraints lv nv pi)
    (hL : RowLookups lv nv pi) (a b lamA lamB : ℕ → ℕ) (hlamA : ∀ m, lamA m < 65536)
    (hlamB : ∀ m, lamB m < 65536) (d : ℕ)
    (hb : ∀ u < 32, codeA lv u = a (32 * d + u) ∧ codeB lv u = b (32 * d + u)
      ∧ lv (278 + u) = (lamA (32 * d + u) : Fp) ∧ lv (310 + u) = (lamB (32 * d + u) : Fp))
    (hlanes : ∀ l < 4, ∃ L : Spec.Lane, LaneCensusRep lv l L)
    (acc1 acc2 : ℕ) (p1 : Spec.cellPrefix a b (2 * d + 1) = some acc1)
    (o1 : AccRep (lv (colStep 0).outSign) (lv (colStep 0).outExponent)
      (lv (colStep 0).outSignificand) acc1)
    (p2 : Spec.cellPrefix a b (2 * d + 2) = some acc2)
    (o2 : AccRep (lv (colStep 1).outSign) (lv (colStep 1).outExponent)
      (lv (colStep 1).outSignificand) acc2)
    (z1 : lv (colStep 0).sumIsZero = 1 ↔ acc1 = 0) (z2 : lv (colStep 1).sumIsZero = 1 ↔ acc2 = 0) :
    ∃ E : ℕ, lv 276 = (E : Fp) ∧ E ≤ 411
      ∧ (∀ p < 32, Spec.prodMag a b (32 * d + p) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.prodMag a b (32 * d + p)) + 139 ≤ E)
      ∧ (∀ e < 2, Spec.accMag a b (2 * d + e + 1) ≠ 0 →
          0 < E ∧ Int.log 2 (Spec.accMag a b (2 * d + e + 1)) + 139 ≤ E)
      ∧ ∀ p < 32, (lv (342 + p) = 0 ∨ lv (342 + p) = 1)
          ∧ (lv (342 + p) = 0 → E = 0 ∨ ∃ G : ℕ, E ≤ G
              ∧ (∀ M, Spec.laneAnchor a b (4 * d + p / 8) = some M → M + 147 ≤ G)
              ∧ 128 * G + 45952 ≤ lamA (32 * d + p) + lamB (32 * d + p)) := by
  obtain ⟨L, hLc⟩ : ∃ L : ℕ → Spec.Lane, ∀ l < 4, LaneCensusRep lv l (L l) :=
    ⟨fun l => if hl : l < 4 then (hlanes l hl).choose else ⟨0, 0⟩,
      fun l hl => by simp only [hl, ↓reduceDIte]; exact (hlanes l hl).choose_spec⟩
  obtain ⟨E, G, hE, hEle, hbin, hstep, hlane, -, -, hflags, -⟩ :=
    census_row lv nv pi hC hL L hLc (fun i => lamA (32 * d + i)) (fun i => lamB (32 * d + i))
      (fun i hi => ⟨hlamA _, hlamB _, (hb i hi).2.2.1, (hb i hi).2.2.2⟩)
  refine ⟨E, hE, hEle, ?_, ?_, ?_⟩
  · intro p hp hne
    have hiff := ((hLc (p / 8) (by omega)).2.2.2 (p % 8) (Nat.mod_lt _ (by norm_num))).2.2
    rw [Nat.div_add_mod] at hiff
    have hle := hbin p hp
    unfold Spec.prodMag at hne ⊢
    rw [← (hb p hp).1, ← (hb p hp).2.1] at hne ⊢
    have hb0 : binadeOf (codeA lv p) (codeB lv p) ≠ 0 := fun h => hne (hiff.1 h)
    unfold binadeOf at hle hb0
    simp only [hne, ↓reduceIte] at hle hb0
    have := Int.self_le_toNat (Int.log 2 (Spec.productMag (codeA lv p) (codeB lv p)) + 139)
    constructor <;> omega
  · intro e he hne
    interval_cases e
    · exact acc_binade_le hC hL E hstep 0 (by norm_num) a b _ acc1 p1 o1 z1 hne
    · exact acc_binade_le hC hL E hstep 1 (by norm_num) a b _ acc2 p2 o2 z2 hne
  · intro p hp
    obtain ⟨hbit, -, hclr⟩ := hflags p hp
    refine ⟨hbit, fun h0 => ?_⟩
    rcases hclr h0 with h | h
    · exact Or.inl h
    · right
      obtain ⟨-, -, hEG, hXG⟩ := hlane (p / 8) (by omega)
      refine ⟨G (p / 8), hEG, fun M hM => ?_, h⟩
      have hmax := (hLc (p / 8) (by omega)).2.2.1
      have hcongr : Spec.laneAnchor a b (4 * d + p / 8)
          = Spec.laneMax (fun j => codeA lv (8 * (p / 8) + j)) (fun j => codeB lv (8 * (p / 8) + j)) := by
        unfold Spec.laneAnchor
        apply laneMax_congr
        intro j hj
        rw [(hb _ (by omega)).1, (hb _ (by omega)).2.1]
        exact ⟨by congr 1; omega, by congr 1; omega⟩
      rw [hcongr, hmax] at hM
      by_cases hX : (L (p / 8)).X = 0
      · simp [hX] at hM
      · simp only [hX, ↓reduceIte, Option.some.injEq] at hM
        have := hXG hX
        omega

end TensixFormal
