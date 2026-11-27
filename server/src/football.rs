use axum::extract::{Path, Query, State};
use axum::Json;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::{ApiError, ApiResult};
use crate::AppState;

const CACHE_TTL: Duration = Duration::from_secs(300);

fn cache() -> &'static Mutex<HashMap<String, (Instant, Value)>> {
    static C: std::sync::OnceLock<Mutex<HashMap<String, (Instant, Value)>>> = std::sync::OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// GET /api/football?path=/fixtures&league=39... — legacy query-param style.
pub async fn proxy_query(
    State(state): State<AppState>,
    Query(mut params): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let Some(path) = params.remove("path") else {
        return Err(ApiError::bad_request("path requis"));
    };
    proxy_inner(state, path, params).await
}

/// GET /api/football/*path — wildcard style.
pub async fn proxy(
    State(state): State<AppState>,
    Path(path): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    proxy_inner(state, path, params).await
}

async fn proxy_inner(
    state: AppState,
    path: String,
    params: HashMap<String, String>,
) -> ApiResult<Json<Value>> {
    let allowed = [
        "/fixtures", "/fixtures/players", "/fixtures/statistics",
        "/standings", "/players", "/players/squads", "/players/topscorers",
        "/players/topassists", "/leagues", "/leagues/seasons", "/leagues/rounds",
        "/injuries", "/transfers", "/odds", "/predictions",
        "/teams", "/teams/statistics",
    ];
    if !allowed.iter().any(|a| path.starts_with(a.trim_end_matches('/'))) {
        return Err(ApiError::not_found("endpoint"));
    }
    let mut url = reqwest::Url::parse(&format!("https://{}{}", state.config.football_api_host, path))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    {
        let mut qp = url.query_pairs_mut();
        for (k, v) in &params {
            qp.append_pair(k, v);
        }
    }
    let cache_key = url.to_string();
    if let Some((ts, val)) = cache().lock().unwrap().get(&cache_key) {
        if ts.elapsed() < CACHE_TTL {
            return Ok(Json(val.clone()));
        }
    }
    let client = reqwest::Client::new();
    let mut last_err = String::new();
    for attempt in 0..3 {
        let res = client.get(url.clone())
            .header("x-apisports-key", &state.config.football_api_key)
            .send().await;
        match res {
            Ok(r) => {
                let status = r.status().as_u16();
                if (status == 429 || status == 403) && attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(1200 * (attempt as u64 + 1))).await;
                    continue;
                }
                let json: Value = r.json().await.map_err(|e| ApiError::internal(e.to_string()))?;
                cache().lock().unwrap().insert(cache_key, (Instant::now(), json.clone()));
                return Ok(Json(json));
            }
            Err(e) => {
                last_err = e.to_string();
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
    Err(ApiError::internal(format!("football api error: {last_err}")))
}
