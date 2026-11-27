use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Notify;

use crate::error::{ApiError, ApiResult};
use crate::fantasy_scoring::{compute_gameweek_points, compute_player_points, LineupEntry};
use crate::AppState;

static RUNNING: std::sync::OnceLock<Arc<Notify>> = std::sync::OnceLock::new();
static RUNNING_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn notify_handle() -> Arc<Notify> {
    RUNNING.get_or_init(|| Arc::new(Notify::new())).clone()
}

pub fn is_running() -> bool {
    RUNNING_FLAG.load(std::sync::atomic::Ordering::Relaxed)
}

/// GET /api/fantasy/sync/status
pub async fn status() -> Json<Value> {
    axum::Json(serde_json::json!({"running": is_running()}))
}

/// POST /api/fantasy/sync — run the points engine now (staff session or cron bearer).
pub async fn trigger(State(state): State<AppState>, headers: axum::http::HeaderMap) -> ApiResult<Json<Value>> {
    let secret = state.config.cron_secret.as_deref()
        .or(state.config.fantasy_sync_key.as_deref())
        .unwrap_or("");
    let ok = crate::auth::resolve_user(&state, &headers).await?
        .map(|u| u.role == "admin" || u.role == "editor").unwrap_or(false)
        || (!secret.is_empty() && (
            headers.get("authorization").and_then(|v| v.to_str().ok())
                .map(|v| v == format!("Bearer {secret}")).unwrap_or(false)
            || headers.get("x-fantasy-key").and_then(|v| v.to_str().ok())
                .map(|v| v == secret).unwrap_or(false)
        ));
    if !ok {
        return Err(ApiError::unauthorized("Non autorisé"));
    }
    if is_running() {
        return Ok(Json(serde_json::json!({"status": "already_running"})));
    }
    RUNNING_FLAG.store(true, std::sync::atomic::Ordering::Relaxed);
    notify_handle().notify_one();
    Ok(Json(serde_json::json!({"status": "started"})))
}

/// Main engine loop — call once at startup.
pub async fn run_loop(state: AppState) {
    let notify = notify_handle();
    loop {
        run_once(&state).await;
        let secs = (state.config.fantasy_sync_interval_min.max(1) * 60) as u64;
        tokio::select! {
            _ = notify.notified() => {}
            _ = tokio::time::sleep(std::time::Duration::from_secs(secs)) => {}
        }
    }
}

pub async fn run_once(state: &AppState) {
    if RUNNING_FLAG.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let _guard = scopeguard(state);
    if let Err(e) = sync_all(state).await {
        tracing::error!("fantasy sync failed: {e}");
    }
}

fn scopeguard(state: &AppState) -> impl Drop + '_ {
    struct G(&'static std::sync::atomic::AtomicBool);
    impl Drop for G {
        fn drop(&mut self) { self.0.store(false, std::sync::atomic::Ordering::Relaxed); }
    }
    G(&RUNNING_FLAG)
}

#[derive(sqlx::FromRow)]
struct SeasonLite {
    id: i64,
    comp_id: i64,
    api_season: i32,
    free_transfers: i32,
    max_saved_transfers: i32,
}

#[derive(sqlx::FromRow)]
struct GwLite {
    id: i64,
    season_id: i64,
    number: i32,
    status: String,
    fixture_ids: Vec<i64>,
}

#[derive(sqlx::FromRow)]
struct FixtureLite {
    id: i64,
    league_id: i32,
    season: i32,
    round: Option<String>,
    status_short: Option<String>,
    fixture_json: Value,
}

fn i64v(v: &Value) -> i64 {
    v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)).unwrap_or(0)
}

