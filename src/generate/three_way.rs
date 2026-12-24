//! Extend a pairwise plan with witnesses for missing triples.
//! A triple identifies three distinct columns and one sampled value in each.
use super::{representatives, Builder, Spec, Value};
use std::collections::BTreeSet;

type Triple = [(usize, usize); 3];
const ITEM: &str = "three-way:triples";

#[derive(Debug, Clone)]
pub struct ThreeWayCoverage {
    /// Triples witnessed before extending the pairwise plan.
    pub baseline: usize,
    pub covered: usize,
    pub total: usize,
}

pub(super) fn domains(spec: &Spec) -> Result<Vec<Vec<Value>>, String> {
    if !(3..=6).contains(&spec.params.len()) {
        return Err("strength 3 requires 3 to 6 parameters".into());
    }
    spec.params.iter().map(|param| {
        let values = representatives(param);
        // The pairwise sampler falls back to the nominal value when it
        // cannot find a valid one. Do not claim coverage of that fallback.
        if values.is_empty() || values.iter().any(|value| param.violation(value).is_some()) {
            return Err(format!("no valid representative for {}", param.name));
        }
        Ok(values)
    }).collect()
}

fn targets(domains: &[Vec<Value>]) -> BTreeSet<Triple> {
    let mut triples = BTreeSet::new();
    for i in 0..domains.len() {
        for j in i + 1..domains.len() {
            for k in j + 1..domains.len() {
                for a in 0..domains[i].len() {
                    for b in 0..domains[j].len() {
                        for c in 0..domains[k].len() {
                            triples.insert([(i, a), (j, b), (k, c)]);
                        }
                    }
                }
            }
        }
    }
    triples
}

fn matches(row: &[Option<usize>], triple: &Triple) -> bool {
    triple.iter().all(|&(col, value)| row[col] == Some(value))
}

// Never replace a seed slot. An uncovered seed guarantees progress even
// when every candidate for the next column has zero additional gain.
fn complete(domains: &[Vec<Value>], remaining: &BTreeSet<Triple>) -> Vec<Option<usize>> {
    let mut row = vec![None; domains.len()];
    for &(col, value) in remaining.first().unwrap() {
        row[col] = Some(value);
    }
    for (col, domain) in domains.iter().enumerate() {
        if row[col].is_some() {
            continue;
        }
        let mut best = 0;
        let mut best_gain = 0;
        for value in 0..domain.len() {
            row[col] = Some(value);
            let gain = remaining.iter().filter(|triple| matches(&row, triple)).count();
            if gain > best_gain {
                best = value;
                best_gain = gain;
            }
        }
        row[col] = Some(best);
    }
    row
}

pub(super) fn extend(builder: &mut Builder<'_>, domains: &[Vec<Value>]) -> ThreeWayCoverage {
    let mut remaining = targets(domains);
    let total = remaining.len();
    builder.item(ITEM, "every triple of representative values combined".into());

    // Only credit rows entirely in the sampled domains. An input with
    // a missing field or unrelated invalid value cannot serve as evidence.
    let params = &builder.spec.params;
    for case in &mut builder.cases {
        let row: Vec<_> = params.iter().zip(domains).map(|(param, values)| {
            let (_, input) = case.inputs.iter().find(|(name, _)| name == &param.name)?;
            values.iter().position(|v| v == input)
        }).collect();
        if row.iter().all(Option::is_some) {
            let before = remaining.len();
            remaining.retain(|triple| !matches(&row, triple));
            if remaining.len() < before {
                case.covers.push(ITEM.into());
            }
        }
    }

    let baseline = total - remaining.len();
    let mut added = 0;
    while !remaining.is_empty() {
        let row = complete(domains, &remaining);
        let inputs = params.iter().enumerate().map(|(col, param)| {
            (param.name.clone(), domains[col][row[col].unwrap()].clone())
        }).collect();
        remaining.retain(|triple| !matches(&row, triple));
        added += 1;
        builder.add(
            format!("three-way combination {added}"),
            "three-way",
            inputs,
            "Covers an interaction among three sampled parameters missing from earlier cases.".into(),
            vec![ITEM.into()],
        );
    }
    ThreeWayCoverage { baseline, covered: total - remaining.len(), total }
}
