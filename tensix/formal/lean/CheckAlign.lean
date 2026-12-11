import TensixFormal.Lookups

/-!
# Exhaustive comparison of TENSIXALIGN with the Lean row function

`lake env lean --run CheckAlign.lean > align.txt`

Prints one line `key A E a b binade` per `a, b < 256`, `s < 36`, sorted by
`key = a + 256 * b + 65536 * s`, from `TensixFormal.tensixAlignRow` (`Lookups.lean`, the function
`InTable` uses). `tools/check.sh` compares the sha256 of this text with
`Air.tableTensixAlignSha256`, which the Rust side computed from the committed table's looked
columns (`formal_extract::tensix_align_text`). Runs outside the kernel.
-/

open TensixFormal in
def main : IO Unit := do
  let out ← IO.getStdout
  for s in [0:36] do
    let mut chunk := ""
    for b in [0:256] do
      for a in [0:256] do
        let (A, E, ca, cb, bin) := tensixAlignRow a b s
        chunk := chunk ++ s!"{a + 256 * b + 65536 * s} {A} {E} {ca} {cb} {bin}\n"
    out.putStr chunk
