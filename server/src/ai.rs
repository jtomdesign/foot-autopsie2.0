use axum::extract::State;
use axum::Json;
use serde_json::Value;

use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// POST /api/ai-chat — proxies to OpenAI-compatible chat completions.
pub async fn chat(State(state): State<AppState>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let Some(key) = &state.config.ai_api_key else {
        return Err(ApiError::bad_request("AI chat not configured"));
    };
    let base = state.config.ai_base_url.trim_end_matches('/');
    let model = body["model"].as_str().unwrap_or(&state.config.ai_model).to_string();
    let messages = body["messages"].clone();
    if messages.as_array().map(|a| a.is_empty()).unwrap_or(true) {
        return Err(ApiError::bad_request("messages requis"));
    }
    let client = reqwest::Client::new();
    let res = client
        .post(format!("{base}/chat/completions"))
        .bearer_auth(key)
        .json(&serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": body["temperature"].as_f64().unwrap_or(0.7),
            "max_tokens": body["max_tokens"].as_u64().unwrap_or(1024),
        }))
        .send().await?;
    if !res.status().is_success() {
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        tracing::warn!("openai error {status}: {text}");
        return Err(ApiError::internal("AI provider error"));
    }
    let json: Value = res.json().await?;
    Ok(Json(json))
}
