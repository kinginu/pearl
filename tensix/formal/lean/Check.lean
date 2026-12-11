import TensixFormal.Generated
import TensixFormal.Field
import TensixFormal.TraceSmall

/-!
# Cross-check of the generated definitions against the Rust evaluator

`lake env lean --run Check.lean <tensix_air.json> <tensix_air_points.json>`

Evaluates every `Air.constraint i`, `Air.lookup i`, `Air.operandLooking i` and
`Air.cellResultLooked` of `Generated.lean` over the Goldilocks field at the points of the point
file and compares with the values the Rust code computed there; also compares counts, row kinds,
lookup tables and column names with the dump. This tests the generator (`tools/gen_lean.py`),
not the proofs.

Then, on the small honest trace of `TraceSmall.lean`, evaluates every constraint on every row
its kind applies to (cyclic next row) and checks the two channels against the trace's operands
and the native cell results.
-/

open Lean TensixFormal

def parseField (j : Json) : Except String Fp := do
  let s ← j.getStr?
  match s.toNat? with
  | some n => pure ((n : ℕ) : Fp)
  | none => throw s!"not a number: {s}"

def parseRow (j : Json) : Except String (ℕ → Fp) := do
  let arr ← j.getArr?
  let vals ← arr.mapM parseField
  pure fun i => vals.getD i 0

def kindName : Air.Kind → String
  | .everyRow => "every_row"
  | .transition => "transition"
  | .firstRow => "first_row"
  | .lastRow => "last_row"

def tableName (t : Air.Table) : String := (reprStr t).replace "TensixFormal.Air.Table." ""

def strs (j : Json) : Except String (List String) := do
  let arr ← j.getArr?
  (arr.mapM fun (x : Json) => x.getStr?).map Array.toList

def checkAll (dump points : Json) : Except String (ℕ × ℕ × ℕ) := do
  -- Structure: counts, column names, kinds, tables.
  let cs ← (← dump.getObjVal? "constraints").getArr?
  let ls ← (← dump.getObjVal? "lookups").getArr?
  if cs.size ≠ Air.numConstraints then throw s!"{cs.size} constraints in the dump"
  if ls.size ≠ Air.numLookups then throw s!"{ls.size} lookups in the dump"
  if (← (← dump.getObjVal? "modulus").getStr?) ≠ toString Air.modulus then throw "modulus"
  if Air.modulus ≠ glP then throw "the dump's modulus is not the Goldilocks prime"
  if (← strs (← dump.getObjVal? "columns")) ≠ Air.columnNames then throw "column names"
  for i in [0:cs.size] do
    let k ← (← cs[i]!.getObjVal? "kind").getStr?
    if k ≠ kindName (Air.kind i) then throw s!"kind of constraint {i}"
  let zero : ℕ → Fp := fun _ => 0
  for i in [0:ls.size] do
    let t ← (← ls[i]!.getObjVal? "table").getStr?
    if t ≠ tableName (Air.lookup i zero zero zero).table then throw s!"table of lookup {i}"
  -- Values at the points.
  let pts ← (← points.getObjVal? "points").getArr?
  let mut nc := 0
  let mut nl := 0
  for t in [0:pts.size] do
    let p := pts[t]!
    let lv ← parseRow (← p.getObjVal? "lv")
    let nv ← parseRow (← p.getObjVal? "nv")
    let pi ← parseRow (← p.getObjVal? "pi")
    let want ← (← p.getObjVal? "constraints").getArr?
    if want.size ≠ Air.numConstraints then throw s!"point {t}: constraint count"
    for i in [0:want.size] do
      if Air.constraint i lv nv pi ≠ (← parseField want[i]!) then
        throw s!"constraint {i} differs at point {t}"
      nc := nc + 1
    let wantL ← (← p.getObjVal? "lookups").getArr?
    if wantL.size ≠ Air.numLookups then throw s!"point {t}: lookup count"
    for i in [0:wantL.size] do
      let lk := Air.lookup i lv nv pi
      let keys ← (← (← wantL[i]!.getObjVal? "keys").getArr?).mapM parseField
      let values ← (← (← wantL[i]!.getObjVal? "values").getArr?).mapM parseField
      let filter ← parseField (← wantL[i]!.getObjVal? "filter")
      if lk.keys ≠ keys.toList ∨ lk.values ≠ values.toList ∨ lk.filter ≠ filter then
        throw s!"lookup {i} differs at point {t}"
      nl := nl + 1
    let wantO ← (← p.getObjVal? "operand_looking").getArr?
    if wantO.size ≠ Air.numOperandLooking then throw s!"point {t}: operand instance count"
    let wantC ← p.getObjVal? "cell_result_looked"
    for i in [0:wantO.size + 1] do
      let (ch, w) := if i < wantO.size then (Air.operandLooking i lv nv pi, wantO[i]!)
        else (Air.cellResultLooked lv nv pi, wantC)
      let columns ← (← (← w.getObjVal? "columns").getArr?).mapM parseField
      let filter ← parseField (← w.getObjVal? "filter")
      if ch.columns ≠ columns.toList ∨ ch.filter ≠ filter then
        throw s!"channel half {i} differs at point {t}"
      nl := nl + 1
  pure (pts.size, nc, nl)

