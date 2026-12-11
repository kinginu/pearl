import TensixFormal.Final
import TensixFormal.TraceSmall

/-!
# The small honest trace as a `Trace`, and a fast kernel form of it

`traceSmall`, `piSmall`, `codeSmall` and `lamSmall` read the generated arrays of
`TraceSmall.lean` directly. The kernel reads those arrays slowly (their literals are let-bound
chunks), so the same data is also held in balanced search trees (`NatTree`), built by evaluating
the arrays at elaboration time. The trees are not trusted: `traceSmall_eq`, `codeSmall_eq` and
`lamSmall_eq` prove, by a kernel comparison, that they hold exactly the arrays' values.

The second half gives Boolean checkers for lookup membership and for the operand channel with
soundness lemmas, so that `decide +kernel` can discharge the existential membership predicates.
-/

namespace TensixFormal

open Air

/-! ## Search trees over `ℕ` indices -/

/-- A balanced search tree: `node mid l r` holds the indices below `mid` in `l`. -/
inductive NatTree where
  | leaf (v : ℕ)
  | node (mid : ℕ) (l r : NatTree)

/-- The value stored at index `i`. -/
def NatTree.get (i : ℕ) : NatTree → ℕ
  | leaf v => v
  | node mid l r => if i < mid then get i l else get i r

open Lean Elab Term Meta in
/-- The tree of `vals[lo:hi]` as a term (`fuel` bounds the depth). -/
def mkNatTree (vals : Array ℕ) (lo hi : ℕ) : ℕ → Expr
  | 0 => mkApp (mkConst ``NatTree.leaf) (mkRawNatLit 0)
  | fuel + 1 =>
    if hi ≤ lo + 1 then mkApp (mkConst ``NatTree.leaf) (mkRawNatLit (vals.getD lo 0))
    else
      let mid := (lo + hi) / 2
      mkApp3 (mkConst ``NatTree.node) (mkRawNatLit mid) (mkNatTree vals lo mid fuel)
        (mkNatTree vals mid hi fuel)

open Lean Elab Term Meta in
/-- `nat_tree% a` evaluates the closed `Array ℕ` term `a` and elaborates to its search tree. -/
elab "nat_tree% " t:term : term => do
  let ty := mkApp (mkConst ``Array [0]) (mkConst ``Nat)
  let e ← instantiateMVars (← elabTermEnsuringType t ty)
  let vals ← unsafe evalExpr (Array ℕ) ty e
  return mkNatTree vals 0 vals.size 64

/-! ## The trace, its public inputs and its operand data -/

