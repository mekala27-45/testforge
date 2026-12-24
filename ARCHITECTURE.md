# Architecture

## Shape

testforge is a pipeline with one direction of flow:

```
spec JSON -> validate -> generate cases -> coverage account
          -> mutation hints -> reports and skeletons
```

Modules:

- `json.rs` - order preserving JSON parser and writer. Integer
  literals stay integers so boundary values are exact.
- `model.rs` - spec types, validation with every problem listed,
  nominal values, constraint checks, pattern classes.
- `cond.rs` - branch condition tokenizer, parser, evaluator, and
  solver.
- `generate.rs` - case generation by category, pairwise covering,
  coverage accounting, mutation hints.
- `skeleton.rs` - Rust, TypeScript, and Python test skeletons.
- `report.rs` - Markdown, HTML, and JSON coverage plans.
- `sample.rs`, `eval.rs` - built in specs and labeled gates.

Zero external crates. The JSON parser, solver, and covering array are
small enough to own, and owning them keeps builds reproducible
offline and output byte identical across runs.

## Decisions

### Refuse, do not guess

A spec with an unknown key, a duplicate param, or a branch naming a
param that does not exist is refused with every problem listed at
once. The alternative, generating a plan from a half read spec,
produces confident looking coverage numbers for the wrong function.
Exit code 2 separates refusal from evaluation failure.

### Solve branches, do not sample them

Random inputs rarely take a branch like `items.length >= 10 &&
code.length >= 4`. The solver converts a condition to disjunctive
normal form, collects per parameter constraints from each term
(bounds, equality, length bounds, null requirements), and picks a
value inside all of them. Range terms like `percent >= 10 &&
percent < 20` work because constraints merge before a value is
chosen. When no term is satisfiable, the report names the
conflicting constraints. That turns dead branches into a finding
instead of a silently missing case.

The term cap is 32. Past that, the branch is reported unsatisfiable
rather than searched without bound. Real branch conditions are far
smaller than the cap.

### Threshold cases are generated, not hinted

Mutation hints only help if someone acts on them. For every
comparison in every branch and error condition, the generator emits
a case with that param exactly on the threshold. That is the input
where `>=` versus `>` and a shifted constant change the outcome, so
the mutants die by construction and the hint list becomes a check
rather than a todo list. Surviving mutants still print with the case
that would kill them.

### Coverage is named items, not a percentage alone

The plan declares coverage items before generating cases: each
boundary, equivalence class, null, empty, branch side, error, and
the pairwise set. Every item lists its covering cases or stands out
as uncovered. A percentage without the item list hides exactly the
gap a reviewer needs to see.

### Dedupe by input signature, merge coverage

A branch taken case often equals the nominal case. Emitting both
inflates the plan and the skeleton. The generator compares the complete input
vectors and merges coverage into the first matching case. It resolves
the first declared error, then branch errors, then parameter violations.
A missing field and an explicit null are different inputs.

### Pairwise over exhaustive

Five params with three representatives each is 243 combinations
exhaustively and 11 cases pairwise. Interaction faults concentrate
in pairs, so the greedy covering array buys most of the signal at a
fraction of the maintenance cost. Representatives are valid values
only; invalid combinations are already covered by the single param
error cases.

### Three-way coverage

The optional extension indexes a triple by three parameter positions
and three value indices. Equal values in different columns stay distinct.
Scan existing cases in order and remove covered triples only for rows
composed entirely of representatives. Retain each contributing case ID
as evidence, regardless of its original category.

For every new row, fix the first uncovered triple in sorted order and
choose each remaining value by how many additional triples it covers.
Ties use the earliest representative. Fixing the seed guarantees progress.
The extension needs at most one additional row per target triple and
never builds the Cartesian product of all columns. The normal builder
still assigns outcomes, case IDs and mutation hints.

### Skeletons state shape, not invented values

Returning cases assert a marked placeholder plus the spec invariants
as property checks. Inventing an expected value would be worse than
useless, because a wrong assertion that passes review becomes a
false oracle. Error cases assert the failure directly, since the
spec declares it.

## Tradeoffs

- Conditions compare params against literals only. Param against
  param comparisons need relational solving and are refused with a
  clear message instead of approximated.
- Float boundaries step by 0.01 on wide ranges and range over 100 on
  narrow ones. That matches money and ratio code, which is where
  float specs usually live.
- Enum representatives cap at four values for pairwise work. Every
  declared value still gets its own equivalence case.
