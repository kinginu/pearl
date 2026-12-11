# Licence of the formal development

The Lean sources under `lean/` (`TensixFormal.lean`, `TensixFormal/*.lean`, `Check.lean`,
`CheckAlign.lean`, the Lake configuration), the generators under `tools/`, the extracted data
under `extracted/` and the results under `results/` are licensed under the ISC licence in
`../LICENSE`.

The project depends on Mathlib (https://github.com/leanprover-community/mathlib4, tag `v4.36.0`)
and its dependencies as pinned in `lean/lake-manifest.json`. They are fetched by Lake and are not
included here. Mathlib is licensed under the Apache License 2.0; see each dependency's own
licence for the others.