/// Mirror of api/football.js cache-first fetch.
async fn football_fetch(state: &AppState, path: &str, params: &[(&str, String)]) -> ApiResult<Value> {
    let mut url = reqwest::Url::parse(&format!("https://{}{}", state.config.football_api_host, path))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    for (k, v) in params {
        url.query_pairs_mut().append_pair(k, v);
    }
    let key = format!("{}{}", path, url.query().unwrap_or(""));
    // Simple in-memory cache for the sync run.
    let client = reqwest::Client::new();
    for attempt in 0..3 {
        let res = client.get(url.clone())
            .header("x-apisports-key", &state.config.football_api_key)
            .send().await?;
        let status = res.status().as_u16();
        if (status == 429 || status == 403) && attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(1500 * (attempt + 1) as u64)).await;
            continue;
        }
        let json: Value = res.json().await?;
        tracing::debug!("football {} -> cached", key);
        return Ok(json);
    }
    Err(ApiError::internal("football api throttled"))
}

async fn sync_all(state: &AppState) -> ApiResult<()> {
    let seasons = sqlx::query_as::<_, SeasonLite>(
        "select s.id, s.comp_id, s.api_season, s.free_transfers, s.max_saved_transfers
         from fantasy_seasons s where s.status = 'active'",
    ).fetch_all(&state.pool).await?;
    for season in seasons {
        if let Err(e) = sync_season(state, &season).await {
            tracing::warn!("season {} sync error: {e}", season.id);
        }
    }
    Ok(())
}

async fn sync_season(state: &AppState, season: &SeasonLite) -> ApiResult<()> {
    let league_id: Option<i32> = sqlx::query_scalar(
        "select api_league_id from fantasy_comps where id = $1",
    ).bind(season.comp_id).fetch_optional(&state.pool).await?.flatten();
    let Some(league_id) = league_id else { return Ok(()) };

    let gws = sqlx::query_as::<_, GwLite>(
        "select id, season_id, number, status, fixture_ids
         from fantasy_gameweeks where season_id = $1 order by number",
    ).bind(season.id).fetch_all(&state.pool).await?;
    if gws.is_empty() {
        return Ok(());
    }

    // Ensure all fixture ids exist locally.
    let all_fids: Vec<i64> = gws.iter().flat_map(|g| g.fixture_ids.iter().copied()).collect();
    let existing: Vec<i64> = if all_fids.is_empty() { vec![] } else {
        sqlx::query_scalar("select id from fixtures where id = any($1)")
            .bind(&all_fids).fetch_all(&state.pool).await?
    };
    let missing: Vec<i64> = all_fids.iter().copied().filter(|f| !existing.contains(f)).collect();
    for chunk in missing.chunks(20) {
        let ids: Vec<String> = chunk.iter().map(|i| i.to_string()).collect();
        let json = football_fetch(state, "/fixtures", &[("ids", ids.join("-"))]).await?;
        for f in json["response"].as_array().into_iter().flatten() {
            upsert_fixture(state, f).await?;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }

    for gw in &gws {
        sync_gameweek(state, season, gw).await?;
    }
    credit_free_transfers(state, season, gws.last().map(|g| g.number).unwrap_or(1)).await;
    refresh_rankings(state, season.id).await?;
    Ok(())
}

async fn upsert_fixture(state: &AppState, f: &Value) -> ApiResult<()> {
    let fx = &f["fixture"];
    let id = i64v(&fx["id"]);
    if id == 0 { return Ok(()) }
    let league = &f["league"];
    let teams = &f["teams"];
    let goals = &f["goals"];
    let score = &f["score"];
    sqlx::query(
        "insert into fixtures (id, league_id, season, round, date, status, status_short,
           home_team_id, home_team_name, away_team_id, away_team_name,
           home_goals, away_goals, halftime_home, halftime_away, fixture_json)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
         on conflict (id) do update set
           status = excluded.status, status_short = excluded.status_short,
           home_goals = excluded.home_goals, away_goals = excluded.away_goals,
           halftime_home = excluded.halftime_home, halftime_away = excluded.halftime_away,
           fixture_json = excluded.fixture_json, updated_at = now()",
    )
    .bind(id)
    .bind(i64v(&league["id"]) as i32)
    .bind(i64v(&league["season"]) as i32)
    .bind(league["round"].as_str().map(String::from))
    .bind(fx["date"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&chrono::Utc)))
    .bind(fx["status"]["long"].as_str().map(String::from))
    .bind(fx["status"]["short"].as_str().map(String::from))
    .bind(i64v(&teams["home"]["id"]) as i32)
    .bind(teams["home"]["name"].as_str().map(String::from))
    .bind(i64v(&teams["away"]["id"]) as i32)
    .bind(teams["away"]["name"].as_str().map(String::from))
    .bind(goals["home"].as_i64())
    .bind(goals["away"].as_i64())
    .bind(score["halftime"]["home"].as_i64())
    .bind(score["halftime"]["away"].as_i64())
    .bind(f)
    .execute(&state.pool).await?;
    Ok(())
}

