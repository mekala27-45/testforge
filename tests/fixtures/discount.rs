// Exercise the generated calls against a concrete typed signature.
// Only the validation rules matter here. Exact return values are left
// for the implementation that adopts the generated suite.
fn apply_discount(
    price: f64,
    percent: i64,
    _member: bool,
    code: Option<&str>,
    items: Vec<i64>,
) -> f64 {
    assert!((0.0..=10000.0).contains(&price));
    assert!((0..=100).contains(&percent));
    assert!(items.len() <= 50);
    if let Some(code) = code {
        assert!(!code.is_empty() && code.len() <= 16);
        assert!(code.chars().all(|c| c.is_ascii_alphanumeric()));
    }
    price * (100 - percent) as f64 / 100.0
}

include!(env!("TESTFORGE_DISCOUNT_TESTS"));