/-- The small honest trace: row `r`, column `c` is the generated value, 0 outside. -/
def traceSmall : Trace :=
  ⟨traceSmallRows.size, fun r c => (((traceSmallRows.getD r #[]).getD c 0 : ℕ) : Fp)⟩

/-- Public inputs `[rpc, w, h·w, h·k]` of the small trace. -/
def piSmall : Row Fp := fun i => ((traceSmallPublicInputs.getD i 0 : ℕ) : Fp)

/-- Committed operand codes at flat index `m`: `A` row-major below `h·k`, then `B`; 0 beyond. -/
def codeSmall (m : ℕ) : ℕ := (traceSmallACodes ++ traceSmallBCodes).getD m 0

/-- Committed lambdas, laid out as `codeSmall`. -/
def lamSmall (m : ℕ) : ℕ := (traceSmallALambdas ++ traceSmallBLambdas).getD m 0

set_option maxRecDepth 100000 in
noncomputable def rowsTree : NatTree := nat_tree% traceSmallRows.flatten

noncomputable def codesTree : NatTree := nat_tree% (traceSmallACodes ++ traceSmallBCodes)

noncomputable def lamsTree : NatTree := nat_tree% (traceSmallALambdas ++ traceSmallBLambdas)

noncomputable def fastRow (r c : ℕ) : ℕ :=
  if r < 128 ∧ c < 375 then rowsTree.get (375 * r + c) else 0

noncomputable def fastCode (m : ℕ) : ℕ := if m < 256 then codesTree.get m else 0

noncomputable def fastLam (m : ℕ) : ℕ := if m < 256 then lamsTree.get m else 0

/-- The fast form of `traceSmall` (`traceSmall_eq`). -/
noncomputable def fastTrace : Trace := ⟨128, fun r c => ((fastRow r c : ℕ) : Fp)⟩

theorem getD_of_toList_eq {a : Array ℕ} {n : ℕ} {f : ℕ → ℕ}
    (h : a.toList = (List.range n).map f) (c : ℕ) : a.getD c 0 = if c < n then f c else 0 := by
  have hs : a.size = n := by rw [← Array.length_toList, h]; simp
  rw [Array.getD_eq_getD_getElem?, ← Array.getElem?_toList, h]
  split_ifs with hc
  · simp [hc]
  · simp [hc]

set_option maxRecDepth 1000000 in
theorem traceSmallRows_size : traceSmallRows.size = 128 := by decide +kernel

set_option maxRecDepth 100000 in
theorem traceSmallRows_toList : ∀ r < 128,
    (traceSmallRows.getD r #[]).toList = (List.range 375).map (fastRow r) := by
  decide +kernel

theorem codes_toList : (traceSmallACodes ++ traceSmallBCodes).toList
    = (List.range 256).map fastCode := by
  decide +kernel

theorem lams_toList : (traceSmallALambdas ++ traceSmallBLambdas).toList
    = (List.range 256).map fastLam := by
  decide +kernel

theorem traceSmall_row (r c : ℕ) : (traceSmallRows.getD r #[]).getD c 0 = fastRow r c := by
  by_cases hr : r < 128
  · rw [getD_of_toList_eq (traceSmallRows_toList r hr) c]
    unfold fastRow
    split_ifs <;> first | rfl | omega
  · have : traceSmallRows.getD r #[] = #[] := by
      rw [Array.getD_eq_getD_getElem?, Array.getElem?_eq_none (by rw [traceSmallRows_size]; omega)]
      rfl
    rw [this]
    simp [fastRow, hr]

theorem traceSmall_eq : traceSmall = fastTrace := by
  unfold traceSmall fastTrace
  simp only [traceSmall_row, traceSmallRows_size]

theorem codeSmall_eq : codeSmall = fastCode := by
  funext m
  rw [codeSmall, getD_of_toList_eq codes_toList m, fastCode]
  split_ifs <;> rfl

theorem lamSmall_eq : lamSmall = fastLam := by
  funext m
  rw [lamSmall, getD_of_toList_eq lams_toList m, fastLam]
  split_ifs <;> rfl

/-! ## Boolean checkers for the membership predicates -/

/-- The five TENSIXALIGN values of the row `(a, b, s)`. -/
def alignOk (a b s : ℕ) (vA vE va vb vbin : Fp) : Bool :=
  decide (vA = (((tensixAlignRow a b s).1 : ℤ) : Fp)
    ∧ vE = (((tensixAlignRow a b s).2.1 : ℕ) : Fp)
    ∧ va = (((tensixAlignRow a b s).2.2.1 : ℕ) : Fp)
    ∧ vb = (((tensixAlignRow a b s).2.2.2.1 : ℕ) : Fp)
    ∧ vbin = (((tensixAlignRow a b s).2.2.2.2 : ℕ) : Fp))

/-- Membership in a table, with the witnesses read off the key's canonical representative. -/
def tableCheck : Table → List Fp → List Fp → Bool
  | .Range16, [k], [] => decide (k.val < 65536)
  | .Bytes2, [a, b], [] => decide (a.val < 256 ∧ b.val < 256)
  | .TensixShift, [k], [v] => decide (k.val ≤ 255 ∧ v = ((tensixShiftPower k.val : ℕ) : Fp))
  | .Width32, [k], [t, u] =>
    decide (1 ≤ k.val ∧ k.val ≤ 32 ∧ t = ((width32Trunc k.val : ℕ) : Fp)
      ∧ u = ((width32Lift k.val : ℕ) : Fp))
  | .TensixAlign, [k], [vA, vE, va, vb, vbin] =>
    decide (k.val / 65536 < 36)
      && alignOk (k.val % 256) (k.val / 256 % 256) (k.val / 65536) vA vE va vb vbin
  | _, _, _ => false

theorem tableCheck_sound : ∀ (t : Table) (ks vs : List Fp), tableCheck t ks vs = true →
    InTable t ks vs
  | .Range16, [k], [], h => by
    simp only [tableCheck, decide_eq_true_eq] at h
    exact ⟨k.val, h, (ZMod.natCast_zmod_val k).symm⟩
  | .Bytes2, [a, b], [], h => by
    simp only [tableCheck, decide_eq_true_eq] at h
    exact ⟨⟨a.val, h.1, (ZMod.natCast_zmod_val a).symm⟩, ⟨b.val, h.2, (ZMod.natCast_zmod_val b).symm⟩⟩
  | .TensixShift, [k], [v], h => by
    simp only [tableCheck, decide_eq_true_eq] at h
    exact ⟨k.val, h.1, (ZMod.natCast_zmod_val k).symm, h.2⟩
  | .Width32, [k], [t, u], h => by
    simp only [tableCheck, decide_eq_true_eq] at h
    exact ⟨k.val, h.1, h.2.1, (ZMod.natCast_zmod_val k).symm, h.2.2⟩
  | .TensixAlign, [k], [vA, vE, va, vb, vbin], h => by
    simp only [tableCheck, alignOk, Bool.and_eq_true, decide_eq_true_eq] at h
    obtain ⟨hs, h1, h2, h3, h4, h5⟩ := h
    refine ⟨k.val % 256, k.val / 256 % 256, k.val / 65536, Nat.mod_lt _ (by norm_num),
      Nat.mod_lt _ (by norm_num), hs, ?_, h1, h2, h3, h4, h5⟩
    have : k.val % 256 + 256 * (k.val / 256 % 256) + 65536 * (k.val / 65536) = k.val := by omega
    rw [this, ZMod.natCast_zmod_val]
  | .Range16, [], _, h | .Range16, _ :: _ :: _, _, h | .Range16, [_], _ :: _, h
  | .Bytes2, [], _, h | .Bytes2, [_], _, h | .Bytes2, _ :: _ :: _ :: _, _, h
  | .Bytes2, [_, _], _ :: _, h
  | .TensixShift, [], _, h | .TensixShift, _ :: _ :: _, _, h | .TensixShift, [_], [], h
  | .TensixShift, [_], _ :: _ :: _, h
  | .Width32, [], _, h | .Width32, _ :: _ :: _, _, h | .Width32, [_], [], h
  | .Width32, [_], [_], h | .Width32, [_], _ :: _ :: _ :: _, h
  | .TensixAlign, [], _, h | .TensixAlign, _ :: _ :: _, _, h | .TensixAlign, [_], [], h
  | .TensixAlign, [_], [_], h | .TensixAlign, [_], [_, _], h | .TensixAlign, [_], [_, _, _], h
  | .TensixAlign, [_], [_, _, _, _], h | .TensixAlign, [_], _ :: _ :: _ :: _ :: _ :: _ :: _, h =>
    by simp [tableCheck] at h

/-- A lookup instance whose filter is 0, or 1 with its tuple in the table. -/
def lookupCheck (lk : Lookup Fp) : Bool :=
  decide (lk.filter = 0) || (decide (lk.filter = 1) && tableCheck lk.table lk.keys lk.values)

theorem lookupCheck_sound {lk : Lookup Fp} (h : lookupCheck lk = true) :
    lk.Holds ∧ (lk.filter = 0 ∨ lk.filter = 1) := by
  simp only [lookupCheck, Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq] at h
  rcases h with h0 | ⟨h1, ht⟩
  · exact ⟨fun h1 => absurd (h0.symm.trans h1) zero_ne_one, Or.inl h0⟩
  · exact ⟨fun _ => tableCheck_sound _ _ _ ht, Or.inr h1⟩

instance (H W K m : ℕ) : Decidable (OperandPairIndex H W K m) := by
  unfold OperandPairIndex; infer_instance

/-- Every operand-channel instance has filter 0, or filter 1 and sends the operand tuple of the
even flat index its key names. -/
def operandCheck (H W K : ℕ) (code lam : ℕ → ℕ) (lv nv pi : Row Fp) : Bool :=
  (List.range numOperandLooking).all fun i =>
    decide ((operandLooking i lv nv pi).filter = 0)
      || (decide ((operandLooking i lv nv pi).filter = 1)
        && decide (OperandPairIndex H W K ((operandLooking i lv nv pi).columns.headD 0).val
          ∧ (operandLooking i lv nv pi).columns
            = operandTuple code lam ((operandLooking i lv nv pi).columns.headD 0).val))

theorem operandCheck_sound {H W K : ℕ} {code lam : ℕ → ℕ} {lv nv pi : Row Fp}
    (h : operandCheck H W K code lam lv nv pi = true) :
    OperandChannel H W K code lam lv nv pi
      ∧ ∀ i < numOperandLooking, (operandLooking i lv nv pi).filter = 0
          ∨ (operandLooking i lv nv pi).filter = 1 := by
  simp only [operandCheck, List.all_eq_true, List.mem_range, Bool.or_eq_true, Bool.and_eq_true,
    decide_eq_true_eq] at h
  refine ⟨fun i hi h1 => ?_, fun i hi => ?_⟩
  · rcases h i hi with h0 | ⟨-, hm⟩
    · exact absurd (h0.symm.trans h1) zero_ne_one
    · exact ⟨_, hm⟩
  · rcases h i hi with h0 | ⟨h1, -⟩
    · exact Or.inl h0
    · exact Or.inr h1

end TensixFormal