async fn sync_gameweek(state: &AppState, season: &SeasonLite, gw: &GwLite) -> ApiResult<()> {
    let all_finished = !gw.fixture_ids.is_empty() && {
        let statuses: Vec<Option<String>> = sqlx::query_scalar(
            "select status_short from fixtures where id = any($1)",
        ).bind(&gw.fixture_ids).fetch_all(&state.pool).await?;
        statuses.iter().all(|s| matches!(s.as_deref(), Some("FT") | Some("AET") | Some("PEN")))
            && statuses.len() as i64 == gw.fixture_ids.len() as i64
    };

    // Load rules once per gameweek.
    let rules: Value = sqlx::query_scalar::<_, Option<Value>>(
        "select rules from fantasy_scoring_rules where id = 1",
    ).fetch_optional(&state.pool).await?.flatten().unwrap_or_else(default_rules);

    // Compute player stats for this GW.
    for fid in &gw.fixture_ids {
        let fx: Option<FixtureLite> = sqlx::query_as::<_, FixtureLite>(
            "select id, league_id, season, round, status_short, fixture_json from fixtures where id = $1",
        ).bind(fid).fetch_optional(&state.pool).await?;
        let Some(fx) = fx else { continue };
        if fx.status_short.as_deref() != Some("FT") && fx.status_short.as_deref() != Some("AET")
            && fx.status_short.as_deref() != Some("PEN") { continue; }
        let stats_json = football_fetch(state, "/fixtures/players", &[("fixture", fid.to_string())]).await?;
        upsert_player_stats(state, season.id, gw.number, *fid, &stats_json["response"], &rules).await?;
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }

    // Compute team points for this GW.
    let lineups = sqlx::query_as::<_, (i64, i64, i64, i32, String, Option<i32>, bool, bool, Option<Value>)>(
        "select lu.id, lu.team_id, lu.player_id, lu.gw, lu.slot, lu.bench_order, lu.is_captain, lu.is_vc,
                (select jsonb_build_object(
                   'minutes', ps.minutes, 'goals', ps.goals, 'assists', ps.assists,
                   'yellow', ps.yellow, 'red', ps.red, 'clean_sheet', ps.clean_sheet,
                   'saves', ps.saves, 'penalty_saves', ps.penalty_saves,
                   'penalty_missed', ps.penalty_missed, 'own_goals', ps.own_goals,
                   'conceded', ps.conceded)
                 from fantasy_player_stats ps
                 where ps.player_id = lu.player_id and ps.season_id = $2 and ps.gw = $3) as stats
         from fantasy_lineups lu
         where lu.gw = $1",
    ).bind(gw.number).bind(season.id).bind(gw.number)
    .fetch_all(&state.pool).await?;

    let mut by_team: HashMap<i64, Vec<LineupEntry>> = HashMap::new();
    for (_, tid, pid, _, slot, bench, cap, vc, stats) in lineups {
        let pos: String = sqlx::query_scalar(
            "select position from fantasy_players where id = $1",
        ).bind(pid).fetch_one(&state.pool).await.unwrap_or_else(|_| "M".into());
        by_team.entry(tid).or_default().push(LineupEntry {
            player_id: pid, position: pos, slot, bench_order: bench,
            is_captain: cap, is_vc: vc, stats,
        });
    }

    for (tid, lineup) in by_team {
        let (total, rows, _) = compute_gameweek_points(&lineup, &rules);
        sqlx::query(
            "insert into fantasy_manager_points (team_id, season_id, gw, points, breakdown)
             values ($1,$2,$3,$4,$5)
             on conflict (team_id, gw) do update set points = excluded.points, breakdown = excluded.breakdown, computed_at = now()",
        ).bind(tid).bind(season.id).bind(gw.number).bind(total).bind(json!({"players": rows}))
        .execute(&state.pool).await?;
    }

    if all_finished && gw.status != "completed" {
        sqlx::query("update fantasy_gameweeks set status = 'completed' where id = $1")
            .bind(gw.id).execute(&state.pool).await?;
    }
    Ok(())
}

