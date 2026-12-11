#!/bin/sh
# Re-derives everything on the Lean side from the checked-in dump:
#   1. Generated.lean is what gen_lean.py produces from extracted/tensix_air.json (and records its hash),
#      TraceSmall.lean is what gen_trace.py produces from extracted/tensix_trace_small.json;
#   2. no .lean file under lean/ contains sorry, native_decide, an axiom declaration,
#      implemented_by or unsafe (anywhere, comments included), except one allow-listed line;
#   3. the project builds (the root module imports every module), and every theorem Audit.lean
#      prints depends on no axiom beyond propext, Classical.choice, Quot.sound;
#   4. the generated definitions agree with the Rust evaluator at the points of the point file,
#      and the constraints and channels hold on the small honest trace;
#   5. the Lean TENSIXALIGN row function, run over its whole domain, prints the text whose sha256
#      the dump recorded from the committed table.
# Run from anywhere. Needs elan's lake on PATH.
set -eu
cd "$(dirname "$0")/.."
hash=$(sha256sum extracted/tensix_air.json | cut -d' ' -f1)
grep -q "def dumpSha256 : String := \"$hash\"" lean/TensixFormal/Generated.lean \
  || { echo "FAIL: Generated.lean does not record the hash of extracted/tensix_air.json"; exit 1; }
tmp=$(mktemp)
trap 'rm -f "$tmp" "$tmp.log" "$tmp.align"' EXIT
python3 tools/gen_lean.py extracted/tensix_air.json "$tmp"
cmp -s "$tmp" lean/TensixFormal/Generated.lean \
  || { echo "FAIL: Generated.lean is not the generator's output for the dump"; exit 1; }
python3 tools/gen_trace.py extracted/tensix_trace_small.json "$tmp"
cmp -s "$tmp" lean/TensixFormal/TraceSmall.lean \
  || { echo "FAIL: TraceSmall.lean is not the generator's output for the trace"; exit 1; }
echo "generated files: match the dump (sha256 $hash) and the trace (sha256 $(sha256sum extracted/tensix_trace_small.json | cut -d' ' -f1))"
cd lean
files=$(find . -path ./.lake -prune -o -name '*.lean' -print | sort)
# The one allowed hit: the `nat_tree%` elaborator runs `unsafe evalExpr` at elaboration time;
# the trees it builds are proved equal to the generated arrays in the kernel (README, trust chain).
allowed='^\./TensixFormal/TraceSmallFast\.lean:[0-9]+:  let vals ← unsafe evalExpr \(Array ℕ\) ty e$'
hits=$(grep -nwE 'sorry|native_decide|implemented_by|unsafe' $files; grep -nE '^[[:space:]]*axiom\b' $files) || true
[ "$(printf '%s\n' "$hits" | grep -cE "$allowed")" = 1 ] \
  || { printf '%s\n' "$hits"; echo "FAIL: the allow-listed unsafe evalExpr in TraceSmallFast.lean is not there exactly once"; exit 1; }
bad=$(printf '%s\n' "$hits" | grep -vE "$allowed" || true)
[ -z "$bad" ] || { printf '%s\n' "$bad"; echo "FAIL: forbidden word in the Lean sources (lines above)"; exit 1; }
echo "OK: $(echo "$files" | wc -l) .lean files contain no sorry, native_decide, axiom declaration, implemented_by or unsafe, except the allow-listed unsafe evalExpr of TraceSmallFast.lean"
lake build > "$tmp.log" 2>&1 || { cat "$tmp.log"; echo "FAIL: lake build"; exit 1; }
grep -E "error|sorry|depends on axioms|does not depend|Build completed" "$tmp.log" || true
want=$(grep -c '^#print axioms' TensixFormal/Audit.lean)
got=$(grep -cE "depends on axioms|does not depend on any axioms" "$tmp.log" || true)
[ "$got" = "$want" ] || { echo "FAIL: $got axiom reports in the build output, Audit.lean asks for $want"; exit 1; }
bad=$(sed -n 's/.*depends on axioms: \[\(.*\)\]$/\1/p' "$tmp.log" | tr ',' '\n' | tr -d ' ' \
  | grep -vxE 'propext|Classical\.choice|Quot\.sound' || true)
[ -z "$bad" ] || { echo "FAIL: axioms beyond propext, Classical.choice, Quot.sound: $bad"; exit 1; }
echo "OK: $got axiom reports, none beyond propext, Classical.choice, Quot.sound"
lake env lean --run Check.lean ../extracted/tensix_air.json ../extracted/tensix_air_points.json
want=$(sed -n 's/^def tableTensixAlignSha256 : String := "\([0-9a-f]*\)"$/\1/p' TensixFormal/Generated.lean)
rows=$(sed -n 's/^def tableTensixAlignRows : ℕ := \([0-9]*\)$/\1/p' TensixFormal/Generated.lean)
start=$(date +%s)
lake env lean --run CheckAlign.lean > "$tmp.align" || { echo "FAIL: CheckAlign.lean"; exit 1; }
got=$(sha256sum "$tmp.align" | cut -d' ' -f1)
lines=$(wc -l < "$tmp.align")
[ "$got" = "$want" ] && [ "$lines" = "$rows" ] \
  || { echo "FAIL: TENSIXALIGN: Lean row function gives sha256 $got ($lines lines), committed table $want ($rows tuples)"; exit 1; }
echo "OK: TENSIXALIGN: the Lean row function over a, b < 256, s < 36 gives the committed table's $rows tuples (sha256 $got, $(( $(date +%s) - start )) s)"
