#!/usr/bin/env python3
"""Generate TensixFormal/TraceSmall.lean from the small honest trace.

Usage: gen_trace.py <tensix_trace_small.json> <TraceSmall.lean>

The trace is written by the Rust test `formal_extract::small_honest_trace` from the real witness
generator (`MatmulStarkTensix::generate_trace`). Data only; `Check.lean` evaluates the
constraints on it.
"""
import hashlib
import json
import sys


def main():
    src, dst = sys.argv[1], sys.argv[2]
    raw = open(src, "rb").read()
    digest = hashlib.sha256(raw).hexdigest()
    t = json.loads(raw)
    assert t["format"] == "tensix-trace-small-1"
    rows = t["rows"]
    assert all(len(r) == len(rows[0]) for r in rows)

    def arr(xs):
        return "#[" + ", ".join(str(int(x)) for x in xs) + "]"

    w = []
    w.append("/-!")
    w.append("# A small honest trace of the Tensix matmul AIR")
    w.append("")
    w.append("GENERATED FILE, do not edit. Produced by `tools/gen_trace.py` from")
    w.append("`extracted/tensix_trace_small.json`, written by the Rust test")
    w.append("`formal_extract::small_honest_trace` from `MatmulStarkTensix::generate_trace`.")
    w.append("Field values are canonical representatives in `[0, p)`.")
    w.append("")
    w.append(f"sha256 of the trace file: {digest}")
    w.append("-/")
    w.append("")
    w.append("set_option maxRecDepth 100000")
    w.append("")
    w.append("namespace TensixFormal")
    w.append("")
    w.append(f'def traceSmallSha256 : String := "{digest}"')
    w.append(f"def traceSmallH : Nat := {t['h']}")
    w.append(f"def traceSmallW : Nat := {t['w']}")
    w.append(f"def traceSmallK : Nat := {t['k']}")
    w.append(f"def traceSmallLiveRows : Nat := {t['live_rows']}")
    w.append("/-- Constraint applications by kind, as the Rust side counted them. -/")
    w.append(f"def traceSmallConstraintApplications : Nat := {t['constraint_applications']}")
    w.append(f"def traceSmallPublicInputs : Array Nat := {arr(t['public_inputs'])}")
    w.append("/-- A row-major `h x k`, B row-major `w x k`; lambdas aligned with them. -/")
    w.append(f"def traceSmallACodes : Array Nat := {arr(t['a_codes'])}")
    w.append(f"def traceSmallBCodes : Array Nat := {arr(t['b_codes'])}")
    w.append(f"def traceSmallALambdas : Array Nat := {arr(t['a_lambdas'])}")
    w.append(f"def traceSmallBLambdas : Array Nat := {arr(t['b_lambdas'])}")
    w.append("/-- FP32 words of the cells `(r, c)` at index `r * w + c`, from the native `cell_bits`. -/")
    w.append(f"def traceSmallCellWords : Array Nat := {arr(t['cell_words'])}")
    w.append("/-- `cell_skips` on each cell-final row, same order. -/")
    w.append(f"def traceSmallCellSkips : Array Nat := {arr(t['cell_skips'])}")
    w.append("")
    w.append("namespace TraceSmall")
    for i, r in enumerate(rows):
        w.append(f"def row{i} : Array Nat := {arr(r)}")
    w.append("end TraceSmall")
    w.append("")
    w.append(f"/-- All {len(rows)} rows ({len(rows[0])} columns each), padding included. -/")
    w.append("def traceSmallRows : Array (Array Nat) := #[")
    w.append("  " + ", ".join(f"TraceSmall.row{i}" for i in range(len(rows))))
    w.append("]")
    w.append("")
    w.append("end TensixFormal")
    open(dst, "w").write("\n".join(w) + "\n")


if __name__ == "__main__":
    main()