def natRow (r : Array ℕ) : ℕ → Fp := fun i => ((r.getD i 0 : ℕ) : Fp)

def applies (k : Air.Kind) (r n : ℕ) : Bool :=
  match k with
  | .everyRow => true
  | .transition => r + 1 < n
  | .firstRow => r == 0
  | .lastRow => r + 1 == n

/-- Constraints by kind on every row of the small trace, then the two channels: every operand
tuple with filter 1 is `(m, code m + 256 code (m+1), lam m, lam (m+1))` for an even flat index
`m` of the trace's operands, and the cell-final rows export the native cell words. -/
def checkTrace : Except String (ℕ × ℕ × ℕ) := do
  let rows := traceSmallRows
  let n := rows.size
  let pi := natRow traceSmallPublicInputs
  let (h, w, k) := (traceSmallH, traceSmallW, traceSmallK)
  let code := traceSmallACodes ++ traceSmallBCodes
  let lam := traceSmallALambdas ++ traceSmallBLambdas
  let mut count := 0
  let mut operandTuples := 0
  let mut exports := 0
  for r in [0:n] do
    let lv := natRow rows[r]!
    let nv := natRow rows[(r + 1) % n]!
    for i in [0:Air.numConstraints] do
      if applies (Air.kind i) r n then
        if Air.constraint i lv nv pi ≠ 0 then throw s!"trace: constraint {i} fails on row {r}"
        count := count + 1
    for i in [0:Air.numOperandLooking] do
      let ch := Air.operandLooking i lv nv pi
      if ch.filter = 1 then
        let ok := (List.range ((h + w) * k / 2)).any fun j =>
          let m := 2 * j
          ch.columns = [(m : Fp), ((code[m]! + 256 * code[m + 1]! : ℕ) : Fp),
            ((lam[m]! : ℕ) : Fp), ((lam[m + 1]! : ℕ) : Fp)]
        if !ok then throw s!"trace: operand instance {i} on row {r} matches no operand pair"
        operandTuples := operandTuples + 1
      else if ch.filter ≠ 0 then throw s!"trace: operand filter on row {r} is not 0 or 1"
    let ch := Air.cellResultLooked lv nv pi
    if ch.filter = 1 then
      let cell := exports
      let want : List Fp := [((cell : ℕ) : Fp), ((traceSmallCellWords[cell]! % 65536 : ℕ) : Fp),
        ((traceSmallCellWords[cell]! / 65536 : ℕ) : Fp), ((traceSmallCellSkips[cell]! : ℕ) : Fp)]
      if ch.columns ≠ want then throw s!"trace: cell export on row {r} is not cell {cell}'s result"
      exports := exports + 1
    else if ch.filter ≠ 0 then throw s!"trace: cell filter on row {r} is not 0 or 1"
  if count ≠ traceSmallConstraintApplications then
    throw s!"trace: {count} constraint applications, the Rust side counted {traceSmallConstraintApplications}"
  if exports ≠ h * w then throw s!"trace: {exports} cells exported, expected {h * w}"
  pure (count, operandTuples, exports)

def main (args : List String) : IO UInt32 := do
  let [dumpPath, pointsPath] := args
    | do IO.eprintln "usage: Check.lean <tensix_air.json> <tensix_air_points.json>"; return 2
  let dump ← IO.ofExcept (Json.parse (← IO.FS.readFile dumpPath))
  let points ← IO.ofExcept (Json.parse (← IO.FS.readFile pointsPath))
  match checkAll dump points with
  | .ok (np, nc, nl) =>
    IO.println s!"OK: {Air.numConstraints} constraints, {Air.numLookups} lookups and {Air.numOperandLooking + 1} channel halves agree at {np} points ({nc} constraint values, {nl} lookup and channel tuples)"
  | .error e =>
    IO.eprintln s!"MISMATCH: {e}"
    return 1
  match checkTrace with
  | .ok (nc, no, ne) =>
    IO.println s!"OK: small honest trace ({traceSmallRows.size} rows, {traceSmallLiveRows} live): {nc} constraint applications by kind all vanish; {no} operand tuples match the operands; {ne} cell exports match the native cell words"
    return 0
  | .error e =>
    IO.eprintln s!"MISMATCH: {e}"
    return 1
