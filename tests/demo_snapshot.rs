#[path = "../examples/demo_data.rs"]
#[allow(dead_code)]
mod demo_data;

#[test]
fn demo_matches_generated_plans() {
    let html = include_str!("../docs/index.html").replace("\r\n", "\n");
    let (_, rest) = html
        .split_once(r#"<script id="demo-data" type="application/json">"#)
        .expect("missing demo data block");
    let (data, _) = rest.split_once("</script>").expect("unclosed demo data");
    assert!(
        data.trim() == demo_data::presets(),
        "Refresh #demo-data with cargo run --quiet --example demo_data"
    );
}
