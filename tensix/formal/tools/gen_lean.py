#!/usr/bin/env python3
"""Generate TensixFormal/Generated.lean from the AIR dump.

Usage: gen_lean.py <tensix_air.json> <Generated.lean>

The dump is produced by the Rust test module `matmul_tensix::formal_extract`. Every constraint
polynomial and every lookup expression is written out term by term; nothing is simplified.
"""
import hashlib
import json
import sys

KINDS = {
    "every_row": "everyRow",
    "transition": "transition",
    "first_row": "firstRow",
    "last_row": "lastRow",
}


def main():
    src, dst = sys.argv[1], sys.argv[2]
    raw = open(src, "rb").read()
    digest = hashlib.sha256(raw).hexdigest()
    dump = json.loads(raw)
    assert dump["format"] == "tensix-air-dump-2"
    modulus = int(dump["modulus"])
    columns = dump["columns"]
    public_inputs = dump["public_inputs"]
    constraints = dump["constraints"]
    lookups = dump["lookups"]
    operand = dump["operand_looking"]
    cell = dump["cell_result_looked"]
    align = dump["tensix_align"]
    tables = sorted({l["table"] for l in lookups})

    def var(name):
        cls, idx = name[0], int(name[1:])
        return {"L": "lv", "N": "nv", "P": "pi"}[cls] + f" {idx}"

    def names(polys):
        """The variables of some polynomials, by name, for the doc comments."""
        seen = []
        for terms in polys:
            for _, vs in terms:
                for v in vs:
                    if v not in seen:
                        seen.append(v)
        seen.sort(key=lambda v: ("LNP".index(v[0]), int(v[1:])))
        out = []
        for v in seen:
            cls, idx = v[0], int(v[1:])
            name = public_inputs[idx] if cls == "P" else columns[idx]
            out.append(f"`{var(v)}` = {'next ' if cls == 'N' else ''}`{name}`")
        return ", ".join(out)

    def poly(terms):
        if not terms:
            return "0"
        out = []
        for coeff, vs in terms:
            c = int(coeff)
            assert c != 0 and 2 * abs(c) < modulus
            factors = [var(v) for v in vs]
            if abs(c) != 1 or not factors:
                factors.insert(0, str(abs(c)))
            body = " * ".join(factors)
            if not out:
                out.append(body if c > 0 else f"-({body})")
            else:
                out.append(f"{'+' if c > 0 else '-'} {body}")
        return " ".join(out)

    def filt(f):
        parts = [f"({poly(a)}) * ({poly(b)})" for a, b in f["products"]]
        parts += [f"({poly(c)})" for c in f["sums"]]
        return " + ".join(parts) if parts else "0"

    def plist(polys):
        return "[" + ", ".join(poly(p) for p in polys) + "]"

    w = []
    w.append("import Mathlib")
    w.append("")
    w.append("/-!")
    w.append("# The Tensix matmul AIR, as extracted from the Rust evaluator")
    w.append("")
    w.append("GENERATED FILE, do not edit. Produced by `tools/gen_lean.py` from")
    w.append("`extracted/tensix_air.json`, the dump written by the Rust test module")
    w.append("`matmul_tensix::formal_extract`.")
    w.append("")
    w.append(f"sha256 of the dump: {digest}")
    w.append("-/")
    w.append("")
    w.append("set_option linter.style.longLine false")
    w.append("set_option linter.unusedVariables false")
    w.append("")
    w.append("namespace TensixFormal.Air")
    w.append("")
    w.append("/-- sha256 of the dump this file was generated from. -/")
    w.append(f'def dumpSha256 : String := "{digest}"')
    w.append("")
    w.append("/-- The modulus the dump's coefficients are reduced by. -/")
    w.append(f"def modulus : ℕ := {modulus}")
    w.append(f"def numColumns : ℕ := {len(columns)}")
    w.append(f"def numPublicInputs : ℕ := {len(public_inputs)}")
    w.append(f"def numConstraints : ℕ := {len(constraints)}")
    w.append(f"def numLookups : ℕ := {len(lookups)}")
    w.append("")
    w.append("/-! Column indices by Rust field path (`MatmulTensixColumnsView`). -/")
    w.append("namespace Col")
    for i, name in enumerate(columns):
        w.append(f"abbrev {name} : ℕ := {i}")
    w.append("end Col")
    w.append("")
    w.append("/-! Public input indices. -/")
    w.append("namespace Pub")
    for i, name in enumerate(public_inputs):
        w.append(f"abbrev {name} : ℕ := {i}")
    w.append("end Pub")
    w.append("")
    w.append("/-- Column names in index order. -/")
    w.append("def columnNames : List String := [")
    w.append("  " + ", ".join(f'"{n}"' for n in columns))
    w.append("]")
    w.append("")
    w.append("/-- Which rows a constraint applies to (starky's `ConstraintConsumer` methods). -/")
    w.append("inductive Kind where")
    for k in KINDS.values():
        w.append(f"  | {k}")
    w.append("  deriving DecidableEq, Repr")
    w.append("")
    w.append("/-- The lookup tables the AIR reads. -/")
    w.append("inductive Table where")
    for t in tables:
        w.append(f"  | {t}")
    w.append("  deriving DecidableEq, Repr")
    w.append("")
    w.append("/-- One lookup instance evaluated on a row: the tuple `keys ++ values` must be a row")
    w.append("of `table` with multiplicity `filter`. -/")
    w.append("structure Lookup (F : Type) where")
    w.append("  table : Table")
    w.append("  keys : List F")
    w.append("  values : List F")
    w.append("  filter : F")
    w.append("")
    w.append("section")
    w.append("variable {F : Type} [CommRing F]")
    w.append("")
    for c in constraints:
        i = c["index"]
        w.append(f"/-- Constraint {i}, {c['kind'].replace('_', ' ')}.")
        w.append(f"{names([c['terms']])}. -/")
        w.append(f"def constraint_{i} (lv nv pi : ℕ → F) : F :=")
        w.append(f"  {poly(c['terms'])}")
        w.append("")
    def tree(lo, hi, leaf, indent):
        """A balanced `if i < m` tree over indices lo..hi-1 (a flat match is slow to unfold)."""
        if hi - lo == 1:
            return [f"{indent}{leaf(lo)}"]
        mid = (lo + hi) // 2
        return (
            [f"{indent}if i < {mid} then"]
            + tree(lo, mid, leaf, indent + "  ")
            + [f"{indent}else"]
            + tree(mid, hi, leaf, indent + "  ")
        )

    w.append("/-- Constraint `i` in emission order; 0 beyond `numConstraints`. -/")
    w.append("def constraint (i : ℕ) (lv nv pi : ℕ → F) : F :=")
    w.append(f"  if {len(constraints)} ≤ i then 0 else")
    w.extend(tree(0, len(constraints), lambda i: f"constraint_{i} lv nv pi", "  "))
    w.append("")
    for c in constraints:
        i = c["index"]
        w.append(f"theorem constraint_at_{i} (lv nv pi : ℕ → F) : constraint {i} lv nv pi = constraint_{i} lv nv pi := rfl")
    w.append("")
    for l in lookups:
        i = l["index"]
        f = l["filter"]
        polys = l["keys"] + l["values"] + f["sums"] + [p for pair in f["products"] for p in pair]
        w.append(f"/-- Lookup {i}.")
        w.append(f"{names(polys)}. -/")
        w.append(f"def lookup_{i} (lv nv pi : ℕ → F) : Lookup F :=")
        w.append(f"  {{ table := .{l['table']}")
        w.append(f"    keys := {plist(l['keys'])}")
        w.append(f"    values := {plist(l['values'])}")
        w.append(f"    filter := {filt(l['filter'])} }}")
        w.append("")
    w.append("/-- Lookup `i` in inventory order (the last one beyond `numLookups`). -/")
    w.append("def lookup (i : ℕ) (lv nv pi : ℕ → F) : Lookup F :=")
    w.extend(tree(0, len(lookups), lambda i: f"lookup_{i} lv nv pi", "  "))
    w.append("")
    for l in lookups:
        i = l["index"]
        w.append(f"theorem lookup_at_{i} (lv nv pi : ℕ → F) : lookup {i} lv nv pi = lookup_{i} lv nv pi := rfl")
    w.append("")
    w.append("/-- One half of a cross-table channel evaluated on a row: the tuple `columns`, sent")
    w.append("(looking side) or received (looked side) with multiplicity `filter`. -/")
    w.append("structure Channel (F : Type) where")
    w.append("  columns : List F")
    w.append("  filter : F")
    w.append("")
    w.append(f"/-- Number of instances on the looking side of the operand-code channel. -/")
    w.append(f"def numOperandLooking : ℕ := {len(operand)}")
    w.append("")

    def chan_polys(c):
        f = c["filter"]
        return c["columns"] + f["sums"] + [p for pair in f["products"] for p in pair]

    for c in operand:
        i = c["index"]
        assert c["table"] == 3
        w.append(f"/-- Operand-code channel, looking instance {i}.")
        w.append(f"{names(chan_polys(c))}. -/")
        w.append(f"def operandLooking_{i} (lv nv pi : ℕ → F) : Channel F :=")
        w.append(f"  {{ columns := {plist(c['columns'])}")
        w.append(f"    filter := {filt(c['filter'])} }}")
        w.append("")
    w.append("/-- Operand-code channel, looking instance `i` (the last one beyond `numOperandLooking`). -/")
    w.append("def operandLooking (i : ℕ) (lv nv pi : ℕ → F) : Channel F :=")
    w.extend(tree(0, len(operand), lambda i: f"operandLooking_{i} lv nv pi", "  "))
    w.append("")
    for c in operand:
        i = c["index"]
        w.append(f"theorem operandLooking_at_{i} (lv nv pi : ℕ → F) : operandLooking {i} lv nv pi = operandLooking_{i} lv nv pi := rfl")
    w.append("")
    assert cell["table"] == 3
    w.append("/-- Cell-result channel, looked side.")
    w.append(f"{names(chan_polys(cell))}. -/")
    w.append("def cellResultLooked (lv nv pi : ℕ → F) : Channel F :=")
    w.append(f"  {{ columns := {plist(cell['columns'])}")
    w.append(f"    filter := {filt(cell['filter'])} }}")
    w.append("")
    w.append("end")
    w.append("")
    w.append("/-- sha256 of the canonical text of every TENSIXALIGN tuple a lookup can match (one line")
    w.append("`key A E a b binade` per tuple, sorted by key), derived from the committed table. -/")
    w.append(f'def tableTensixAlignSha256 : String := "{align["sha256"]}"')
    w.append("/-- Number of those tuples. -/")
    w.append(f"def tableTensixAlignRows : ℕ := {align['tuples']}")
    w.append("")
    w.append("/-- The row kind of constraint `i`. -/")
    w.append("def kind (i : ℕ) : Kind :=")
    w.append("  match i with")
    by_kind = {}
    for c in constraints:
        by_kind.setdefault(c["kind"], []).append(c["index"])
    default = max(by_kind, key=lambda k: len(by_kind[k]))
    for k, idxs in by_kind.items():
        if k == default:
            continue
        w.append("  " + " ".join(f"| {i}" for i in idxs) + f" => .{KINDS[k]}")
    w.append(f"  | _ => .{KINDS[default]}")
    w.append("")
    w.append("/-- Kinds as the dump spells them, in emission order (for the cross-check script). -/")
    w.append("def kindNames : List String := [")
    w.append("  " + ", ".join(f'"{c["kind"]}"' for c in constraints))
    w.append("]")
    w.append("")
    w.append("/-- Tables in inventory order (for the cross-check script). -/")
    w.append("def tableNames : List String := [")
    w.append("  " + ", ".join(f'"{l["table"]}"' for l in lookups))
    w.append("]")
    w.append("")
    for t in dump["tables"]:
        if "ramp_rows" in t:
            w.append(f"/-- The committed {t['table']} table is the ramp `0, 1, ...` of this many rows. -/")
            w.append(f"def table{t['table']}RampRows : ℕ := {t['ramp_rows']}")
        else:
            w.append(f"/-- The committed rows of {t['table']} (`[key, values...]`), padding included. -/")
            w.append(f"def table{t['table']} : List (List ℕ) := [")
            w.append("  " + ",\n  ".join("[" + ", ".join(r) + "]" for r in t["rows"]))
            w.append("]")
        w.append("")
    w.append("end TensixFormal.Air")
    open(dst, "w").write("\n".join(w) + "\n")


if __name__ == "__main__":
    main()
