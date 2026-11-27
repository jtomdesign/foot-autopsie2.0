use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::auth::StaffUser;
use crate::error::{ApiError, ApiResult};
use crate::AppState;

// ---------- overview counts ----------

pub async fn overview(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let mut out = serde_json::Map::new();
    for t in ["fantasy_teams", "fantasy_players", "fantasy_gameweeks", "fantasy_transfers"] {
        let c: i64 = sqlx::query_scalar(&format!("select count(*) from {t}"))
            .fetch_one(&state.pool).await?;
        out.insert(t.to_string(), json!(c));
    }
    Ok(Json(json!(out)))
}

// ---------- seasons ----------

#[derive(Deserialize)]
pub struct SeasonPayload {
    comp_id: Option<i64>,
    compId: Option<i64>,
    api_season: Option<i32>,
    apiSeason: Option<i32>,
    name: Option<String>,
    status: Option<String>,
}

pub async fn create_season(
    State(state): State<AppState>, _staff: StaffUser, Json(p): Json<SeasonPayload>,
) -> ApiResult<Json<Value>> {
    let comp_id = p.comp_id.or(p.compId).ok_or_else(|| ApiError::bad_request("comp_id requis"))?;
    let api_season = p.api_season.or(p.apiSeason).ok_or_else(|| ApiError::bad_request("api_season requis"))?;
    let name = p.name.ok_or_else(|| ApiError::bad_request("name requis"))?;
    let status = p.status.unwrap_or_else(|| "draft".into());
    let id: i64 = sqlx::query_scalar(
        "insert into fantasy_seasons (comp_id, api_season, name, status)
         values ($1,$2,$3,$4) returning id",
    ).bind(comp_id).bind(api_season).bind(&name).bind(&status)
    .fetch_one(&state.pool).await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.is_unique_violation() => ApiError::conflict("saison déjà existante"),
        other => ApiError::from(other),
    })?;
    // Auto-create the public global league for the new season.
    let cname: Option<String> = sqlx::query_scalar(
        "select name from fantasy_comps where id = $1",
    ).bind(comp_id).fetch_optional(&state.pool).await?.flatten();
    let sname: String = sqlx::query_scalar(
        "select name from fantasy_seasons where id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    sqlx::query(
        "insert into fantasy_leagues (season_id, name, type)
         values ($1, $2, 'public_global')
         on conflict do nothing",
    ).bind(id).bind(format!("Global {} {}", cname.unwrap_or_default(), sname))
    .execute(&state.pool).await?;
    Ok(Json(json!({"id": id})))
}

