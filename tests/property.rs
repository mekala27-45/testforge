use testforge::cond::evaluate;
use testforge::generate::generate;
use testforge::model::parse_spec;
use testforge::report::json_report;
use testforge::sample::{DEAD_BRANCH_SPEC, DISCOUNT_SPEC, SIGNUP_SPEC};

/// Small deterministic generator so property runs are reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % ((hi - lo + 1) as u64)) as i64
    }
}

fn random_spec(rng: &mut Rng, seed: u64) -> String {
    let lo = rng.range(-50, 0);
    let hi = lo + rng.range(10, 500);
    let threshold = rng.range(lo, hi);
    let max_len = rng.range(4, 40);
    format!(
        r#"{{
          "function": "probe_{seed}",
          "params": [
            {{"name": "amount", "type": "int", "min": {lo}, "max": {hi}}},
            {{"name": "label", "type": "string", "max_length": {max_len}, "nullable": true}},
            {{"name": "flag", "type": "bool"}},
            {{"name": "tags", "type": "array", "element": "string", "max_length": 8}}
          ],
          "branches": [
            {{"name": "big amount", "when": "amount >= {threshold}"}},
            {{"name": "flagged label", "when": "flag == true && label != null"}},
            {{"name": "many tags", "when": "tags.length >= 3"}}
          ],
          "errors": [
            {{"name": "amount too big", "when": "amount > {hi}", "error": "ValueError"}}
          ],
          "invariants": ["result is defined"]
        }}"#
    )
}

#[test]
fn generated_plans_are_consistent_across_random_specs() {
    let mut rng = Rng(0x5eed);
    for seed in 0..40u64 {
        let text = random_spec(&mut rng, seed);
        let spec = parse_spec(&text).unwrap();
        let plan = generate(&spec);

        // Returning cases satisfy every constraint.
        for case in &plan.cases {
            if !case.expected.is_error() {
                for param in &spec.params {
                    let value = &case
                        .inputs
                        .iter()
                        .find(|(name, _)| name == &param.name)
                        .unwrap()
                        .1;
                    assert!(
                        param.violation(value).is_none(),
                        "seed {} case {} violates {}",
                        seed,
                        case.id,
                        param.name
                    );
                }
            }
        }

        // Branch cases decide their conditions.
        for branch in &spec.branches {
            if let Some(case) = plan
                .cases
                .iter()
                .find(|c| c.covers.contains(&format!("branch:{}:taken", branch.name)))
            {
                assert_eq!(evaluate(&branch.when, &case.inputs), Some(true));
            }
            if let Some(case) = plan
                .cases
                .iter()
                .find(|c| c.covers.contains(&format!("branch:{}:avoided", branch.name)))
            {
                assert_eq!(evaluate(&branch.when, &case.inputs), Some(false));
            }
        }

        // Pairwise always completes and ids are unique and ordered.
        assert_eq!(plan.pairwise_covered, plan.pairwise_pairs, "seed {}", seed);
        let mut ids: Vec<&str> = plan.cases.iter().map(|c| c.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), plan.cases.len(), "seed {}", seed);

        // Determinism.
        let again = generate(&spec);
        assert_eq!(json_report(&spec, &plan), json_report(&spec, &again));
    }
}

#[test]
fn sample_specs_never_panic_and_stay_bounded() {
    for text in [DISCOUNT_SPEC, SIGNUP_SPEC, DEAD_BRANCH_SPEC] {
        let spec = parse_spec(text).unwrap();
        let plan = generate(&spec);
        assert!(plan.cases.len() < 200);
        assert!(plan.coverage_rate() > 0.8);
    }
}
