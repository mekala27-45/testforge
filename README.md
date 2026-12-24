# testforge

Test case generator in Rust. It reads a function spec (parameters
with types and constraints, branches, declared errors, invariants)
and produces a test plan with concrete inputs: boundary values,
equivalence classes, null and empty inputs, branch cases solved from
the conditions themselves, pairwise combinations, a coverage account,
mutation hints, and test skeletons for Rust, TypeScript, and
Python.

[Explore generated test plans](https://mekala27-45.github.io/testforge/)

Choose a function, compare pairwise and three-way plans, then follow a
branch to the inputs that take or avoid it. Try `clamp_score` to see why one branch has no
valid input. Download the selected plan as JSON to inspect every case,
including those hidden by a filter. The demo also works offline by
opening `docs/index.html`.

## Why this exists

Hand written test lists cluster around the happy path and the cases
the author already thought of. The cases that catch bugs live at
boundaries (one step below the minimum, exactly at the maximum),
in null and empty inputs, in branch combinations nobody combined,
and on the exact threshold where a flipped comparison operator
changes the outcome. testforge derives those cases from the spec
mechanically, then states coverage as named items with the case that
covers each one, so a reviewer can see what is missing instead of
trusting a case count.

## How generation works

1. Spec validation collects every problem at once and refuses a
   broken spec: unknown keys, duplicate params, min above max, enum
   without values, unknown pattern, branch conditions naming unknown
   params or comparing incompatible literals.
2. Boundary value analysis per numeric param: below minimum, at
   minimum, just inside, just below maximum, at maximum, above
   maximum, plus zero and negative equivalence classes. Strings and
   arrays get empty, minimum length, maximum length, one past
   maximum, whitespace only, pattern breaking, single item, and
   duplicate item cases.
3. Each parameter gets separate null and missing cases. Nullable
   parameters accept null but still need to be supplied.
4. Branch solving: conditions like `member == true &&
   items.length >= 10` are parsed, converted to disjunctive normal
   form, and solved into concrete inputs that take the branch and
   inputs that avoid it. A branch no valid input can take is reported
   as unsatisfiable with the conflicting constraints named, which
   usually means a dead branch or a spec mistake.
5. Threshold cases: one case per comparison with that param exactly
   on the threshold. These kill flipped operators and shifted
   constants, so mutation hints report killed or survived with the
   case responsible.
6. Pairwise combinations: representative values per param combined
   with a greedy covering array so every pair of params meets in some
   case, without the full cross product.
7. Coverage accounting: every declared item (boundary, equivalence,
   null, empty, branch taken and avoided, error raised, pairwise)
   lists the cases covering it, or stands out as uncovered.

Cases are deduplicated by input signature, with coverage merged, so
the plan stays as small as the coverage allows. Output is
deterministic: the same spec produces byte identical reports.

## Three-way coverage

Use `--strength 3` when a bug requires three inputs to coincide. For
example, a discount may apply only to members who enter a promo code
and place a bulk order. A test suite can cover every pair of those
conditions without exercising all three together.

```sh
cargo run -- plan --spec examples/apply_discount.json --strength 3 --format json
cargo run -- generate --spec examples/validate_signup.json --strength 3 --out signup-triples
```

Both commands default to `--strength 2`. Strength 3 accepts three to six
parameters. It keeps existing case IDs and adds rows for combinations
the default plan missed. In Rust use `generate_three_way(&spec)?`.

The [interactive explorer](https://mekala27-45.github.io/testforge/)
lets you compare both plans.

| Function | Original cases | Added cases | Triples before | Triples after |
| --- | ---: | ---: | ---: | ---: |
| `apply_discount` | 49 | 15 | 117 / 171 | 171 / 171 |
| `validate_signup` | 41 | 10 | 39 / 60 | 60 / 60 |

The JSON field `three_way` reports the original count in `baseline`,
the final `covered` count and the `total` sampled triples. The coverage
item `three-way:triples` lists case IDs that together witness the result.
A row counts only when every input belongs to its sampled domain.
A declared business error on a sampled input still counts as an input
combination. Missing fields and nulls have separate test cases.

Each parameter contributes at most four representative values. With six
parameters this gives at most 1,280 triples across 20 column groups.
If a parameter has no valid representative, the command exits with code
2 before creating output files.

## Spec format

```json
{
  "function": "apply_discount",
  "description": "Apply a percent discount to a price.",
  "params": [
    {"name": "price", "type": "float", "min": 0, "max": 10000},
    {"name": "percent", "type": "int", "min": 0, "max": 100},
    {"name": "member", "type": "bool"},
    {"name": "code", "type": "string", "max_length": 16,
     "pattern": "alphanumeric", "nullable": true},
    {"name": "items", "type": "array", "element": "int", "max_length": 50}
  ],
  "returns": {"type": "float"},
  "branches": [
    {"name": "bulk order", "when": "items.length >= 10"}
  ],
  "errors": [
    {"name": "negative price", "when": "price < 0", "error": "ValueError"}
  ],
  "invariants": ["result >= 0", "result <= price"]
}
```

Types are int, float, string, bool, enum (with values), and array of
a scalar element type. String patterns are digits, alpha,
alphanumeric, slug, and email. Conditions support comparisons,
`.length`, `&&`, `||`, `!`, parentheses, and null checks.

## Usage

```sh
cargo run -- demo
cargo run -- eval
cargo run -- plan --spec examples/apply_discount.json
cargo run -- plan --spec examples/validate_signup.json --format json
cargo run -- generate --spec examples/apply_discount.json --out out
cargo run -- generate --spec examples/validate_signup.json --out signup-out --lang python
```

Use a fresh destination for each export. If any selected filename already
exists, `generate` exits with code 2 before writing the plan. This protects
hand-edited skeletons and inputs, including files linked under another name.
An I/O failure during writing can still leave a partial export.

`generate` writes cases.json, coverage.md, coverage.html, and
skeletons for the chosen language (Rust `#[test]` functions,
TypeScript node:test suites, Python unittest classes). Skeleton
assertions for returning cases are marked placeholders, since the
exact result value belongs to the real implementation. The skeletons
include error assertions and list the invariants as comments for each
returning case.

Exit codes: 0 success, 1 evaluation failure, 2 refused spec or bad
usage.

Each input has a single expected outcome. The first matching entry in
`errors` takes priority over branch errors and parameter violations.
A nominal input that triggers an error leaves the happy path uncovered.
An error declaration without an explicit error string uses its name.

Each option must appear once at most and have a nonempty value.
For example, a trailing `--lang` exits with code 2. Only omitting the
option entirely selects all languages. Unknown options, extra positional
arguments and reserved device filenames are refused before writing.

### Omitted arguments and nulls

For a required but nullable parameter `code`, an explicit null is
represented by `"code": null` inside `inputs`. An omitted parameter is
absent from `inputs` and listed in the case's `omitted` array. Consumers
that previously assumed every argument was present should check for
membership before reading the value.

Python skeletons use keyword arguments for omission cases, so parameter
names must match the implementation. TypeScript leaves off trailing
arguments and uses `undefined` for a gap before another argument. An
interior gap still counts toward JavaScript's `arguments.length`.
Rust uses `Option<T>` for nullable parameters. A concrete promo code
becomes `Some("sample")` and an explicit null becomes `None`. A typed
function cannot accept an omitted argument or a null for a plain `T`.
Those cases are marked `#[ignore]` with a reminder to check them at the
request boundary. They still appear in the exported plan.

CI compiles and runs the generated Rust discount suite against
[`tests/fixtures/discount.rs`](tests/fixtures/discount.rs). The fixture
checks input validation. Add your own return-value assertions and adapt
the error checks if your function returns `Result` instead of panicking.

CI also runs Python and TypeScript tests generated from the same
[three-argument spec](tests/fixtures/choose.json). The fixtures record
the calls and compare them with `cases.json`. This checks that a nullable
middle argument can be explicitly null, that later arguments stay in
place, and that a missing last argument shortens the call.

The offline demo uses two JSON blocks in `docs/index.html`. Refresh
`demo-data` with the output of `cargo run --quiet --example demo_data`
and `three-way-data` with `cargo run --quiet --example demo_data -- --three-way`.
Run `cargo test --test demo_snapshot` to compare both blocks against the
generator.

## Sample result

The built in discount spec produces 49 cases covering 51 of 51
coverage items, 67 of 67 pairwise pairs, and 19 of 19 mutants
killed. The signup spec produces 41 cases covering 42 of 42 items
with 12 of 12 mutants killed. A third sample with an impossible
branch window shows the unsatisfiable report instead of an invented
case.

## Evaluation

`cargo run -- eval` runs 13 labeled gates: exact boundary sets,
branch inputs re-evaluated against their conditions, null and empty
classes, pairwise completeness, coverage completeness, mutant kill
rate, enum and pattern rejection, dead branch detection, refusal of
a broken spec with every problem listed, skeleton completeness in
three languages, determinism, and expectation consistency. Property
tests run the generator over 40 seeded random specs and check the
same invariants on each.

## Architecture

See ARCHITECTURE.md for design decisions and tradeoffs. In short:
zero external crates, a hand written JSON parser, a condition solver
built on disjunctive normal form with per parameter constraint
collection, and a greedy pairwise covering array.

## Limits

- One function per spec. Object parameters and nested structures are
  out of scope; flatten them into scalar params.
- Conditions compare a param (or its length) against a literal.
  Param against param comparisons are refused.
- Expected results state returns or error, not exact values. The
  skeleton placeholders are where the real assertions go.
- Pairwise representative values are capped, so very wide enums are
  sampled, not exhausted.
- The solver caps disjunctive normal form at 32 terms; a condition
  past that is reported unsatisfiable rather than searched forever.

## Roadmap

- Param against param comparisons in branch conditions.
- Reading specs from function signatures in Rust, TypeScript, and
  Python source.
- Shrinking a failing case against a live implementation.
