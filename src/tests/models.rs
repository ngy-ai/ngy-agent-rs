//! 模型页的只读查看层：快照、时间与 token 上限的显示口径。

use crate::pages::models_modal::{model_token_limit, model_view_snapshot, model_view_time};
use crate::*;

fn model(model_id: &str, name: &str) -> Model {
    Model {
        model_id: model_id.to_string(),
        name: name.to_string(),
        provider_id: "provider-1".to_string(),
        provider_name: "Local".to_string(),
        protocol: "openai".to_string(),
        base_url: "http://127.0.0.1:11434/v1".to_string(),
        supports_tool_calls: true,
        supports_image_input: false,
        thinking_mode: true,
        max_input_tokens: 458_752,
        max_output_tokens: 65_536,
        created_at: "2026-12-23T14:43:39.123456+00:00".to_string(),
        updated_at: "2026-12-23T14:44:00.000000+00:00".to_string(),
    }
}

#[test]
fn model_view_snapshot_copies_the_clicked_row_and_ignores_missing_ids() {
    let mut models = vec![model("model-a", "alpha"), model("model-b", "beta")];
    let snapshot = model_view_snapshot(&models, "model-b").expect("model-b is in the list");
    assert_eq!(snapshot.name, "beta");
    assert_eq!(snapshot.provider_name, "Local");
    assert_eq!(snapshot.max_input_tokens, 458_752);
    // The modal keeps what the user clicked even if the list is refreshed later.
    models[1].name = "changed".to_string();
    assert_eq!(snapshot.name, "beta");
    assert_eq!(model_view_snapshot(&models, "missing"), None);
}

#[test]
fn model_view_time_marks_utc_and_keeps_empty_as_dash() {
    assert_eq!(model_view_time(""), "-");
    assert_eq!(model_view_time("   "), "-");
    assert_eq!(
        model_view_time("2026-12-23T14:43:39.123456+00:00"),
        "2026-12-23 14:43:39 (UTC)"
    );
}

#[test]
fn model_token_limit_shows_the_short_form_and_the_raw_number() {
    assert_eq!(model_token_limit(0), "-");
    assert_eq!(model_token_limit(-1), "-");
    assert_eq!(model_token_limit(4096), "4K (4096)");
    assert_eq!(model_token_limit(448_000), "448K (448000)");
    assert_eq!(model_token_limit(12_345), "12345");
}
