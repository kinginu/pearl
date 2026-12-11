import TensixFormal.Generated
import TensixFormal.Field
import TensixFormal.Model

/-!
# What the two cross-table channels of the table mean

Trusted statement, like `Lookups.lean`. The channel halves of this table are extracted
(`Air.operandLooking`, `Air.cellResultLooked`); the other halves live in other tables, and
the cross-table argument is outside this development. The guarantee is taken as: a tuple sent
with filter 1 is one of the tuples the other side offers. Filters other than 0 or 1 are not
given a meaning. Rust references are to `zk-pow/src/v4/circuit/` on branch `tensix-pip`.

All definitions are about one row `(lv, nv, pi)`, so a trace-level statement can quantify
over rows.
-/

namespace TensixFormal

open Air

/-! ## Operand codes in (InputQuant to Matmul, circuit/ctl.rs:217)

Looking side, this table (matmul_tensix/ctl.rs:22-50): 16 instances for A, then 16 for B; instance
`i` sends `(BASE + 32·cell_step + 2(i mod 16), code_{2i'} + 256·code_{2i'+1}, λ_{2i'}, λ_{2i'+1})`
with filter `1 - is_padding`.

Looked side, InputQuant (input_quant_stark/ctl.rs:139-171): on each row `r` of the A slot,
`(r, out_code(r) + 256·out_code(r+1), λ(r), λ(r+1))` (byte pair and next-row lambda,
ctl.rs:40-51) with multiplicity `w·IS_EVEN_ROW·A_LIVE`; the B slot adds `h·k` to the key
(ctl.rs:63-66) and uses `h·B_LIVE`. InputQuant's constraints fix `ELEMENT_INDEX = r`
(stark.rs:2074-2078), `IS_EVEN_ROW = [r even]` (stark.rs:2080-2085) and
`LIVE = [r < bound]` with bounds `h·k` and `w·k` (stark.rs:2112-2133, 2191-2192). So the offered
tuples are those of the even element indices below the bound of each side; `r + 1` is then a
row of the same side.

Data: `code m` and `lam m` are the committed values at the flat index `m`: `m < H·K` is
`A[m / K][m % K]`, `H·K + n` is `B[n / K][n % K]` (InputQuant's per-side element index is the
row-major position). The multiplicities `w`, `h` only matter for counting, not for membership. -/

/-- The element keys InputQuant offers: even indices of A, and `H·K` plus even indices of B. -/
def OperandPairIndex (H W K m : ℕ) : Prop :=
  (2 ∣ m ∧ m < H * K) ∨ (H * K ≤ m ∧ 2 ∣ (m - H * K) ∧ m - H * K < W * K)

/-- The tuple InputQuant offers for the pair starting at flat index `m`. -/
def operandTuple (code lam : ℕ → ℕ) (m : ℕ) : List Fp :=
  [(m : Fp), ((code m + 256 * code (m + 1) : ℕ) : Fp), (lam m : Fp), (lam (m + 1) : Fp)]

/-- The operand channel's guarantee on one row: every looking instance with filter 1 sends a
tuple InputQuant offers. -/
def OperandChannel (H W K : ℕ) (code lam : ℕ → ℕ) (lv nv pi : Row Fp) : Prop :=
  ∀ i < numOperandLooking, (operandLooking i lv nv pi).filter = 1 →
    ∃ m, OperandPairIndex H W K m ∧ (operandLooking i lv nv pi).columns = operandTuple code lam m

/-- The exported codes are bytes: InputQuant exports DOWNSCALEREWRITE's output code, whose
lookup pins each component into `[0, 256)` (input_quant_stark/ctl.rs:131-133). A property of
InputQuant's data, stated separately from the channel. -/
def OperandCodesAreBytes (code : ℕ → ℕ) : Prop := ∀ m, code m < 256

/-! ## Cell results out (Matmul to XorFold, circuit/ctl.rs:222)

Looked side, this table (matmul_tensix/ctl.rs:53-71): `(out_row·W + out_col, f32_lo, f32_hi,
cell_skips)` with filter `is_cell_final·(1 - is_padding)`, `W` the public input `w`. XorFold's
looking instance (`ctl_cell_results_looking_xor_fold`) must find each of its tuples among the
rows where this filter is nonzero; the cell theorem is about those rows. -/

/-- The row exports a cell result. -/
def Exports (lv nv pi : Row Fp) : Prop := (cellResultLooked lv nv pi).filter = 1

/-- Exported cell key `out_row·w + out_col`. -/
def exportedKey (lv nv pi : Row Fp) : Fp := (cellResultLooked lv nv pi).columns.getD 0 0
/-- Low and high 16-bit limbs of the exported FP32 word. -/
def exportedWordLo (lv nv pi : Row Fp) : Fp := (cellResultLooked lv nv pi).columns.getD 1 0
def exportedWordHi (lv nv pi : Row Fp) : Fp := (cellResultLooked lv nv pi).columns.getD 2 0
/-- Exported skip count of the cell. -/
def exportedSkips (lv nv pi : Row Fp) : Fp := (cellResultLooked lv nv pi).columns.getD 3 0

theorem cellResultLooked_columns (lv nv pi : Row Fp) :
    (cellResultLooked lv nv pi).columns =
      [exportedKey lv nv pi, exportedWordLo lv nv pi, exportedWordHi lv nv pi,
        exportedSkips lv nv pi] := rfl

end TensixFormal
