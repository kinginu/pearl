import TensixFormal.Rep

/-!
# Census groups MT14 to MT16: the row-level facts

One row's census columns, read from the extracted constraints and lookups: the cell exponent
`e_cell` bounds every product binade and every nonzero step's output exponent (MT14), the lane
grids bound `e_cell` and the live lanes' anchors, the skip flags are bits that vanish on padding
rows and on zero cells, and an unskipped summand of a nonzero cell clears the grid (MT15).
The two-row lemmas give `e_cell` constant inside a cell and the `cell_skips` recurrence (MT16).
-/

namespace TensixFormal

open Air

/-! ## Shapes of the extracted objects, by index -/

theorem skip_constraint_shape (lv nv pi : Row Fp) (i : ℕ) (hi : i < 32) :
    Air.constraint (144 + 3 * i) lv nv pi = -(lv (342 + i)) + lv (342 + i) * lv (342 + i)
      ∧ Air.constraint (145 + 3 * i) lv nv pi = lv 1 * lv (342 + i)
      ∧ Air.constraint (146 + 3 * i) lv nv pi = lv (342 + i) - lv 277 * lv (342 + i)
      ∧ Air.kind (144 + 3 * i) = .everyRow ∧ Air.kind (145 + 3 * i) = .everyRow
      ∧ Air.kind (146 + 3 * i) = .everyRow := by
  interval_cases i <;> exact ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem bytes_lookup_shape (lv nv pi : Row Fp) (k : ℕ) (hk : k < 16) :
    Air.lookup (96 + k) lv nv pi =
      { table := .Bytes2, keys := [-(lv (139 + 2 * k)) + lv 276, -(lv (140 + 2 * k)) + lv 276],
        values := [], filter := 1 } := by
  interval_cases k <;> rfl

theorem grid_lookup_shape (lv nv pi : Row Fp) (l : ℕ) (hl : l < 4) :
    Air.lookup (112 + 2 * l) lv nv pi =
      { table := .Range16, keys := [lv (176 + 6 * l) - lv 276], values := [], filter := 1 }
    ∧ Air.lookup (113 + 2 * l) lv nv pi =
      { table := .Range16,
        keys := [-(lv (171 + 6 * l)) - 128 * lv (172 + 6 * l) + lv (176 + 6 * l)],
        values := [], filter := 1 } := by
  interval_cases l <;> exact ⟨rfl, rfl⟩

theorem step_lookup_shape (lv nv pi : Row Fp) (s : ℕ) (hs : s < 2) :
    Air.lookup (120 + s) lv nv pi =
      { table := .Range16, keys := [-(12) - lv (colStep s).outExponent + lv 276], values := [],
        filter := 1 - lv (colStep s).sumIsZero } := by
  interval_cases s <;> rfl

theorem clear_lookup_shape (lv nv pi : Row Fp) (i : ℕ) (hi : i < 32) :
    Air.lookup (122 + i) lv nv pi =
      { table := .Range16,
        keys := [-(45952) - 128 * lv (176 + 6 * (i / 8)) + lv (278 + i) + lv (310 + i)],
        values := [], filter := lv 277 * (1 - lv (342 + i)) } := by
  interval_cases i <;> rfl

/-! ## Small facts -/

theorem natCast_inj_of_lt {a b : ℕ} (ha : a < 18446744069414584321) (hb : b < 18446744069414584321) (h : (a : Fp) = (b : Fp)) :
    a = b := by
  have := congrArg ZMod.val h
  rwa [ZMod.val_natCast, ZMod.val_natCast, Nat.mod_eq_of_lt ha, Nat.mod_eq_of_lt hb] at this

theorem bit_of_eq (x : Fp) (h : -x + x * x = 0) : x = 0 ∨ x = 1 := by
  have : x * (x - 1) = 0 := by linear_combination h
  rcases mul_eq_zero.1 this with h0 | h1
  · exact Or.inl h0
  · exact Or.inr (by linear_combination h1)