async fn upsert_player_stats(
    state: &AppState, season_id: i64, gw: i32, fixture_id: i64,
    response: &Value, rules: &Value,
) -> ApiResult<()> {
    for team_stats in response.as_array().into_iter().flatten() {
        let team = &team_stats["team"];
        let team_id = i64v(&team["id"]) as i32;
        for p in team_stats["players"].as_array().into_iter().flatten() {
            let pl = &p["player"];
            let api_pid = i64v(&pl["id"]) as i32;
            if api_pid == 0 { continue; }
            let fid: Option<i64> = sqlx::query_scalar(
                "select id from fantasy_players where api_player_id = $1",
            ).bind(api_pid).fetch_optional(&state.pool).await?.flatten();
            let Some(player_id) = fid else { continue };
            let stats = &p["statistics"];
            let games = &stats[0]["games"];
            let goals = &stats[0]["goals"];
            let cards = &stats[0]["cards"];
            let shots = &stats[0]["shots"];
            let passes = &stats[0]["passes"];
            let tackles = &stats[0]["tackles"];
            let duels = &stats[0]["duels"];
            let dribbles = &stats[0]["dribbles"];
            let fouls = &stats[0]["fouls"];
            let penalty = &stats[0]["penalty"];
            // conceded by opponent = opponent team goals
            let pos: String = sqlx::query_scalar(
                "select position from fantasy_players where id = $1",
            ).bind(player_id).fetch_one(&state.pool).await.unwrap_or_else(|_| "M".into());
            let is_gk = pos == "G";
            // conceded by opponent = opponent team goals
            let opp_goals: Option<i64> = sqlx::query_scalar(
                "select case when home_team_id = $2 then away_goals else home_goals end
                 from fixtures where id = $1",
            ).bind(fixture_id).bind(team_id).fetch_optional(&state.pool).await?.flatten();
            let conceded = if is_gk { 0 } else { opp_goals.unwrap_or(0) };
            let clean_sheet = opp_goals == Some(0);
            let minutes = games["minutes"].as_i64().unwrap_or(0) as i32;

            let mut st = serde_json::json!({
                "minutes": minutes, "goals": i64v(&goals["total"]),
                "assists": i64v(&goals["assists"]),
                "yellow": i64v(&cards["yellow"]), "red": i64v(&cards["red"]),
                "clean_sheet": clean_sheet, "saves": stats[0]["saves"].as_i64().unwrap_or(0),
                "penalty_saves": penalty["saved"].as_i64().unwrap_or(0),
                "penalty_missed": penalty["missed"].as_i64().unwrap_or(0),
                "own_goals": i64v(&goals["own"]), "conceded": conceded,
            });
            let (points, _) = compute_player_points(&st, &pos, rules);
            st["points"] = serde_json::json!(points);

            sqlx::query(
                "insert into fantasy_player_stats
                   (player_id, season_id, gw, fixture_id, minutes, goals, assists,
                    yellow, red, clean_sheet, saves, penalty_saves, penalty_missed,
                    own_goals, conceded, points, status, computed_at)
                 values ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,'computed',now())
                 on conflict (player_id, gw) do update set
                   fixture_id = excluded.fixture_id, minutes = excluded.minutes,
                   goals = excluded.goals, assists = excluded.assists,
                   yellow = excluded.yellow, red = excluded.red,
                   clean_sheet = excluded.clean_sheet, saves = excluded.saves,
                   penalty_saves = excluded.penalty_saves, penalty_missed = excluded.penalty_missed,
                   own_goals = excluded.own_goals, conceded = excluded.conceded,
                   points = excluded.points, status = excluded.status, computed_at = now()",
            )
            .bind(player_id).bind(season_id).bind(gw).bind(fixture_id)
            .bind(minutes).bind(i64v(&goals["total"]) as i32).bind(i64v(&goals["assists"]) as i32)
            .bind(i64v(&cards["yellow"]) as i32).bind(i64v(&cards["red"]) as i32)
            .bind(clean_sheet)
            .bind(stats[0]["saves"].as_i64().unwrap_or(0) as i32)
            .bind(penalty["saved"].as_i64().unwrap_or(0) as i32)
            .bind(penalty["missed"].as_i64().unwrap_or(0) as i32)
            .bind(i64v(&goals["own"]) as i32).bind(conceded as i32).bind(points)
            .execute(&state.pool).await?;
            let _ = shots; let _ = passes; let _ = tackles; let _ = duels; let _ = dribbles; let _ = fouls;
        }
    }
    Ok(())
}

