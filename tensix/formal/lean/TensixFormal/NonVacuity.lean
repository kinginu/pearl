import TensixFormal.TraceSmallFast

/-!
# The hypotheses of `matmul_tensix_sound` are met by an honest trace

The small honest trace written by the Rust witness generator (`TraceSmall.lean`: `h = w = 2`,
`k = 64`, `rpc = 2`, 128 rows, 8 of them live) satisfies every hypothesis of
`matmul_tensix_sound`, with the trace's own operand codes and lambdas as the committed data.
Every check is a kernel evaluation (`decide +kernel`) on the fast form of the trace
(`TraceSmallFast.lean`), transported to the trace itself by `traceSmall_eq`, `codeSmall_eq`
and `lamSmall_eq`. Every lookup and channel filter of the trace is 0 or 1, so no hypothesis is
met only because a filter takes some other value.

`traceSmall_cells` is the instance of the theorem; four rows export, and
`traceSmall_cell_values` derives from the theorem, not from a run of `Spec.cell`, that the
specification's cell values are the native FP32 words and its census counts are at most the
exported skip counts.
-/

namespace TensixFormal

open Air

/-! ## Sizes and public inputs -/

theorem traceSmall_n : traceSmall.n = 128 := traceSmallRows_size

theorem piSmall_values : piSmall 0 = ((2 : ℕ) : Fp) ∧ piSmall 1 = ((2 : ℕ) : Fp)
    ∧ piSmall 2 = ((2 * 2 : ℕ) : Fp) ∧ piSmall 3 = ((2 * (32 * 2) : ℕ) : Fp) := by
  decide +kernel

/-! ## Constraints, lookups and the operand channel, row by row -/

set_option maxRecDepth 100000 in
theorem fastTrace_constraints : ∀ r < 128, ∀ i < 243, KindAppliesAt (Air.kind i) 128 r →
    Air.constraint i (fastTrace.row r) (fastTrace.row ((r + 1) % 128)) piSmall = 0 := by
  decide +kernel

set_option maxRecDepth 100000 in
theorem fastTrace_lookups : ∀ r < 128, ∀ i < 154,
    lookupCheck (Air.lookup i (fastTrace.row r) (fastTrace.row ((r + 1) % 128)) piSmall) = true := by
  decide +kernel

set_option maxRecDepth 100000 in
theorem fastTrace_operands : ∀ r < 128, operandCheck 2 2 64 fastCode fastLam (fastTrace.row r)
    (fastTrace.row ((r + 1) % 128)) piSmall = true := by
  decide +kernel

theorem traceSmall_satisfiesConstraints : traceSmall.SatisfiesConstraints piSmall := by
  rw [traceSmall_eq]
  exact fastTrace_constraints

theorem traceSmall_satisfiesLookups : traceSmall.SatisfiesLookups piSmall := by
  rw [traceSmall_eq]
  intro r hr i hi
  exact (lookupCheck_sound (fastTrace_lookups r hr i hi)).1