pub async fn update_season(
    State(state): State<AppState>, _staff: StaffUser,
    Path(id): Path<i64>, Json(p): Json<SeasonPayload>,
) -> ApiResult<Json<Value>> {
    let status = p.status.ok_or_else(|| ApiError::bad_request("status requis"))?;
    sqlx::query("update fantasy_seasons set status = $1 where id = $2")
        .bind(&status).bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ---------- gameweeks ----------

#[derive(Deserialize)]
pub struct GwPayload {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    number: Option<i32>,
    deadline: Option<String>,
    status: Option<String>,
    fixture_ids: Option<Vec<i64>>,
    fixtureIds: Option<Vec<i64>>,
}

pub async fn create_gameweek(
    State(state): State<AppState>, _staff: StaffUser, Json(p): Json<GwPayload>,
) -> ApiResult<Json<Value>> {
    let sid = p.season_id.or(p.seasonId).ok_or_else(|| ApiError::bad_request("season_id requis"))?;
    let number = p.number.ok_or_else(|| ApiError::bad_request("number requis"))?;
    let deadline = p.deadline.ok_or_else(|| ApiError::bad_request("deadline requis"))?;
    let dl = chrono::DateTime::parse_from_rfc3339(&deadline)
        .map_err(|_| ApiError::bad_request("deadline invalide"))?
        .with_timezone(&chrono::Utc);
    let id: i64 = sqlx::query_scalar(
        "insert into fantasy_gameweeks (season_id, number, deadline, status)
         values ($1,$2,$3,'upcoming') returning id",
    ).bind(sid).bind(number).bind(dl).fetch_one(&state.pool).await?;
    Ok(Json(json!({"id": id})))
}

pub async fn update_gameweek(
    State(state): State<AppState>, _staff: StaffUser,
    Path(id): Path<i64>, Json(p): Json<GwPayload>,
) -> ApiResult<Json<Value>> {
    if let Some(st) = &p.status {
        sqlx::query("update fantasy_gameweeks set status = $1 where id = $2").bind(st).bind(id).execute(&state.pool).await?;
    }
    if let Some(fids) = p.fixture_ids.or(p.fixtureIds) {
        sqlx::query("update fantasy_gameweeks set fixture_ids = $1 where id = $2").bind(&fids).bind(id).execute(&state.pool).await?;
    }
    if let Some(dl) = &p.deadline {
        let dt = chrono::DateTime::parse_from_rfc3339(dl)
            .map_err(|_| ApiError::bad_request("deadline invalide"))?
            .with_timezone(&chrono::Utc);
        sqlx::query("update fantasy_gameweeks set deadline = $1 where id = $2").bind(dt).bind(id).execute(&state.pool).await?;
    }
    Ok(Json(json!({"ok": true})))
}

/// Fetch fixtures for the GW's round from API-Football and store their ids.
pub async fn load_gw_fixtures(
    State(state): State<AppState>, _staff: StaffUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, (i32, Option<i32>)>(
        "select gw.number, c.api_league_id
         from fantasy_gameweeks gw
         join fantasy_seasons s on s.id = gw.season_id
         join fantasy_comps c on c.id = s.comp_id
         where gw.id = $1",
    ).bind(id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("gameweek not found"))?;
    let season_api: Option<i32> = sqlx::query_scalar(
        "select s.api_season from fantasy_gameweeks gw
         join fantasy_seasons s on s.id = gw.season_id where gw.id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    let (number, league_id) = row;
    let Some(league_id) = league_id else { return Err(ApiError::bad_request("comp sans api_league_id")) };
    let Some(api_season) = season_api else { return Err(ApiError::bad_request("saison sans api_season")) };

    let json = football_get(&state, "/fixtures", &[
        ("league", league_id.to_string()),
        ("season", api_season.to_string()),
        ("round", number.to_string()),
    ]).await?;
    let ids: Vec<i64> = json["response"].as_array().map(|a| {
        a.iter().filter_map(|f| f["fixture"]["id"].as_i64()).collect()
    }).unwrap_or_default();
    if ids.is_empty() {
        return Err(ApiError::bad_request("Aucun fixture pour ce round"));
    }
    sqlx::query("update fantasy_gameweeks set fixture_ids = $1 where id = $2")
        .bind(&ids).bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"fixture_ids": ids, "count": ids.len()})))
}

async fn football_get(state: &AppState, path: &str, params: &[(&str, String)]) -> ApiResult<Value> {
    let mut url = reqwest::Url::parse(&format!("https://{}{}", state.config.football_api_host, path))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    for (k, v) in params {
        url.query_pairs_mut().append_pair(k, v);
    }
    let client = reqwest::Client::new();
    for attempt in 0..2 {
        let res = client.get(url.clone())
            .header("x-apisports-key", &state.config.football_api_key)
            .send().await?;
        if (res.status().as_u16() == 429 || res.status().as_u16() == 403) && attempt == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            continue;
        }
        let json: Value = res.json().await?;
        return Ok(json);
    }
    Err(ApiError::internal("football api throttled"))
}

// ---------- challenges ----------

#[derive(Deserialize)]
pub struct ChallengePayload {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    title: String,
    description: Option<String>,
    reward: Option<String>,
    ends_at: Option<String>,
    endsAt: Option<String>,
}

pub async fn create_challenge(
    State(state): State<AppState>, _staff: StaffUser, Json(p): Json<ChallengePayload>,
) -> ApiResult<Json<Value>> {
    let ends = p.ends_at.or(p.endsAt).and_then(|s| {
        chrono::DateTime::parse_from_rfc3339(&s).ok().map(|d| d.with_timezone(&chrono::Utc))
    });
    let id: i64 = sqlx::query_scalar(
        "insert into fantasy_challenges (season_id, title, description, reward, ends_at)
         values ($1,$2,$3,$4,$5) returning id",
    ).bind(p.season_id.or(p.seasonId)).bind(&p.title).bind(&p.description)
    .bind(&p.reward).bind(ends).fetch_one(&state.pool).await?;
    Ok(Json(json!({"id": id})))
}