fn default_rules() -> Value {
    serde_json::json!({
        "goal": {"G": 10, "D": 6, "M": 5, "F": 4},
        "assist": 3, "clean_sheet": {"G": 4, "D": 4, "M": 1, "F": 0},
        "appear_60_plus": 2, "appear_under_60": 1,
        "yellow": -1, "red": -3, "own_goal": -2,
        "saves_per_point": 3, "penalty_save": 5, "penalty_miss": -2,
        "conceded_per_point": 2, "conceded_positions": ["G", "D"],
        "captain_multiplier": 2
    })
}

/// Port of credit_free_transfers RPC.
async fn credit_free_transfers(state: &AppState, season: &SeasonLite, last_gw: i32) {
    let cap = (season.free_transfers + season.max_saved_transfers).min(3);
    let _ = sqlx::query(
        "update fantasy_teams set
           free_transfers = least(free_transfers + $1, $2),
           free_transfers_gw = $3
         where season_id = $4",
    )
    .bind(season.free_transfers as i32)
    .bind(cap)
    .bind(last_gw)
    .bind(season.id)
    .execute(&state.pool).await;
}

/// Port of fantasy_refresh_rankings.
async fn refresh_rankings(state: &AppState, season_id: i64) -> ApiResult<()> {
    sqlx::query(
        "update fantasy_teams t set total_points = coalesce((
           select sum(points) from fantasy_manager_points where team_id = t.id
         ), 0)
         where t.season_id = $1",
    ).bind(season_id).execute(&state.pool).await?;
    sqlx::query(
        "with ranked as (
           select team_id, row_number() over (order by points desc) as r
           from fantasy_manager_points where season_id = $1
         )
         update fantasy_manager_points mp set rank_overall = ranked.r
         from ranked where mp.team_id = ranked.team_id and mp.season_id = $1",
    ).bind(season_id).execute(&state.pool).await?;
    sqlx::query(
        "with ranked as (
           select team_id, gw, row_number() over (partition by gw order by points desc) as r
           from fantasy_manager_points where season_id = $1
         )
         update fantasy_manager_points mp set rank_gw = ranked.r
         from ranked
         where mp.team_id = ranked.team_id and mp.gw = ranked.gw and mp.season_id = $1",
    ).bind(season_id).execute(&state.pool).await?;
    Ok(())
}
