#[path = "../examples/demo_data.rs"]
#[allow(dead_code)]
mod demo_data;

#[test]
fn demo_matches_generated_plans() {
    assert_snapshot("demo-data", &demo_data::presets(), "");
    assert_snapshot("three-way-data", &demo_data::three_way_presets(), " -- --three-way");
}

fn assert_snapshot(id: &str, expected: &str, options: &str) {
    let tag = format!(r#"<script id="{id}" type="application/json">"#);
    let html = include_str!("../docs/index.html").replace("\r\n", "\n");
    let (_, rest) = html
        .split_once(tag.as_str())
        .expect("missing demo data block");
    let (data, _) = rest.split_once("</script>").expect("unclosed demo data");
    assert!(
        data.trim() == expected,
        "Refresh #{id} with cargo run --quiet --example demo_data{options}"
    );
}