/-- The unbiased exponent of a decoded operand is at most 8. -/
theorem decode_exp_le_eight {x : ℕ} {s : Bool} {q : ℕ} {E : ℤ} (h : Spec.decode x = .val s q E) :
    E ≤ 8 := by
  unfold Spec.decode at h
  have he : (x >>> 3) &&& 15 ≤ 15 := Nat.and_le_right
  have hm : Nat.log 2 (x &&& 7) ≤ 2 :=
    (Nat.log_mono_right (Nat.and_le_right : x &&& 7 ≤ 7)).trans (by decide)
  dsimp only at h
  split_ifs at h <;> cases h <;> omega

/-- A lane's `M_L` is at most 16, so its `X_L = M_L + 127` is at most 143. -/
theorem laneMax_le_sixteen {a b : ℕ → ℕ} {M : ℤ} (h : Spec.laneMax a b = some M) : M ≤ 16 := by
  obtain ⟨p, hp, rfl⟩ := List.mem_map.1 (List.max?_mem h)
  obtain ⟨j, _, hj⟩ := List.mem_filterMap.1 hp
  unfold Spec.liveProduct at hj
  split at hj
  · next ha hb =>
    cases hj
    have := decode_exp_le_eight ha
    have := decode_exp_le_eight hb
    show _ + _ ≤ (16 : ℤ)
    omega
  · cases hj

theorem lane_X_le (lv : Row Fp) (l : ℕ) (L : Spec.Lane) (h : LaneCensusRep lv l L) : L.X ≤ 143 := by
  obtain ⟨_, _, hM, _⟩ := h
  by_cases hX : L.X = 0
  · omega
  · simp only [hX, ↓reduceIte] at hM
    have := laneMax_le_sixteen hM
    omega

/-! ## Row facts, one index at a time -/