pub async fn list_challenges_admin(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (i64, Option<i64>, String, Option<String>, Option<String>, Option<chrono::DateTime<chrono::Utc>>, bool, chrono::DateTime<chrono::Utc>)>(
        "select id, season_id, title, description, reward, ends_at, is_active, created_at
         from fantasy_challenges order by created_at desc limit 50",
    ).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|c| json!({
        "id": c.0, "season_id": c.1, "title": c.2, "description": c.3, "reward": c.4,
        "ends_at": c.5, "is_active": c.6, "created_at": c.7,
    })).collect::<Vec<_>>())))
}

pub async fn delete_challenge(
    State(state): State<AppState>, _staff: StaffUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from fantasy_challenges where id = $1").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ---------- moderation: leagues / teams ----------

pub async fn admin_leagues(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (i64, String, String, Option<String>, i64, String, i32, String)>(
        "select l.id, l.name, l.type, l.description, l.season_id, s.name, c.api_league_id, c.name
         from fantasy_leagues l
         join fantasy_seasons s on s.id = l.season_id
         join fantasy_comps c on c.id = s.comp_id
         order by l.name",
    ).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|r| json!({
        "id": r.0, "name": r.1, "type": r.2, "description": r.3,
        "season_id": r.4,
        "fantasy_seasons": {"name": r.5, "api_season": r.6, "fantasy_comps": {"name": r.7, "api_league_id": r.6}},
    })).collect::<Vec<_>>())))
}

pub async fn admin_teams(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (i64, String, f64, Option<Uuid>, i64, String, i32, String)>(
        "select t.id, t.name, t.total_points, t.user_id, t.season_id, s.name, s.api_season, c.name
         from fantasy_teams t
         join fantasy_seasons s on s.id = t.season_id
         join fantasy_comps c on c.id = s.comp_id
         order by t.total_points desc limit 300",
    ).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|r| json!({
        "id": r.0, "name": r.1, "total_points": r.2, "user_id": r.3,
        "season_id": r.4,
        "fantasy_seasons": {"name": r.5, "api_season": r.6, "fantasy_comps": {"name": r.7}},
    })).collect::<Vec<_>>())))
}