/-- Every lookup filter of the trace is 0 or 1. -/
theorem traceSmall_lookup_filters : ∀ r < traceSmall.n, ∀ i < numLookups,
    (Air.lookup i (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall).filter = 0
      ∨ (Air.lookup i (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall).filter = 1 := by
  rw [traceSmall_eq]
  intro r hr i hi
  exact (lookupCheck_sound (fastTrace_lookups r hr i hi)).2

theorem traceSmall_operandChannel : ∀ r < traceSmall.n,
    OperandChannel 2 2 (32 * 2) codeSmall lamSmall (traceSmall.row r)
      (traceSmall.row (traceSmall.next r)) piSmall := by
  rw [traceSmall_eq, codeSmall_eq, lamSmall_eq]
  intro r hr
  exact (operandCheck_sound (fastTrace_operands r hr)).1

/-- Every operand-channel filter of the trace is 0 or 1. -/
theorem traceSmall_operand_filters : ∀ r < traceSmall.n, ∀ i < numOperandLooking,
    (operandLooking i (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall).filter = 0
      ∨ (operandLooking i (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall).filter
        = 1 := by
  rw [traceSmall_eq]
  intro r hr
  exact (operandCheck_sound (fastTrace_operands r hr)).2

/-! ## The committed operand data -/

theorem fastCode_bytes : ∀ m < 256, fastCode m < 256 := by decide +kernel

theorem fastLam_lt : ∀ m < 256, fastLam m < 65536 := by decide +kernel

theorem codeSmall_bytes : OperandCodesAreBytes codeSmall := by
  rw [codeSmall_eq]
  intro m
  by_cases hm : m < 256
  · exact fastCode_bytes m hm
  · simp [fastCode, hm]

theorem lamSmall_lt (m : ℕ) : lamSmall m < 65536 := by
  rw [lamSmall_eq]
  by_cases hm : m < 256
  · exact fastLam_lt m hm
  · simp [fastLam, hm]

/-! ## Every hypothesis at once -/

/-- **Non-vacuity.** Some data meets every hypothesis of `matmul_tensix_sound` (here
`h = w = rpc = 2`, and the data is the small honest trace's). -/
theorem matmul_tensix_sound_hypotheses_satisfiable :
    ∃ (h w rpc : ℕ) (code lam : ℕ → ℕ) (t : Trace) (pi : Row Fp),
      0 < rpc ∧ OperandCodesAreBytes code ∧ (∀ m, lam m < 65536)
      ∧ pi 0 = (rpc : Fp) ∧ pi 1 = (w : Fp) ∧ pi 2 = ((h * w : ℕ) : Fp)
      ∧ pi 3 = ((h * (32 * rpc) : ℕ) : Fp)
      ∧ t.n ≤ glP ∧ rpc < glP ∧ h * w < glP ∧ h * (32 * rpc) + w * (32 * rpc) ≤ glP
      ∧ t.SatisfiesConstraints pi ∧ t.SatisfiesLookups pi
      ∧ (∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi)
      ∧ ∃ r < t.n, Exports (t.row r) (t.row (t.next r)) pi := by
  obtain ⟨h0, h1, h2, h3⟩ := piSmall_values
  refine ⟨2, 2, 2, codeSmall, lamSmall, traceSmall, piSmall, by norm_num, codeSmall_bytes,
    lamSmall_lt, h0, h1, h2, h3, by rw [traceSmall_n]; norm_num, by norm_num, by norm_num,
    by norm_num, traceSmall_satisfiesConstraints, traceSmall_satisfiesLookups,
    traceSmall_operandChannel, 1, by rw [traceSmall_n]; norm_num, ?_⟩
  rw [traceSmall_eq]
  show (cellResultLooked (fastTrace.row 1) (fastTrace.row 2) piSmall).filter = 1
  decide +kernel

/-! ## The theorem on this trace -/

/-- `matmul_tensix_sound` instantiated on the small honest trace (`k = 64`, `h·k = 128`). -/
theorem traceSmall_cells : ∀ r < traceSmall.n,
    Exports (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall →
      ∃ i j : ℕ, i < 2 ∧ j < 2
        ∧ exportedKey (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall
          = ((i * 2 + j : ℕ) : Fp)
        ∧ (∃ word : ℕ, Spec.cell 64 (fun u => codeSmall (i * 64 + u))
              (fun u => codeSmall (128 + j * 64 + u)) = some word
            ∧ word < 2 ^ 32
            ∧ exportedWordLo (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall
              = ((word % 65536 : ℕ) : Fp)
            ∧ exportedWordHi (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall
              = ((word / 65536 : ℕ) : Fp))
        ∧ ∃ n : ℕ,
          exportedSkips (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall = (n : Fp)
          ∧ n ≤ 64
          ∧ Spec.censusSkips 64 (fun u => codeSmall (i * 64 + u))
              (fun u => codeSmall (128 + j * 64 + u)) (fun u => lamSmall (i * 64 + u))
              (fun u => lamSmall (128 + j * 64 + u)) ≤ n := by
  obtain ⟨h0, h1, h2, h3⟩ := piSmall_values
  exact matmul_tensix_sound 2 2 2 (by norm_num) codeSmall lamSmall codeSmall_bytes lamSmall_lt
    traceSmall piSmall h0 h1 h2 h3 (by rw [traceSmall_n]; norm_num) (by norm_num) (by norm_num)
    (by norm_num) traceSmall_satisfiesConstraints traceSmall_satisfiesLookups
    traceSmall_operandChannel

instance (lv nv pi : Row Fp) : Decidable (Exports lv nv pi) := by
  unfold Exports; infer_instance

/-- Rows 1, 3, 5 and 7 export, and no other row does. -/
theorem fastTrace_exports : ∀ r < 128,
    (Exports (fastTrace.row r) (fastTrace.row ((r + 1) % 128)) piSmall
      ↔ r = 1 ∨ r = 3 ∨ r = 5 ∨ r = 7) := by
  decide +kernel

theorem traceSmall_exports : ∀ r < traceSmall.n,
    (Exports (traceSmall.row r) (traceSmall.row (traceSmall.next r)) piSmall
      ↔ r = 1 ∨ r = 3 ∨ r = 5 ∨ r = 7) := by
  rw [traceSmall_eq]
  exact fastTrace_exports

/-- The tuple exported by row `2c + 1`: cell `c`, the native word's 16-bit limbs, the native
skip count. -/
theorem fastTrace_export_values : ∀ c < 4,
    (cellResultLooked (fastTrace.row (2 * c + 1)) (fastTrace.row ((2 * c + 2) % 128))
        piSmall).columns
      = [(c : Fp), ((traceSmallCellWords.getD c 0 % 65536 : ℕ) : Fp),
        ((traceSmallCellWords.getD c 0 / 65536 : ℕ) : Fp), ((traceSmallCellSkips.getD c 0 : ℕ) : Fp)]
    ∧ traceSmallCellWords.getD c 0 < 2 ^ 32 ∧ traceSmallCellSkips.getD c 0 ≤ 64 := by
  decide +kernel

/-- **The conclusion exercised.** For each cell `c = i·2 + j`, the theorem forces the
specification's value to be the native FP32 word and its census count to be at most the native
skip count. -/
theorem traceSmall_cell_values : ∀ c < 4,
    Spec.cell 64 (fun u => codeSmall (c / 2 * 64 + u)) (fun u => codeSmall (128 + c % 2 * 64 + u))
        = some (traceSmallCellWords.getD c 0)
      ∧ Spec.censusSkips 64 (fun u => codeSmall (c / 2 * 64 + u))
          (fun u => codeSmall (128 + c % 2 * 64 + u)) (fun u => lamSmall (c / 2 * 64 + u))
          (fun u => lamSmall (128 + c % 2 * 64 + u)) ≤ traceSmallCellSkips.getD c 0 := by
  intro c hc
  have hr : 2 * c + 1 < traceSmall.n := by rw [traceSmall_n]; omega
  have hex := (traceSmall_exports (2 * c + 1) hr).2 (by omega)
  obtain ⟨i, j, hi, hj, hkey, ⟨word, hcell, hw, hlo, hhi⟩, n, hsk, hn, hcensus⟩ :=
    traceSmall_cells (2 * c + 1) hr hex
  obtain ⟨hcols, hW, hS⟩ := fastTrace_export_values c hc
  set W := traceSmallCellWords.getD c 0
  set S := traceSmallCellSkips.getD c 0
  have hnext : traceSmall.next (2 * c + 1) = (2 * c + 2) % 128 := by
    rw [Trace.next, traceSmall_n]
  rw [hnext, traceSmall_eq] at hkey hlo hhi hsk
  rw [exportedKey, hcols] at hkey
  rw [exportedWordLo, hcols] at hlo
  rw [exportedWordHi, hcols] at hhi
  rw [exportedSkips, hcols] at hsk
  simp only [List.getD_cons_zero, List.getD_cons_succ] at hkey hlo hhi hsk
  have hij : c = i * 2 + j := natCast_inj_of_lt (by omega) (by omega) hkey
  have hlo' : W % 65536 = word % 65536 := natCast_inj_of_lt (by omega) (by omega) hlo
  have hhi' : W / 65536 = word / 65536 := natCast_inj_of_lt (by omega) (by omega) hhi
  have hn' : S = n := natCast_inj_of_lt (by omega) (by omega) hsk
  have hwW : word = W := by omega
  have hci : c / 2 = i := by omega
  have hcj : c % 2 = j := by omega
  rw [hci, hcj, ← hwW, hn']
  exact ⟨hcell, hcensus⟩

end TensixFormal