theorem constraint_of (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (i : ℕ) (hi : i < 243)
    (hk : Air.kind i = .everyRow) : Air.constraint i lv nv pi = 0 :=
  hC i (by unfold Air.numConstraints; omega) hk

theorem skip_flag_facts (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (i : ℕ) (hi : i < 32) :
    (lv (342 + i) = 0 ∨ lv (342 + i) = 1) ∧ (lv 1 = 1 → lv (342 + i) = 0)
      ∧ (lv 277 = 0 → lv (342 + i) = 0) := by
  obtain ⟨s0, s1, s2, k0, k1, k2⟩ := skip_constraint_shape lv nv pi i hi
  have h0 := constraint_of lv nv pi hC _ (by omega) k0
  have h1 := constraint_of lv nv pi hC _ (by omega) k1
  have h2 := constraint_of lv nv pi hC _ (by omega) k2
  rw [s0] at h0; rw [s1] at h1; rw [s2] at h2
  refine ⟨bit_of_eq _ h0, fun hp => ?_, fun hc => ?_⟩
  · rw [hp, one_mul] at h1; exact h1
  · rw [hc, zero_mul, sub_zero] at h2; exact h2

theorem binade_gap (lv nv pi : Row Fp) (hL : RowLookups lv nv pi) (i : ℕ) (hi : i < 32) :
    ∃ n : ℕ, n < 256 ∧ lv 276 - lv (139 + i) = (n : Fp) := by
  have h := hL (96 + i / 2) (by unfold Air.numLookups; omega)
  rw [bytes_lookup_shape lv nv pi (i / 2) (by omega)] at h
  obtain ⟨⟨n0, hn0, e0⟩, ⟨n1, hn1, e1⟩⟩ := h rfl
  rcases Nat.even_or_odd' i with ⟨k, rfl | rfl⟩
  · have hk : 2 * k / 2 = k := by omega
    rw [hk] at e0
    exact ⟨n0, hn0, by rw [← e0]; ring⟩
  · have hk : (2 * k + 1) / 2 = k := by omega
    have hc : 139 + (2 * k + 1) = 140 + 2 * k := by omega
    rw [hk] at e1
    exact ⟨n1, hn1, by rw [hc, ← e1]; ring⟩

theorem range16_of {lk : Air.Lookup Fp} (h : lk.Holds) {x : Fp} (ht : lk.table = .Range16)
    (hk : lk.keys = [x]) (hv : lk.values = []) (hf : lk.filter = 1) :
    ∃ n : ℕ, n < 65536 ∧ x = (n : Fp) := by
  have := h hf
  rw [ht, hk, hv] at this
  exact this

/-! ## MT14 to MT16 on one row -/

/-- **Census, one row.** `e_cell` is a natural `E ≤ 411` at least every product binade and
`R + 12` for every nonzero step's output exponent `R`; lane `l`'s grid is a natural `G l ≥ E`
and at least `X_L + 20` for a live lane; skip flags are bits, vanish on padding rows, and an
unskipped summand of a nonzero cell has `λ_a + λ_b ≥ 128·G + 45952`. -/
theorem census_row (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (L : ℕ → Spec.Lane) (hLc : ∀ l < 4, LaneCensusRep lv l (L l))
    (lamA lamB : ℕ → ℕ)
    (hlam : ∀ i < 32, lamA i < 65536 ∧ lamB i < 65536 ∧ lv (278 + i) = (lamA i : Fp)
      ∧ lv (310 + i) = (lamB i : Fp)) :
    ∃ (E : ℕ) (G : ℕ → ℕ),
      lv 276 = (E : Fp) ∧ E ≤ 411
      ∧ (∀ i < 32, binadeOf (codeA lv i) (codeB lv i) ≤ E)
      ∧ (∀ s < 2, ∀ R : ℕ, R ≤ 254 → lv (colStep s).sumIsZero = 0 →
          lv (colStep s).outExponent = (R : Fp) → R + 12 ≤ E)
      ∧ (∀ l < 4, lv (176 + 6 * l) = (G l : Fp) ∧ G l ≤ E + 65535
          ∧ E ≤ G l ∧ ((L l).X ≠ 0 → (L l).X + 20 ≤ G l))
      ∧ (lv 277 = 0 ∨ lv 277 = 1) ∧ (lv 277 = 0 → E = 0)
      ∧ (∀ i < 32, (lv (342 + i) = 0 ∨ lv (342 + i) = 1)
          ∧ (lv 277 = 0 → lv (342 + i) = 0)
          ∧ (lv (342 + i) = 0 → E = 0 ∨ 128 * G (i / 8) + 45952 ≤ lamA i + lamB i))
      ∧ (lv 1 = 1 → ∀ i < 32, lv (342 + i) = 0) := by
  -- binades: `b_i = binadeOf …` with `b_i ≤ 156`, read from the lane census representation
  have hbin : ∀ i < 32, lv (139 + i) = (binadeOf (codeA lv i) (codeB lv i) : Fp)
      ∧ binadeOf (codeA lv i) (codeB lv i) ≤ 156 := by
    intro i hi
    have h := ((hLc (i / 8) (by omega)).2.2.2 (i % 8) (Nat.mod_lt _ (by norm_num)))
    rw [Nat.div_add_mod] at h
    exact ⟨h.1, h.2.1⟩
  -- E from binade 0
  obtain ⟨n0, hn0, e0⟩ := binade_gap lv nv pi hL 0 (by norm_num)
  obtain ⟨hb0, hb0le⟩ := hbin 0 (by norm_num)
  set E := binadeOf (codeA lv 0) (codeB lv 0) + n0 with hEdef
  have hE : lv 276 = (E : Fp) := by
    rw [hEdef]; push_cast; rw [← hb0]; linear_combination e0
  have hEle : E ≤ 411 := by omega
  have hbinE : ∀ i < 32, binadeOf (codeA lv i) (codeB lv i) ≤ E := by
    intro i hi
    obtain ⟨n, hn, e⟩ := binade_gap lv nv pi hL i hi
    obtain ⟨hb, hble⟩ := hbin i hi
    have : (E : Fp) = ((binadeOf (codeA lv i) (codeB lv i) + n : ℕ) : Fp) := by
      push_cast; rw [← hb, ← hE]; linear_combination e
    have := natCast_inj_of_lt (by omega) (by omega) this
    omega
  -- cell_nonzero
  have h138 := constraint_of lv nv pi hC 138 (by norm_num) rfl
  have h139 := constraint_of lv nv pi hC 139 (by norm_num) rfl
  rw [Air.constraint_at_138, Air.constraint_138] at h138
  rw [Air.constraint_at_139, Air.constraint_139] at h139
  have hc := bit_of_eq _ h138
  have hc0 : lv 277 = 0 → E = 0 := by
    intro h
    rw [h, mul_zero, sub_zero, hE] at h139
    exact natCast_inj_of_lt (by omega) (by norm_num) (by rw [h139]; simp)
  -- grids
  let G : ℕ → ℕ := fun l => (lv (176 + 6 * l)).val
  have hG : ∀ l, lv (176 + 6 * l) = (G l : Fp) := fun l => (ZMod.natCast_zmod_val _).symm
  have hlane : ∀ l < 4, lv (176 + 6 * l) = (G l : Fp) ∧ G l ≤ E + 65535
      ∧ E ≤ G l ∧ ((L l).X ≠ 0 → (L l).X + 20 ≤ G l) := by
    intro l hl
    obtain ⟨s1, s2⟩ := grid_lookup_shape lv nv pi l hl
    have h1 := hL (112 + 2 * l) (by unfold Air.numLookups; omega)
    have h2 := hL (113 + 2 * l) (by unfold Air.numLookups; omega)
    rw [s1] at h1; rw [s2] at h2
    obtain ⟨n1, hn1, e1⟩ := range16_of h1 rfl rfl rfl rfl
    obtain ⟨n2, hn2, e2⟩ := range16_of h2 rfl rfl rfl rfl
    have hGlt : G l < 18446744069414584321 := ZMod.val_lt _
    have hGE : G l = E + n1 := by
      apply natCast_inj_of_lt hGlt (by omega)
      push_cast; rw [← hG, ← hE]; linear_combination e1
    refine ⟨hG l, by omega, by omega, fun hX => ?_⟩
    obtain ⟨hlive, hanchor, -, -⟩ := hLc l hl
    have hX143 := lane_X_le lv l (L l) (hLc l hl)
    simp only [hX, ↓reduceIte] at hlive
    unfold colLaneLive at hlive
    unfold colLaneAnchor at hanchor
    have hl1 : 171 + 6 * l + 1 = 172 + 6 * l := by omega
    rw [hl1] at hlive
    have : G l = ((L l).X - 108) + 128 + n2 := by
      apply natCast_inj_of_lt hGlt (by omega)
      rw [Nat.cast_add, Nat.cast_add, ← hanchor]
      push_cast
      rw [← hG, ← e2, hlive]
      ring
    omega
  refine ⟨E, G, hE, hEle, hbinE, ?_, hlane, hc, hc0, ?_, ?_⟩
  · -- MT14 step: e_cell ≥ out_exponent + 12 on a nonzero step
    intro s hs R hR hz hout
    have h := hL (120 + s) (by unfold Air.numLookups; omega)
    rw [step_lookup_shape lv nv pi s hs] at h
    obtain ⟨n, hn, e⟩ := range16_of h rfl rfl rfl (by show 1 - _ = (1 : Fp); rw [hz, sub_zero])
    have : (E : Fp) = ((R + 12 + n : ℕ) : Fp) := by
      push_cast; rw [← hE, ← e, hout]; ring
    have := natCast_inj_of_lt (by omega) (by omega) this
    omega
  · intro i hi
    obtain ⟨hbit, -, hz⟩ := skip_flag_facts lv nv pi hC i hi
    refine ⟨hbit, hz, fun hf => ?_⟩
    rcases hc with hc | hc
    · exact Or.inl (hc0 hc)
    · right
      have h := hL (122 + i) (by unfold Air.numLookups; omega)
      rw [clear_lookup_shape lv nv pi i hi] at h
      obtain ⟨n, hn, e⟩ := range16_of h rfl rfl rfl (by show _ * _ = (1 : Fp); rw [hc, hf]; ring)
      obtain ⟨ha, hb, hla, hlb⟩ := hlam i hi
      obtain ⟨-, hGle, -, -⟩ := hlane (i / 8) (by omega)
      have : ((lamA i + lamB i : ℕ) : Fp) = ((128 * G (i / 8) + 45952 + n : ℕ) : Fp) := by
        push_cast; rw [← hla, ← hlb, ← hG, ← e]; ring
      have := natCast_inj_of_lt (by omega) (by omega) this
      omega
  · intro hp i hi
    exact (skip_flag_facts lv nv pi hC i hi).2.1 hp

/-! ## Two-row facts (MT14, MT16) and the first row -/

/-- MT14, `e_cell` is constant inside a cell: `(1 - is_cell_final)(e_cell' - e_cell) = 0`. -/
theorem ecell_next (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (h0 : lv 0 = 0) :
    nv 276 = lv 276 := by
  have h := constraint_of lv nv pi hC 137 (by norm_num) rfl
  rw [Air.constraint_at_137, Air.constraint_137, h0] at h
  linear_combination h

/-- MT16, inside a cell: `cell_skips' = cell_skips + Σ skip_flag'`. -/
theorem skips_next_step (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (h0 : lv 0 = 0) :
    nv 374 = lv 374 + ∑ i ∈ Finset.range 32, nv (342 + i) := by
  have h := constraint_of lv nv pi hC 242 (by norm_num) rfl
  rw [Air.constraint_at_242, Air.constraint_242, h0] at h
  simp only [Finset.sum_range_succ, Finset.sum_range_zero]
  linear_combination h

/-- MT16, after a cell-final row: `cell_skips' = Σ skip_flag'`. -/
theorem skips_next_reset (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (h0 : lv 0 = 1) :
    nv 374 = ∑ i ∈ Finset.range 32, nv (342 + i) := by
  have h := constraint_of lv nv pi hC 241 (by norm_num) rfl
  rw [Air.constraint_at_241, Air.constraint_241, h0] at h
  simp only [Finset.sum_range_succ, Finset.sum_range_zero]
  linear_combination h

theorem kind_240 : Air.kind 240 = .firstRow := rfl

/-- MT16 on the first row: `cell_skips = Σ skip_flag`. -/
theorem skips_first_row (lv nv pi : Row Fp) (h : Air.constraint 240 lv nv pi = 0) :
    lv 374 = ∑ i ∈ Finset.range 32, lv (342 + i) := by
  rw [Air.constraint_at_240, Air.constraint_240] at h
  simp only [Finset.sum_range_succ, Finset.sum_range_zero]
  linear_combination h

/-! ## Counting skip flags -/

/-- With bit-valued flags, the flag sum is the number of set flags. -/
theorem skip_sum_eq_card (lv : Row Fp) (hbits : ∀ i < 32, lv (342 + i) = 0 ∨ lv (342 + i) = 1) :
    ∑ i ∈ Finset.range 32, lv (342 + i)
      = ((((Finset.range 32).filter (fun i => lv (342 + i) = 1)).card : ℕ) : Fp) := by
  rw [Finset.card_filter, Nat.cast_sum]
  apply Finset.sum_congr rfl
  intro i hi
  rcases hbits i (Finset.mem_range.1 hi) with h | h <;> simp [h]

theorem skip_sum_eq_card_of_row (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) :
    ∑ i ∈ Finset.range 32, lv (342 + i)
      = ((((Finset.range 32).filter (fun i => lv (342 + i) = 1)).card : ℕ) : Fp) :=
  skip_sum_eq_card lv fun i hi => (skip_flag_facts lv nv pi hC i hi).1

theorem skip_card_le (lv : Row Fp) :
    ((Finset.range 32).filter (fun i => lv (342 + i) = 1)).card ≤ 32 :=
  (Finset.card_filter_le _ _).trans (by simp)

end TensixFormal