pub async fn admin_delete_league(
    State(state): State<AppState>, _staff: StaffUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from fantasy_leagues where id = $1").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn admin_delete_team(
    State(state): State<AppState>, _staff: StaffUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from fantasy_teams where id = $1").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ---------- players admin ----------

#[derive(Deserialize)]
pub struct PlayerAdminQuery {
    q: Option<String>,
    search: Option<String>,
}

pub async fn admin_search_players(
    State(state): State<AppState>, _staff: StaffUser,
    Query(q): Query<PlayerAdminQuery>,
) -> ApiResult<Json<Value>> {
    let term = q.q.or(q.search).unwrap_or_default();
    let like = format!("%{}%", term.replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query_as::<_, (i64, String, String, f64, bool, Option<String>)>(
        "select id, name, position, price, enabled, club_name
         from fantasy_players where name ilike $1 limit 15",
    ).bind(&like).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|r| json!({
        "id": r.0, "name": r.1, "position": r.2, "price": r.3, "enabled": r.4, "club_name": r.5,
    })).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct PlayerPatch {
    price: Option<f64>,
    enabled: Option<bool>,
}

pub async fn admin_update_player(
    State(state): State<AppState>, _staff: StaffUser,
    Path(id): Path<i64>, Json(p): Json<PlayerPatch>,
) -> ApiResult<Json<Value>> {
    if let Some(price) = p.price {
        sqlx::query("update fantasy_players set price = $1, updated_at = now() where id = $2")
            .bind(price).bind(id).execute(&state.pool).await?;
    }
    if let Some(enabled) = p.enabled {
        sqlx::query("update fantasy_players set enabled = $1, updated_at = now() where id = $2")
            .bind(enabled).bind(id).execute(&state.pool).await?;
    }
    Ok(Json(json!({"ok": true})))
}

// ---------- scoring rules ----------

pub async fn get_rules(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rules: Option<Value> = sqlx::query_scalar(
        "select rules from fantasy_scoring_rules where id = 1",
    ).fetch_optional(&state.pool).await?.flatten();
    Ok(Json(json!({"rules": rules})))
}

#[derive(Deserialize)]
pub struct RulesPayload {
    rules: Value,
}

pub async fn put_rules(
    State(state): State<AppState>, staff: StaffUser,
    Json(p): Json<RulesPayload>,
) -> ApiResult<Json<Value>> {
    sqlx::query(
        "insert into fantasy_scoring_rules (id, rules, updated_at, updated_by)
         values (1, $1, now(), $2)
         on conflict (id) do update set rules = excluded.rules,
           updated_at = now(), updated_by = excluded.updated_by",
    ).bind(&p.rules).bind(staff.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ---------- player sync ----------

#[derive(Deserialize)]
pub struct SyncPlayersPayload {
    comp_api_league_id: Option<i32>,
    compApiLeagueId: Option<i32>,
    api_season: Option<i32>,
    apiSeason: Option<i32>,
}

/// Pull players from API-Football and upsert into fantasy_players.
/// Port of syncFantasyPlayers in src/services/fantasy.js.
pub async fn sync_players(
    State(state): State<AppState>, _staff: StaffUser, Json(p): Json<SyncPlayersPayload>,
) -> ApiResult<Json<Value>> {
    let league_id = p.comp_api_league_id.or(p.compApiLeagueId)
        .ok_or_else(|| ApiError::bad_request("comp_api_league_id requis"))?;
    let api_season = p.api_season.or(p.apiSeason)
        .ok_or_else(|| ApiError::bad_request("api_season requis"))?;

    let mut all: Vec<Value> = Vec::new();
    for page in 1..=20 {
        let json = football_get(&state, "/players", &[
            ("league", league_id.to_string()),
            ("season", api_season.to_string()),
            ("page", page.to_string()),
        ]).await?;
        let batch = json["response"].as_array().cloned().unwrap_or_default();
        let total = json["paging"]["total"].as_i64().unwrap_or(all.len() as i64 + batch.len() as i64);
        all.extend(batch.iter().cloned());
        if batch.is_empty() || all.len() as i64 >= total {
            break;
        }
    }
    if all.is_empty() {
        return Err(ApiError::bad_request("No players returned by API"));
    }

    // Preserve admin-adjusted prices.
    let api_ids: Vec<i32> = all.iter().filter_map(|p| p["player"]["id"].as_i64().map(|v| v as i32)).collect();
    let existing: Vec<(i32, f64)> = sqlx::query_as(
        "select api_player_id, price from fantasy_players where api_player_id = any($1)",
    ).bind(&api_ids).fetch_all(&state.pool).await?;
    let price_map: std::collections::HashMap<i32, f64> = existing.into_iter().collect();

    let pos_map = |raw: Option<&str>| -> &'static str {
        match raw {
            Some("Goalkeeper") => "G", Some("Defender") => "D",
            Some("Midfielder") => "M", Some("Attacker") | Some("Forward") => "F",
            _ => "M",
        }
    };
    let default_price = |pos: &str| match pos { "G" => 4.5, "D" => 4.5, "M" => 5.5, "F" => 7.0, _ => 5.0 };

    let mut count = 0i64;
    for p in &all {
        let stats = p["statistics"].as_array().and_then(|a| a.first());
        let raw_pos = stats.and_then(|s| s["games"]["position"].as_str());
        let pos = pos_map(raw_pos);
        let api_pid = p["player"]["id"].as_i64().unwrap_or(0) as i32;
        if api_pid == 0 { continue; }
        let price = price_map.get(&api_pid).copied().unwrap_or_else(|| default_price(pos));
        sqlx::query(
            "insert into fantasy_players
               (api_player_id, api_league_id, name, position, club_api_id, club_name, club_logo, photo, nationality, enabled, price, updated_at)
             values ($1,$2,$3,$4,$5,$6,$7,$8,$9,true,$10,now())
             on conflict (api_player_id) do update set
               api_league_id = excluded.api_league_id, name = excluded.name,
               position = excluded.position, club_api_id = excluded.club_api_id,
               club_name = excluded.club_name, club_logo = excluded.club_logo,
               photo = excluded.photo, nationality = excluded.nationality,
               enabled = true, updated_at = now()",
        )
        .bind(api_pid).bind(league_id)
        .bind(p["player"]["name"].as_str().unwrap_or(""))
        .bind(pos)
        .bind(stats.and_then(|s| s["team"]["id"].as_i64()).map(|v| v as i32))
        .bind(stats.and_then(|s| s["team"]["name"].as_str()))
        .bind(stats.and_then(|s| s["team"]["logo"].as_str()))
        .bind(p["player"]["photo"].as_str())
        .bind(p["player"]["nationality"].as_str())
        .bind(price)
        .execute(&state.pool).await?;
        count += 1;
    }
    Ok(Json(json!({"synced": count})))
}


