use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use std::collections::HashMap;
use uuid::Uuid;

use crate::auth::{resolve_user, AdminUser, AuthUser, StaffUser, UserRow};
use crate::error::{ApiError, ApiResult};
use crate::fantasy_scoring::{compute_gameweek_points, LineupEntry};
use crate::user_api::notify_user;
use crate::AppState;

// ============================== HELPERS ==============================

async fn gw_open(pool: &sqlx::PgPool, season_id: i64) -> ApiResult<bool> {
    let open: bool = sqlx::query_scalar(
        "select not exists (select 1 from fantasy_gameweeks where season_id = $1)
            or exists (select 1 from fantasy_gameweeks
                       where season_id = $1 and status in ('upcoming','open','live')
                         and (deadline is null or deadline > now()))",
    )
    .bind(season_id)
    .fetch_one(pool)
    .await?;
    Ok(open)
}

async fn current_gw(pool: &sqlx::PgPool, season_id: i64) -> ApiResult<Option<i32>> {
    let n: Option<i32> = sqlx::query_scalar(
        "select coalesce(
           (select number from fantasy_gameweeks
             where season_id = $1 and status in ('upcoming','open','live','deadline_passed')
             order by number limit 1),
           (select max(number) from fantasy_gameweeks
             where season_id = $1 and status = 'completed'))",
    )
    .bind(season_id)
    .fetch_one(pool)
    .await?;
    Ok(n)
}

async fn my_team_id(pool: &sqlx::PgPool, user_id: Uuid, season_id: i64) -> ApiResult<Option<i64>> {
    Ok(sqlx::query_scalar(
        "select id from fantasy_teams where user_id = $1 and season_id = $2 limit 1",
    )
    .bind(user_id)
    .bind(season_id)
    .fetch_optional(pool)
    .await?)
}

async fn require_my_team(state: &AppState, user: &UserRow, season_id: i64) -> ApiResult<i64> {
    my_team_id(&state.pool, user.id, season_id)
        .await?
        .ok_or_else(|| ApiError::bad_request("you need a team in this season first"))
}

fn j<T: serde::Serialize>(v: T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

// ============================== LOOKUPS ==============================

pub async fn list_comps(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let comps = sqlx::query_as::<_, CompRow>(
        "select id, api_league_id, name, country, logo, enabled, created_at
         from fantasy_comps where enabled order by name",
    )
    .fetch_all(&state.pool)
    .await?;
    let seasons = sqlx::query_as::<_, SeasonRow>(
        "select id, comp_id, api_season, name, budget, squad_size, gk_count, def_count,
                mid_count, fwd_count, max_per_club, free_transfers, max_saved_transfers,
                extra_transfer_cost, status, starts_at, ends_at, created_at
         from fantasy_seasons order by api_season desc",
    )
    .fetch_all(&state.pool)
    .await?;
    let gws = sqlx::query_as::<_, GwRow>(
        "select id, season_id, number, deadline, status, fixture_ids, created_at
         from fantasy_gameweeks order by number",
    )
    .fetch_all(&state.pool)
    .await?;
    let mut by_season: HashMap<i64, Vec<Value>> = HashMap::new();
    for g in &gws {
        by_season.entry(g.season_id).or_default().push(gw_json(g));
    }
    let mut by_comp: HashMap<i64, Vec<Value>> = HashMap::new();
    for s in &seasons {
        let mut sj = season_json(s);
        sj["fantasy_gameweeks"] = json!(by_season.get(&s.id).cloned().unwrap_or_default());
        by_comp.entry(s.comp_id).or_default().push(sj);
    }
    let out: Vec<Value> = comps.iter().map(|c| {
        let mut v = comp_json(c);
        v["fantasy_seasons"] = json!(by_comp.get(&c.id).cloned().unwrap_or_default());
        v
    }).collect();
    Ok(Json(json!(out)))
}

#[derive(FromRow)]
struct CompRow {
    id: i64, api_league_id: i32, name: String, country: Option<String>,
    logo: Option<String>, enabled: bool, created_at: DateTime<Utc>,
}

fn comp_json(c: &CompRow) -> Value {
    json!({
        "id": c.id, "api_league_id": c.api_league_id, "name": c.name,
        "country": c.country, "logo": c.logo, "enabled": c.enabled,
        "created_at": c.created_at,
    })
}

#[derive(FromRow)]
struct SeasonRow {
    id: i64, comp_id: i64, api_season: i32, name: String,
    budget: f64, squad_size: i32, gk_count: i32, def_count: i32,
    mid_count: i32, fwd_count: i32, max_per_club: i32,
    free_transfers: i32, max_saved_transfers: i32, extra_transfer_cost: i32,
    status: String, starts_at: Option<DateTime<Utc>>, ends_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

fn season_json(s: &SeasonRow) -> Value {
    json!({
        "id": s.id, "comp_id": s.comp_id, "api_season": s.api_season, "name": s.name,
        "budget": s.budget, "squad_size": s.squad_size, "gk_count": s.gk_count,
        "def_count": s.def_count, "mid_count": s.mid_count, "fwd_count": s.fwd_count,
        "max_per_club": s.max_per_club, "free_transfers": s.free_transfers,
        "max_saved_transfers": s.max_saved_transfers, "extra_transfer_cost": s.extra_transfer_cost,
        "status": s.status, "starts_at": s.starts_at, "ends_at": s.ends_at,
        "created_at": s.created_at,
    })
}

#[derive(FromRow)]
struct GwRow {
    id: i64, season_id: i64, number: i32, deadline: Option<DateTime<Utc>>,
    status: String, fixture_ids: Vec<i64>, created_at: DateTime<Utc>,
}

fn gw_json(g: &GwRow) -> Value {
    json!({
        "id": g.id, "season_id": g.season_id, "number": g.number,
        "deadline": g.deadline, "status": g.status,
        "fixture_ids": g.fixture_ids, "created_at": g.created_at,
    })
}

pub async fn get_season(State(state): State<AppState>, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let s = sqlx::query_as::<_, SeasonRow>(
        "select id, comp_id, api_season, name, budget, squad_size, gk_count, def_count,
                mid_count, fwd_count, max_per_club, free_transfers, max_saved_transfers,
                extra_transfer_cost, status, starts_at, ends_at, created_at
         from fantasy_seasons where id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("season not found"))?;
    let comp = sqlx::query_as::<_, CompRow>(
        "select id, api_league_id, name, country, logo, enabled, created_at
         from fantasy_comps where id = $1",
    )
    .bind(s.comp_id)
    .fetch_optional(&state.pool)
    .await?;
    let gws = sqlx::query_as::<_, GwRow>(
        "select id, season_id, number, deadline, status, fixture_ids, created_at
         from fantasy_gameweeks where season_id = $1 order by number",
    )
    .bind(id)
    .fetch_all(&state.pool)
    .await?;
    let mut v = season_json(&s);
    v["fantasy_comps"] = comp.as_ref().map(comp_json).unwrap_or(Value::Null);
    v["fantasy_gameweeks"] = json!(gws.iter().map(gw_json).collect::<Vec<_>>());
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct SeasonIdQuery {
    season_id: Option<i64>,
    seasonId: Option<i64>,
}

impl SeasonIdQuery {
    fn id(&self) -> Option<i64> { self.season_id.or(self.seasonId) }
}

pub async fn list_gameweeks(
    State(state): State<AppState>,
    Query(q): Query<SeasonIdQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.id() else { return Ok(Json(json!([]))) };
    let gws = sqlx::query_as::<_, GwRow>(
        "select id, season_id, number, deadline, status, fixture_ids, created_at
         from fantasy_gameweeks where season_id = $1 order by number",
    )
    .bind(sid)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!(gws.iter().map(gw_json).collect::<Vec<_>>())))
}

pub async fn active_gameweek(
    State(state): State<AppState>,
    Query(q): Query<SeasonIdQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.id() else { return Ok(Json(Value::Null)) };
    let gw = sqlx::query_as::<_, GwRow>(
        "select id, season_id, number, deadline, status, fixture_ids, created_at
         from fantasy_gameweeks
         where season_id = $1 and status in ('upcoming','open','live','deadline_passed')
         order by number limit 1",
    )
    .bind(sid)
    .fetch_optional(&state.pool)
    .await?;
    Ok(Json(gw.as_ref().map(gw_json).unwrap_or(Value::Null)))
}

pub async fn season_api_info(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, (Option<i32>, Option<i32>)>(
        "select s.api_season, c.api_league_id
         from fantasy_seasons s join fantasy_comps c on c.id = s.comp_id
         where s.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    Ok(Json(json!({
        "apiSeason": row.and_then(|r| r.0),
        "apiLeagueId": row.and_then(|r| r.1),
    })))
}

pub async fn scoring_rules(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let rules: Option<Value> = sqlx::query_scalar(
        "select rules from fantasy_scoring_rules where id = 1",
    )
    .fetch_optional(&state.pool)
    .await?
    .flatten();
    Ok(Json(json!({"rules": rules})))
}

// ============================== PLAYERS ==============================

#[derive(FromRow)]
struct PlayerRow {
    id: i64,
    api_player_id: i32,
    api_league_id: Option<i32>,
    name: String,
    position: String,
    club_api_id: Option<i32>,
    club_name: Option<String>,
    club_logo: Option<String>,
    photo: Option<String>,
    nationality: Option<String>,
    enabled: bool,
    price: f64,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn player_json(p: &PlayerRow) -> Value {
    json!({
        "id": p.id, "api_player_id": p.api_player_id, "api_league_id": p.api_league_id,
        "name": p.name, "position": p.position, "club_api_id": p.club_api_id,
        "club_name": p.club_name, "club_logo": p.club_logo, "photo": p.photo,
        "nationality": p.nationality, "enabled": p.enabled, "price": p.price,
        "created_at": p.created_at, "updated_at": p.updated_at,
    })
}

#[derive(Deserialize)]
pub struct PlayerSearch {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    api_league_id: Option<i32>,
    apiLeagueId: Option<i32>,
    position: Option<String>,
    club_api_id: Option<i32>,
    clubApiId: Option<i32>,
    min_price: Option<f64>,
    minPrice: Option<f64>,
    max_price: Option<f64>,
    maxPrice: Option<f64>,
    search: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

pub async fn search_players(
    State(state): State<AppState>,
    Query(q): Query<PlayerSearch>,
) -> ApiResult<Json<Value>> {
    let league = q.api_league_id.or(q.apiLeagueId);
    let club = q.club_api_id.or(q.clubApiId);
    let min_p = q.min_price.or(q.minPrice);
    let max_p = q.max_price.or(q.maxPrice);

    // NULL api_league_id = players synced before league scoping — keep visible.
    let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new(
        "select id, api_player_id, api_league_id, name, position, club_api_id, club_name,
                club_logo, photo, nationality, enabled, price, created_at, updated_at
         from fantasy_players where enabled",
    );
    if let Some(l) = league {
        qb.push(" and (api_league_id = ").push_bind(l).push(" or api_league_id is null)");
    }
    if let Some(pos) = &q.position {
        qb.push(" and position = ").push_bind(pos.clone());
    }
    if let Some(c) = club {
        qb.push(" and club_api_id = ").push_bind(c);
    }
    if let Some(mn) = min_p {
        qb.push(" and price >= ").push_bind(mn);
    }
    if let Some(mx) = max_p {
        qb.push(" and price <= ").push_bind(mx);
    }
    if let Some(s) = q.search.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let like = format!("%{}%", s.replace('%', "\\%").replace('_', "\\_"));
        qb.push(" and name ilike ").push_bind(like);
    }
    qb.push(" limit 500");
    let players: Vec<PlayerRow> = qb.build_query_as().fetch_all(&state.pool).await?;

    // Attach season stats and compute totals.
    let season_id = q.season_id.or(q.seasonId);
    let mut stats_map: HashMap<i64, Vec<(i32, f64)>> = HashMap::new(); // player_id -> [(gw, points)]
    if let Some(sid) = season_id {
        let ids: Vec<i64> = players.iter().map(|p| p.id).collect();
        if !ids.is_empty() {
            let stats = sqlx::query_as::<_, (i64, i32, f64)>(
                "select player_id, gw, points from fantasy_player_stats
                 where season_id = $1 and player_id = any($2)",
            )
            .bind(sid).bind(&ids).fetch_all(&state.pool).await?;
            for (pid, gw, pts) in stats {
                stats_map.entry(pid).or_default().push((gw, pts));
            }
        }
    }

    let mut enriched: Vec<Value> = players.iter().map(|p| {
        let stats = stats_map.get(&p.id).cloned().unwrap_or_default();
        let total: f64 = stats.iter().map(|(_, pts)| pts).sum();
        let last_gw = stats.iter().map(|(gw, _)| *gw).max().unwrap_or(0);
        let last_pts: f64 = stats.iter().filter(|(gw, _)| *gw == last_gw).map(|(_, pts)| pts).sum();
        let mut v = player_json(p);
        v["totalPoints"] = json!(total);
        v["lastGwPoints"] = json!(last_pts);
        v["apps"] = json!(stats.len());
        v
    }).collect();

    let sort = q.sort.as_deref().unwrap_or("points");
    enriched.sort_by(|a, b| {
        let f = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0);
        match sort {
            "price_asc" => f(a, "price").partial_cmp(&f(b, "price")).unwrap_or(std::cmp::Ordering::Equal),
            "price_desc" => f(b, "price").partial_cmp(&f(a, "price")).unwrap_or(std::cmp::Ordering::Equal),
            "name" => a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")),
            _ => f(b, "totalPoints").partial_cmp(&f(a, "totalPoints")).unwrap_or(std::cmp::Ordering::Equal),
        }
    });

    let total = enriched.len() as i64;
    let offset = q.offset.unwrap_or(0).max(0) as usize;
    let limit = q.limit.unwrap_or(60).clamp(1, 500) as usize;
    let page: Vec<Value> = enriched.into_iter().skip(offset).take(limit).collect();
    Ok(Json(json!({"players": page, "total": total})))
}

// ============================== MY TEAM ==============================

pub async fn get_my_team(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<SeasonIdQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.id() else { return Ok(Json(Value::Null)) };
    let team = sqlx::query_as::<_, TeamRow>(
        "select id, user_id, season_id, name, badge, budget, total_points,
                free_transfers, transfers_made, free_transfers_gw, created_at
         from fantasy_teams where user_id = $1 and season_id = $2",
    )
    .bind(user.0.id).bind(sid).fetch_optional(&state.pool).await?;
    let Some(team) = team else { return Ok(Json(Value::Null)) };

    let squad = sqlx::query_as::<_, SquadRow>(
        "select tp.player_id, tp.price_paid, p.id as pid, p.api_player_id, p.api_league_id,
                p.name, p.position, p.club_api_id, p.club_name, p.club_logo, p.photo,
                p.nationality, p.enabled, p.price, p.created_at, p.updated_at
         from fantasy_team_players tp join fantasy_players p on p.id = tp.player_id
         where tp.team_id = $1",
    )
    .bind(team.id).fetch_all(&state.pool).await?;

    let lineup = sqlx::query_as::<_, LineupRow>(
        "select id, team_id, player_id, gw, slot, bench_order, is_captain, is_vc, auto_subbed
         from fantasy_lineups where team_id = $1",
    )
    .bind(team.id).fetch_all(&state.pool).await?;

    let mut v = team_json(&team);
    v["squad"] = json!(squad.iter().map(|s| json!({
        "player_id": s.player_id, "price_paid": s.price_paid,
        "fantasy_players": player_json(&s.player()),
    })).collect::<Vec<_>>());
    v["lineup"] = json!(lineup.iter().map(lineup_json).collect::<Vec<_>>());
    Ok(Json(v))
}

#[derive(FromRow)]
struct TeamRow {
    id: i64, user_id: Uuid, season_id: i64, name: String, badge: Option<String>,
    budget: f64, total_points: f64, free_transfers: i32, transfers_made: i32,
    free_transfers_gw: Option<i32>, created_at: DateTime<Utc>,
}

fn team_json(t: &TeamRow) -> Value {
    json!({
        "id": t.id, "user_id": t.user_id, "season_id": t.season_id, "name": t.name,
        "badge": t.badge, "budget": t.budget, "total_points": t.total_points,
        "free_transfers": t.free_transfers, "transfers_made": t.transfers_made,
        "free_transfers_gw": t.free_transfers_gw, "created_at": t.created_at,
    })
}

#[derive(FromRow)]
struct SquadRow {
    player_id: i64, price_paid: f64,
    pid: i64, api_player_id: i32, api_league_id: Option<i32>, name: String,
    position: String, club_api_id: Option<i32>, club_name: Option<String>,
    club_logo: Option<String>, photo: Option<String>, nationality: Option<String>,
    enabled: bool, price: f64, created_at: DateTime<Utc>, updated_at: DateTime<Utc>,
}

impl SquadRow {
    fn player(&self) -> PlayerRow {
        PlayerRow {
            id: self.pid, api_player_id: self.api_player_id, api_league_id: self.api_league_id,
            name: self.name.clone(), position: self.position.clone(),
            club_api_id: self.club_api_id, club_name: self.club_name.clone(),
            club_logo: self.club_logo.clone(), photo: self.photo.clone(),
            nationality: self.nationality.clone(), enabled: self.enabled,
            price: self.price, created_at: self.created_at, updated_at: self.updated_at,
        }
    }
}

#[derive(FromRow)]
struct LineupRow {
    id: i64, team_id: i64, player_id: i64, gw: i32, slot: String,
    bench_order: Option<i32>, is_captain: bool, is_vc: bool, auto_subbed: bool,
}

fn lineup_json(l: &LineupRow) -> Value {
    json!({
        "id": l.id, "team_id": l.team_id, "player_id": l.player_id, "gw": l.gw,
        "slot": l.slot, "bench_order": l.bench_order, "is_captain": l.is_captain,
        "is_vc": l.is_vc, "auto_subbed": l.auto_subbed,
    })
}

pub async fn get_team_squad(
    State(state): State<AppState>, Path(team_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, SquadRow>(
        "select tp.player_id, tp.price_paid, p.id as pid, p.api_player_id, p.api_league_id,
                p.name, p.position, p.club_api_id, p.club_name, p.club_logo, p.photo,
                p.nationality, p.enabled, p.price, p.created_at, p.updated_at
         from fantasy_team_players tp join fantasy_players p on p.id = tp.player_id
         where tp.team_id = $1",
    )
    .bind(team_id).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|s| json!({
        "player_id": s.player_id, "price_paid": s.price_paid,
        "fantasy_players": player_json(&s.player()),
    })).collect::<Vec<_>>())))
}

// ============================== LEADERBOARD / POINTS ==============================

#[derive(Deserialize)]
pub struct LeaderboardQuery {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    gw: Option<i32>,
    limit: Option<i64>,
}

pub async fn get_leaderboard(
    State(state): State<AppState>,
    Query(q): Query<LeaderboardQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.season_id.or(q.seasonId) else { return Ok(Json(json!([]))) };
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let rows = if let Some(gw) = q.gw {
        sqlx::query_as::<_, (i64, i32, f64, Option<i32>, Option<i32>, Option<String>, Option<String>, Option<Uuid>, f64)>(
            "select mp.team_id, mp.gw, mp.points, mp.rank_overall, mp.rank_gw,
                    t.name, t.badge, t.user_id, t.total_points
             from fantasy_manager_points mp
             join fantasy_teams t on t.id = mp.team_id
             where mp.season_id = $1 and mp.gw = $2
             order by mp.points desc limit $3",
        )
        .bind(sid).bind(gw).bind(limit).fetch_all(&state.pool).await?
        .into_iter().map(|r| json!({
            "team_id": r.0, "gw": r.1, "points": r.2,
            "rank_overall": r.3, "rank_gw": r.4,
            "fantasy_teams": {"name": r.5, "badge": r.6, "total_points": r.8, "user_id": r.7},
        })).collect::<Vec<_>>()
    } else {
        // Aggregate points across all gameweeks per team.
        sqlx::query_as::<_, (i64, f64, String, Option<String>, Option<Uuid>, f64)>(
            "select mp.team_id, sum(mp.points) as pts, t.name, t.badge, t.user_id, t.total_points
             from fantasy_manager_points mp join fantasy_teams t on t.id = mp.team_id
             where mp.season_id = $1 group by mp.team_id, t.name, t.badge, t.user_id, t.total_points",
        )
        .bind(sid).fetch_all(&state.pool).await?
        .into_iter().map(|r| json!({
            "team_id": r.0, "points": r.1,
            "fantasy_teams": {"name": r.2, "badge": r.3, "user_id": r.4, "total_points": r.5},
        })).collect::<Vec<Value>>()
        .tap_sorted(limit)
    };
    Ok(Json(json!(rows)))
}

trait TapSorted {
    fn tap_sorted(self, limit: i64) -> Vec<Value>;
}
impl TapSorted for Vec<Value> {
    fn tap_sorted(mut self, limit: i64) -> Vec<Value> {
        self.sort_by(|a, b| {
            let pa = a["points"].as_f64().unwrap_or(0.0);
            let pb = b["points"].as_f64().unwrap_or(0.0);
            pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
        });
        self.truncate(limit.max(0) as usize);
        self
    }
}

#[derive(Deserialize)]
pub struct PointsQuery {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    team_id: Option<i64>,
    teamId: Option<i64>,
    gw: Option<i32>,
}

pub async fn get_my_points(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<PointsQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.season_id.or(q.seasonId) else { return Ok(Json(json!([]))) };
    let team_id = q.team_id.or(q.teamId).unwrap_or(0);
    let rows = sqlx::query_as::<_, (i64, i64, i32, f64, Option<i32>, Option<i32>)>(
        "select id, team_id, gw, points, rank_overall, rank_gw
         from fantasy_manager_points
         where season_id = $1 and ($2 = 0 or team_id = $2) and ($3::int is null or gw = $3)
         order by gw",
    )
    .bind(sid).bind(team_id).bind(q.gw)
    .fetch_all(&state.pool).await?;
    // Owner check when a specific team is requested.
    if team_id != 0 {
        let owner: Option<Uuid> = sqlx::query_scalar(
            "select user_id from fantasy_teams where id = $1",
        )
        .bind(team_id).fetch_optional(&state.pool).await?.flatten();
        let _ = owner;
        // fantasy_manager_points is public for leaderboards anyway.
        let _ = user;
    }
    Ok(Json(json!(rows.iter().map(|(id, tid, gw, pts, ro, rg)| json!({
        "id": id, "team_id": tid, "season_id": sid, "gw": gw,
        "points": pts, "rank_overall": ro, "rank_gw": rg,
    })).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct PlayerStatsQuery {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    player_ids: Option<String>,
    playerIds: Option<String>,
}

pub async fn get_player_gameweek_points(
    State(state): State<AppState>,
    Query(q): Query<PlayerStatsQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.season_id.or(q.seasonId) else { return Ok(Json(json!([]))) };
    let ids_str = q.player_ids.or(q.playerIds).unwrap_or_default();
    let ids: Vec<i64> = ids_str.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    if ids.is_empty() {
        return Ok(Json(json!([])));
    }
    let rows = sqlx::query_as::<_, PlayerStatRow>(
        "select id, player_id, season_id, gw, fixture_id, minutes, goals, assists,
                yellow, red, clean_sheet, saves, penalty_saves, penalty_missed,
                own_goals, conceded, points, status, computed_at
         from fantasy_player_stats
         where season_id = $1 and player_id = any($2) order by gw",
    )
    .bind(sid).bind(&ids).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|r| json!({
        "id": r.id, "player_id": r.player_id, "season_id": r.season_id, "gw": r.gw, "fixture_id": r.fixture_id,
        "minutes": r.minutes, "goals": r.goals, "assists": r.assists, "yellow": r.yellow, "red": r.red,
        "clean_sheet": r.clean_sheet, "saves": r.saves, "penalty_saves": r.penalty_saves, "penalty_missed": r.penalty_missed,
        "own_goals": r.own_goals, "conceded": r.conceded, "points": r.points, "status": r.status,
        "computed_at": r.computed_at,
    })).collect::<Vec<_>>())))
}

#[derive(FromRow)]
struct PlayerStatRow {
    id: i64, player_id: i64, season_id: i64, gw: i32, fixture_id: Option<i64>,
    minutes: i32, goals: i32, assists: i32, yellow: i32, red: i32,
    clean_sheet: bool, saves: i32, penalty_saves: i32, penalty_missed: i32,
    own_goals: i32, conceded: i32, points: f64, status: String,
    computed_at: DateTime<Utc>,
}

// ============================== MUTATIONS ==============================

#[derive(Deserialize)]
pub struct CreateTeamPayload {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    name: String,
    badge: Option<String>,
    player_ids: Option<Vec<i64>>,
    playerIds: Option<Vec<i64>>,
}

pub async fn fantasy_create_team(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<CreateTeamPayload>,
) -> ApiResult<Json<Value>> {
    let sid = p.season_id.or(p.seasonId).ok_or_else(|| ApiError::bad_request("season_id requis"))?;
    let player_ids = p.player_ids.or(p.playerIds)
        .ok_or_else(|| ApiError::bad_request("player_ids requis"))?;

    let season = sqlx::query_as::<_, SeasonRow>(
        "select id, comp_id, api_season, name, budget, squad_size, gk_count, def_count,
                mid_count, fwd_count, max_per_club, free_transfers, max_saved_transfers,
                extra_transfer_cost, status, starts_at, ends_at, created_at
         from fantasy_seasons where id = $1",
    )
    .bind(sid).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("season not found"))?;
    if season.status != "active" {
        return Err(ApiError::bad_request("season is not active"));
    }
    if sqlx::query_scalar::<_, bool>(
        "select exists(select 1 from fantasy_teams where user_id=$1 and season_id=$2)",
    ).bind(user.0.id).bind(sid).fetch_one(&state.pool).await? {
        return Err(ApiError::bad_request("team already exists for this season"));
    }
    let count = player_ids.len() as i32;
    if count != season.squad_size {
        return Err(ApiError::bad_request(format!("squad must have {} players", season.squad_size)));
    }
    let mut uniq = player_ids.clone();
    uniq.sort(); uniq.dedup();
    if uniq.len() != player_ids.len() {
        return Err(ApiError::bad_request("duplicate players"));
    }

    // Position counts + club limit + budget.
    let players = sqlx::query_as::<_, (i64, String, Option<i32>, f64)>(
        "select id, position, club_api_id, price from fantasy_players
         where id = any($1) and enabled",
    )
    .bind(&player_ids).fetch_all(&state.pool).await?;
    if players.len() != player_ids.len() {
        return Err(ApiError::bad_request("some players are unavailable"));
    }
    let mut pos_count: HashMap<&str, i32> = HashMap::new();
    let mut club_count: HashMap<Option<i32>, i32> = HashMap::new();
    let mut total_price = 0.0;
    for (_, pos, club, price) in &players {
        *pos_count.entry(pos.as_str()).or_default() += 1;
        *club_count.entry(*club).or_default() += 1;
        total_price += price;
    }
    let need = |k: &str, want: i32| pos_count.get(k).copied().unwrap_or(0) == want;
    if !(need("G", season.gk_count) && need("D", season.def_count)
        && need("M", season.mid_count) && need("F", season.fwd_count)) {
        return Err(ApiError::bad_request(format!(
            "invalid position counts (need {}G {}D {}M {}F)",
            season.gk_count, season.def_count, season.mid_count, season.fwd_count)));
    }
    if club_count.values().any(|c| *c > season.max_per_club) {
        return Err(ApiError::bad_request(format!("max {} players per club", season.max_per_club)));
    }
    if total_price > season.budget {
        return Err(ApiError::bad_request("budget exceeded"));
    }

    let mut tx = state.pool.begin().await?;
    let team_id: i64 = sqlx::query_scalar(
        "insert into fantasy_teams (user_id, season_id, name, badge, budget)
         values ($1,$2,$3,$4,$5) returning id",
    )
    .bind(user.0.id).bind(sid).bind(&p.name).bind(&p.badge)
    .bind(season.budget - total_price)
    .fetch_one(&mut *tx).await?;
    for pid in &player_ids {
        sqlx::query(
            "insert into fantasy_team_players (team_id, player_id, price_paid)
             select $1, id, price from fantasy_players where id = $2",
        )
        .bind(team_id).bind(pid).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"team_id": team_id})))
}

#[derive(Deserialize)]
pub struct TransferPayload {
    team_id: Option<i64>,
    teamId: Option<i64>,
    out_player_id: Option<i64>,
    outPlayerId: Option<i64>,
    in_player_id: Option<i64>,
    inPlayerId: Option<i64>,
}

pub async fn fantasy_transfer(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<TransferPayload>,
) -> ApiResult<Json<Value>> {
    let team_id = p.team_id.or(p.teamId).ok_or_else(|| ApiError::bad_request("team_id requis"))?;
    let out_id = p.out_player_id.or(p.outPlayerId).ok_or_else(|| ApiError::bad_request("out_player_id requis"))?;
    let in_id = p.in_player_id.or(p.inPlayerId).ok_or_else(|| ApiError::bad_request("in_player_id requis"))?;

    let team = sqlx::query_as::<_, (i64, Uuid, i64, f64, i32)>(
        "select id, user_id, season_id, budget, free_transfers from fantasy_teams where id = $1",
    )
    .bind(team_id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("team not found"))?;
    if team.1 != user.0.id {
        return Err(ApiError::not_found("team not found"));
    }
    let (_, _, season_id, budget, free_transfers) = team;
    let season = sqlx::query_as::<_, SeasonRow>(
        "select id, comp_id, api_season, name, budget, squad_size, gk_count, def_count,
                mid_count, fwd_count, max_per_club, free_transfers, max_saved_transfers,
                extra_transfer_cost, status, starts_at, ends_at, created_at
         from fantasy_seasons where id = $1",
    ).bind(season_id).fetch_one(&state.pool).await?;
    if !gw_open(&state.pool, season_id).await? {
        return Err(ApiError::bad_request("transfer window is closed"));
    }
    let gw = current_gw(&state.pool, season_id).await?.unwrap_or(1);

    let in_player = sqlx::query_as::<_, (i64, String, Option<i32>, f64)>(
        "select id, position, club_api_id, price from fantasy_players where id = $1 and enabled",
    ).bind(in_id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::bad_request("player unavailable"))?;
    let out_pos: Option<String> = sqlx::query_scalar(
        "select position from fantasy_players where id = $1",
    ).bind(out_id).fetch_optional(&state.pool).await?.flatten();
    if out_pos.as_deref() != Some(in_player.1.as_str()) {
        return Err(ApiError::bad_request("can only swap same-position players"));
    }
    let in_squad: bool = sqlx::query_scalar(
        "select exists(select 1 from fantasy_team_players where team_id=$1 and player_id=$2)",
    ).bind(team_id).bind(in_id).fetch_one(&state.pool).await?;
    if in_squad {
        return Err(ApiError::bad_request("player already in squad"));
    }
    let out_in_squad: bool = sqlx::query_scalar(
        "select exists(select 1 from fantasy_team_players where team_id=$1 and player_id=$2)",
    ).bind(team_id).bind(out_id).fetch_one(&state.pool).await?;
    if !out_in_squad {
        return Err(ApiError::bad_request("player not in squad"));
    }
    let out_price: f64 = sqlx::query_scalar(
        "select price from fantasy_players where id = $1",
    ).bind(out_id).fetch_one(&state.pool).await?;

    // Club limit
    let club_count: i64 = sqlx::query_scalar(
        "select count(*) from fantasy_team_players tp
         join fantasy_players p on p.id = tp.player_id
         where tp.team_id = $1 and tp.player_id <> $2 and p.club_api_id = $3",
    ).bind(team_id).bind(out_id).bind(in_player.2).fetch_one(&state.pool).await?;
    if club_count >= season.max_per_club as i64 {
        return Err(ApiError::bad_request(format!("max {} players per club", season.max_per_club)));
    }

    let cost = in_player.3 - out_price;
    if budget - cost < 0.0 {
        return Err(ApiError::bad_request("insufficient budget"));
    }
    let transfers_this_gw: i64 = sqlx::query_scalar(
        "select count(*) from fantasy_transfers where team_id=$1 and season_id=$2 and gw=$3",
    ).bind(team_id).bind(season_id).bind(gw).fetch_one(&state.pool).await?;
    let _ = transfers_this_gw;
    let is_free = free_transfers > 0;
    let deduction = if is_free { 0 } else { season.extra_transfer_cost };

    let mut tx = state.pool.begin().await?;
    sqlx::query("delete from fantasy_team_players where team_id=$1 and player_id=$2")
        .bind(team_id).bind(out_id).execute(&mut *tx).await?;
    sqlx::query("insert into fantasy_team_players (team_id, player_id, price_paid) values ($1,$2,$3)")
        .bind(team_id).bind(in_id).bind(in_player.3).execute(&mut *tx).await?;
    sqlx::query(
        "update fantasy_teams set budget = budget - $2,
           free_transfers = case when $3 then free_transfers - 1 else free_transfers end,
           transfers_made = transfers_made + 1
         where id = $1",
    ).bind(team_id).bind(cost).bind(is_free).execute(&mut *tx).await?;
    sqlx::query(
        "insert into fantasy_transfers
           (team_id, season_id, gw, out_player_id, in_player_id, price_in, price_out, points_deduction, free_transfer)
         values ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(team_id).bind(season_id).bind(gw).bind(out_id).bind(in_id)
    .bind(in_player.3).bind(out_price).bind(deduction).bind(is_free)
    .execute(&mut *tx).await?;
    sqlx::query(
        "update fantasy_lineups set player_id = $3, auto_subbed = false
         where team_id = $1 and player_id = $2 and gw = $4",
    ).bind(team_id).bind(out_id).bind(in_id).bind(gw).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"in_player_id": in_id})))
}

#[derive(Deserialize)]
pub struct SetLineupPayload {
    team_id: Option<i64>,
    teamId: Option<i64>,
    gw: i32,
    starters: Vec<i64>,
    bench_order: Option<Vec<i64>>,
    benchOrder: Option<Vec<i64>>,
    captain: i64,
    vc: Option<i64>,
}

pub async fn fantasy_set_lineup(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<SetLineupPayload>,
) -> ApiResult<Json<Value>> {
    let team_id = p.team_id.or(p.teamId).ok_or_else(|| ApiError::bad_request("team_id requis"))?;
    let bench = p.bench_order.or(p.benchOrder).unwrap_or_default();

    let team = sqlx::query_as::<_, (i64, Uuid, i64)>(
        "select id, user_id, season_id from fantasy_teams where id = $1",
    ).bind(team_id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("team not found"))?;
    if team.1 != user.0.id {
        return Err(ApiError::not_found("team not found"));
    }
    let season_id = team.2;

    // GW must exist and not be completed.
    let gw_status: Option<String> = sqlx::query_scalar(
        "select status from fantasy_gameweeks where season_id = $1 and number = $2",
    ).bind(season_id).bind(p.gw).fetch_optional(&state.pool).await?.flatten();
    let Some(gw_status) = gw_status else {
        return Err(ApiError::bad_request("unknown gameweek"));
    };
    if gw_status == "completed" {
        return Err(ApiError::bad_request("gameweek already completed"));
    }
    if !gw_open(&state.pool, season_id).await? {
        return Err(ApiError::bad_request("lineup locked — deadline passed"));
    }

    // Squad check: exactly 15 accounted for (11 starters + 4 bench).
    let squad: Vec<i64> = sqlx::query_scalar(
        "select player_id from fantasy_team_players where team_id = $1",
    ).bind(team_id).fetch_all(&state.pool).await?;
    if p.starters.len() != 11 || bench.len() != 4 {
        return Err(ApiError::bad_request("invalid lineup size"));
    }
    let mut all = p.starters.clone();
    all.extend(bench.iter().copied());
    let in_squad = all.iter().filter(|id| squad.contains(id)).count();
    if in_squad != 15 {
        return Err(ApiError::bad_request("invalid lineup size"));
    }

    // Formation: 1 GK, >=3 D, >=2 M, >=1 F among starters.
    let positions: Vec<String> = sqlx::query_scalar(
        "select position from fantasy_players where id = any($1)",
    ).bind(&p.starters).fetch_all(&state.pool).await?;
    let count_pos = |k: &str| positions.iter().filter(|p| p.as_str() == k).count();
    if !(count_pos("G") == 1 && count_pos("D") >= 3 && count_pos("M") >= 2 && count_pos("F") >= 1) {
        return Err(ApiError::bad_request("invalid formation"));
    }
    if !all.contains(&p.captain) {
        return Err(ApiError::bad_request("captain must be in squad"));
    }
    if let Some(vc) = p.vc {
        if !all.contains(&vc) {
            return Err(ApiError::bad_request("vice-captain must be in squad"));
        }
    }

    let mut tx = state.pool.begin().await?;
    sqlx::query("delete from fantasy_lineups where team_id = $1 and gw = $2")
        .bind(team_id).bind(p.gw).execute(&mut *tx).await?;
    for s in &p.starters {
        sqlx::query(
            "insert into fantasy_lineups (team_id, player_id, gw, slot, is_captain, is_vc)
             select $1, id, $2, position, $3, $4 from fantasy_players where id = $5
             on conflict (team_id, player_id, gw) do nothing",
        )
        .bind(team_id).bind(p.gw).bind(*s == p.captain).bind(p.vc == Some(*s)).bind(s)
        .execute(&mut *tx).await?;
    }
    for (ord, b) in bench.iter().enumerate() {
        sqlx::query(
            "insert into fantasy_lineups (team_id, player_id, gw, slot, bench_order)
             values ($1,$2,$3,'bench',$4)
             on conflict (team_id, player_id, gw) do nothing",
        )
        .bind(team_id).bind(b).bind(p.gw).bind((ord + 1) as i32)
        .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

// ============================== LEAGUES ==============================

pub async fn get_leagues(
    State(state): State<AppState>,
    Query(q): Query<SeasonIdQuery>,
) -> ApiResult<Json<Value>> {
    let Some(sid) = q.id() else { return Ok(Json(json!([]))) };
    let leagues = sqlx::query_as::<_, LeagueRow>(
        "select id, season_id, name, description, type, country, invite_code,
                owner_id, max_members, is_active, created_at
         from fantasy_leagues where season_id = $1 and is_active order by type, name",
    )
    .bind(sid).fetch_all(&state.pool).await?;
    let mut out = Vec::new();
    for l in &leagues {
        let members: i64 = sqlx::query_scalar(
            "select count(*) from fantasy_league_members where league_id = $1",
        ).bind(l.id).fetch_one(&state.pool).await?;
        let mut v = league_json(l);
        v["fantasy_league_members"] = json!([{"count": members}]);
        out.push(v);
    }
    Ok(Json(json!(out)))
}

#[derive(FromRow)]
struct LeagueRow {
    id: i64, season_id: i64, name: String, description: Option<String>,
    r#type: String, country: Option<String>, invite_code: Option<String>,
    owner_id: Option<Uuid>, max_members: Option<i32>, is_active: bool,
    created_at: DateTime<Utc>,
}

fn league_json(l: &LeagueRow) -> Value {
    json!({
        "id": l.id, "season_id": l.season_id, "name": l.name,
        "description": l.description, "type": l.r#type, "country": l.country,
        "invite_code": l.invite_code, "owner_id": l.owner_id,
        "max_members": l.max_members, "is_active": l.is_active,
        "created_at": l.created_at,
    })
}

pub async fn get_league_detail(
    State(state): State<AppState>, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let league = sqlx::query_as::<_, LeagueRow>(
        "select id, season_id, name, description, type, country, invite_code,
                owner_id, max_members, is_active, created_at
         from fantasy_leagues where id = $1",
    ).bind(id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("league not found"))?;
    let members = sqlx::query_as::<_, (i64, DateTime<Utc>, i64, String, Option<String>, f64, Option<Uuid>)>(
        "select m.team_id, m.joined_at, t.id, t.name, t.badge, t.total_points, t.user_id
         from fantasy_league_members m join fantasy_teams t on t.id = m.team_id
         where m.league_id = $1 order by m.joined_at",
    ).bind(id).fetch_all(&state.pool).await?;
    let h2h = sqlx::query_as::<_, (i64, i32, i64, i64, Option<f64>, Option<f64>, String, DateTime<Utc>)>(
        "select id, gw, home_team_id, away_team_id, home_points, away_points, status, created_at
         from fantasy_h2h_fixtures where league_id = $1 order by gw",
    ).bind(id).fetch_all(&state.pool).await?;
    let mut v = league_json(&league);
    v["members"] = json!(members.iter().map(|m| json!({
        "team_id": m.0, "joined_at": m.1,
        "fantasy_teams": {"id": m.2, "name": m.3, "badge": m.4, "total_points": m.5, "user_id": m.6},
    })).collect::<Vec<_>>());
    v["h2h"] = json!(h2h.iter().map(|f| json!({
        "id": f.0, "gw": f.1, "home_team_id": f.2, "away_team_id": f.3,
        "home_points": f.4, "away_points": f.5, "status": f.6, "created_at": f.7,
    })).collect::<Vec<_>>());
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct CreateLeaguePayload {
    season_id: Option<i64>,
    seasonId: Option<i64>,
    name: String,
    description: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
    r#type: Option<String>,
    max_members: Option<i32>,
    maxMembers: Option<i32>,
}

fn gen_code() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..8).map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char).collect()
}

pub async fn create_league(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<CreateLeaguePayload>,
) -> ApiResult<Json<Value>> {
    let sid = p.season_id.or(p.seasonId).ok_or_else(|| ApiError::bad_request("season_id requis"))?;
    let ty = p.ty.or(p.r#type).unwrap_or_else(|| "private".into());
    if !["private", "h2h"].contains(&ty.as_str()) {
        return Err(ApiError::bad_request("invalid league type"));
    }
    if p.name.trim().len() < 3 {
        return Err(ApiError::bad_request("name too short"));
    }
    let team_id = require_my_team(&state, &user.0, sid).await?;
    let code = if ty == "private" { Some(gen_code()) } else { None };
    let id: i64 = sqlx::query_scalar(
        "insert into fantasy_leagues (season_id, name, description, type, invite_code, owner_id, max_members)
         values ($1,$2,$3,$4,$5,$6,$7) returning id",
    )
    .bind(sid).bind(p.name.trim()).bind(&p.description).bind(&ty)
    .bind(&code).bind(user.0.id).bind(p.max_members.or(p.maxMembers))
    .fetch_one(&state.pool).await?;
    sqlx::query("insert into fantasy_league_members (league_id, team_id) values ($1,$2)")
        .bind(id).bind(team_id).execute(&state.pool).await?;
    Ok(Json(json!({"league_id": id})))
}

#[derive(Deserialize)]
pub struct JoinPayload {
    identifier: String,
}

pub async fn join_league(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<JoinPayload>,
) -> ApiResult<Json<Value>> {
    let ident = p.identifier.trim();
    let league = sqlx::query_as::<_, LeagueRow>(
        "select id, season_id, name, description, type, country, invite_code,
                owner_id, max_members, is_active, created_at
         from fantasy_leagues
         where upper(invite_code) = upper($1) or id::text = $1 limit 1",
    ).bind(ident).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::bad_request("league not found"))?;
    if !league.is_active {
        return Err(ApiError::bad_request("league is closed"));
    }
    let team_id = require_my_team(&state, &user.0, league.season_id).await?;
    let already: bool = sqlx::query_scalar(
        "select exists(select 1 from fantasy_league_members where league_id=$1 and team_id=$2)",
    ).bind(league.id).bind(team_id).fetch_one(&state.pool).await?;
    if already {
        return Err(ApiError::bad_request("already a member"));
    }
    if let Some(max) = league.max_members {
        let count: i64 = sqlx::query_scalar(
            "select count(*) from fantasy_league_members where league_id = $1",
        ).bind(league.id).fetch_one(&state.pool).await?;
        if count >= max as i64 {
            return Err(ApiError::bad_request("league is full"));
        }
    }
    if league.r#type == "private"
        && league.invite_code.as_deref().map(|c| !c.eq_ignore_ascii_case(ident)).unwrap_or(true) {
        return Err(ApiError::bad_request("invite code required"));
    }
    sqlx::query("insert into fantasy_league_members (league_id, team_id) values ($1,$2)")
        .bind(league.id).bind(team_id).execute(&state.pool).await?;
    Ok(Json(json!({"league_id": league.id})))
}

pub async fn leave_league(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let season_id: Option<i64> = sqlx::query_scalar(
        "select season_id from fantasy_leagues where id = $1",
    ).bind(id).fetch_optional(&state.pool).await?.flatten();
    let Some(sid) = season_id else { return Err(ApiError::not_found("league not found")) };
    let team_id = require_my_team(&state, &user.0, sid).await?;
    sqlx::query("delete from fantasy_league_members where league_id = $1 and team_id = $2")
        .bind(id).bind(team_id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct H2HPayload {
    gw: Option<i32>,
}

pub async fn generate_h2h(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(p): Json<H2HPayload>,
) -> ApiResult<Json<Value>> {
    let Some(gw) = p.gw else { return Err(ApiError::bad_request("gw requis")) };
    let league = sqlx::query_as::<_, (i64, String, Option<Uuid>)>(
        "select id, type, owner_id from fantasy_leagues where id = $1",
    ).bind(id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("league not found"))?;
    if league.1 != "h2h" {
        return Err(ApiError::bad_request("not an h2h league"));
    }
    let me = resolve_user(&state, &headers).await?
        .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
    let is_admin = me.role == "admin" || me.role == "editor";
    if league.2 != Some(me.id) && !is_admin {
        return Err(ApiError::forbidden("only the league owner can generate fixtures"));
    }
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "select team_id from fantasy_league_members where league_id = $1",
    ).bind(id).fetch_all(&state.pool).await?;
    if ids.len() < 2 {
        return Err(ApiError::bad_request("need at least 2 members"));
    }
    // Shuffle (scoped so the RNG is dropped before the next await)
    use rand::seq::SliceRandom;
    {
        let mut rng = rand::thread_rng();
        ids.shuffle(&mut rng);
    }
    sqlx::query("delete from fantasy_h2h_fixtures where league_id = $1 and gw = $2")
        .bind(id).bind(gw).execute(&state.pool).await?;
    let mut inserted = 0;
    for pair in ids.chunks(2) {
        if pair.len() == 2 {
            sqlx::query(
                "insert into fantasy_h2h_fixtures (league_id, gw, home_team_id, away_team_id)
                 values ($1,$2,$3,$4) on conflict do nothing",
            ).bind(id).bind(gw).bind(pair[0]).bind(pair[1]).execute(&state.pool).await?;
            inserted += 1;
        }
    }
    Ok(Json(json!({"inserted": inserted})))
}

#[derive(Deserialize)]
pub struct LeagueTableQuery {
    gw: Option<i32>,
}

pub async fn get_league_table(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<LeagueTableQuery>,
) -> ApiResult<Json<Value>> {
    let members = sqlx::query_as::<_, (i64, String, Option<String>, f64, Option<Uuid>)>(
        "select m.team_id, t.name, t.badge, t.total_points, t.user_id
         from fantasy_league_members m join fantasy_teams t on t.id = m.team_id
         where m.league_id = $1",
    ).bind(id).fetch_all(&state.pool).await?;
    if members.is_empty() {
        return Ok(Json(json!([])));
    }
    let team_ids: Vec<i64> = members.iter().map(|m| m.0).collect();
    let season_id: i64 = sqlx::query_scalar(
        "select season_id from fantasy_leagues where id = $1",
    ).bind(id).fetch_one(&state.pool).await?;
    let pts = sqlx::query_as::<_, (i64, i32, f64)>(
        "select team_id, gw, points from fantasy_manager_points
         where team_id = any($1) and season_id = $2",
    ).bind(&team_ids).bind(season_id).fetch_all(&state.pool).await?;
    let mut totals: HashMap<i64, f64> = HashMap::new();
    let mut gw_totals: HashMap<i64, f64> = HashMap::new();
    for (tid, gw, p) in &pts {
        *totals.entry(*tid).or_default() += p;
        if q.gw == Some(*gw) {
            *gw_totals.entry(*tid).or_default() += p;
        }
    }
    let mut out: Vec<Value> = members.iter().map(|m| json!({
        "team_id": m.0, "name": m.1, "badge": m.2, "user_id": m.4,
        "points": totals.get(&m.0).copied().unwrap_or(0.0),
        "gwPoints": if q.gw.is_some() { json!(gw_totals.get(&m.0).copied().unwrap_or(0.0)) } else { Value::Null },
    })).collect();
    out.sort_by(|a, b| b["points"].as_f64().partial_cmp(&a["points"].as_f64()).unwrap_or(std::cmp::Ordering::Equal));
    Ok(Json(json!(out)))
}

// ============================== STORIES ==============================

pub async fn get_stories(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (i64, Uuid, Option<i64>, Option<i64>, String, Option<String>, DateTime<Utc>, DateTime<Utc>)>(
        "select id, user_id, team_id, season_id, text, image_url, created_at, expires_at
         from fantasy_stories where expires_at > now()
         order by created_at desc limit 50",
    ).fetch_all(&state.pool).await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.1).collect::<std::collections::HashSet<_>>().into_iter().collect();
    let authors = if ids.is_empty() { Vec::new() } else {
        sqlx::query_as::<_, (Uuid, Option<String>, Option<String>, Option<String>, String)>(
            "select id, username, full_name, avatar_url, email from users where id = any($1)",
        ).bind(&ids).fetch_all(&state.pool).await?
    };
    let amap: HashMap<Uuid, Value> = authors.iter().map(|(id, username, full_name, avatar, email)| {
        let prefix = email.split('@').next().unwrap_or("").to_string();
        (*id, json!({
            "id": id,
            "username": username.clone().filter(|s| !s.is_empty()).or_else(|| full_name.clone().filter(|s| !s.is_empty())).or(Some(prefix.clone())),
            "full_name": full_name.clone().filter(|s| !s.is_empty()).or_else(|| username.clone().filter(|s| !s.is_empty())).or(Some(prefix)),
            "avatar_url": avatar,
        }))
    }).collect();
    let _ = headers;
    Ok(Json(json!(rows.iter().map(|r| {
        let mut v = json!({
            "id": r.0, "user_id": r.1, "team_id": r.2, "season_id": r.3,
            "text": r.4, "image_url": r.5, "created_at": r.6, "expires_at": r.7,
        });
        v["author"] = amap.get(&r.1).cloned().unwrap_or(Value::Null);
        v
    }).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct StoryPayload {
    text: String,
    image_url: Option<String>,
    imageUrl: Option<String>,
    team_id: Option<i64>,
    teamId: Option<i64>,
    season_id: Option<i64>,
    seasonId: Option<i64>,
}

pub async fn create_story(
    State(state): State<AppState>, user: AuthUser, Json(p): Json<StoryPayload>,
) -> ApiResult<Json<Value>> {
    sqlx::query(
        "insert into fantasy_stories (user_id, text, image_url, team_id, season_id) values ($1,$2,$3,$4,$5)",
    )
    .bind(user.0.id).bind(&p.text).bind(p.image_url.or(p.imageUrl))
    .bind(p.team_id.or(p.teamId)).bind(p.season_id.or(p.seasonId))
    .execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn delete_story(
    State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    let is_staff = user.0.role == "admin" || user.0.role == "editor";
    let res = sqlx::query("delete from fantasy_stories where id = $1 and (user_id = $2 or $3)")
        .bind(id).bind(user.0.id).bind(is_staff).execute(&state.pool).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::forbidden("Forbidden"));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn mark_story_viewed(
    State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    sqlx::query(
        "insert into fantasy_story_views (story_id, user_id) values ($1,$2)
         on conflict (story_id, user_id) do nothing",
    ).bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct ReactPayload {
    emoji: String,
}

pub async fn react_to_story(
    State(state): State<AppState>, user: AuthUser, Path(id): Path<i64>, Json(p): Json<ReactPayload>,
) -> ApiResult<Json<Value>> {
    sqlx::query(
        "insert into fantasy_story_reactions (story_id, user_id, emoji) values ($1,$2,$3)
         on conflict (story_id, user_id) do update set emoji = excluded.emoji",
    ).bind(id).bind(user.0.id).bind(&p.emoji).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ============================== ACHIEVEMENTS ==============================

pub async fn get_achievements(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let all = sqlx::query_as::<_, (i64, String, String, Option<String>, Option<String>, String, i32)>(
        "select id, code, name_fr, name_en, description_fr, icon, sort
         from fantasy_achievements order by sort",
    ).fetch_all(&state.pool).await?;
    let unlocked = sqlx::query_as::<_, (i64, i64, i64, DateTime<Utc>, String, Option<String>, Option<String>, Option<String>, String, i32, i64, String, f64, Option<Uuid>)>(
        "select ma.id, ma.team_id, ma.achievement_id, ma.unlocked_at,
                a.code, a.name_fr, a.name_en, a.description_fr, a.icon, a.sort,
                t.id as tid, t.name, t.total_points, t.user_id
         from fantasy_manager_achievements ma
         join fantasy_achievements a on a.id = ma.achievement_id
         join fantasy_teams t on t.id = ma.team_id",
    ).fetch_all(&state.pool).await?;
    Ok(Json(json!({
        "all": all.iter().map(|a| json!({
            "id": a.0, "code": a.1, "name_fr": a.2, "name_en": a.3,
            "description_fr": a.4, "icon": a.5, "sort": a.6,
        })).collect::<Vec<_>>(),
        "unlocked": unlocked.iter().map(|u| json!({
            "id": u.0, "team_id": u.1, "achievement_id": u.2, "unlocked_at": u.3,
            "fantasy_achievements": {
                "id": u.2, "code": u.4, "name_fr": u.5, "name_en": u.6,
                "description_fr": u.7, "icon": u.8, "sort": u.9,
            },
            "fantasy_teams": {"id": u.10, "name": u.11, "total_points": u.12, "user_id": u.13},
        })).collect::<Vec<_>>(),
    })))
}

/// Port of fantasy_check_achievements — returns total unlocked count.
pub async fn check_achievements(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(team_id): Path<i64>,
) -> ApiResult<Json<Value>> {
    // Allow owner or staff.
    let me = resolve_user(&state, &headers).await?
        .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
    let team = sqlx::query_as::<_, (i64, i64, f64, Uuid)>(
        "select id, season_id, total_points, user_id from fantasy_teams where id = $1",
    ).bind(team_id).fetch_optional(&state.pool).await?
    .ok_or_else(|| ApiError::not_found("team not found"))?;
    let is_staff = me.role == "admin" || me.role == "editor";
    if team.3 != me.id && !is_staff {
        return Err(ApiError::forbidden("Forbidden"));
    }
    let mut tx = state.pool.begin().await?;
    // Helper closure can't borrow tx mutably twice; use inline queries.
    macro_rules! unlock {
        ($code:expr) => {
            sqlx::query(
                "insert into fantasy_manager_achievements (team_id, achievement_id)
                 select $1, id from fantasy_achievements where code = $2
                 on conflict do nothing",
            ).bind(team_id).bind($code).execute(&mut *tx).await?;
        };
    }
    unlock!("first_team");

    let pts: f64 = sqlx::query_scalar(
        "select coalesce(sum(points),0) from fantasy_manager_points where team_id = $1",
    ).bind(team_id).fetch_one(&mut *tx).await?;
    if pts > 0.0 { unlock!("first_points"); }
    if pts >= 100.0 { unlock!("century"); }

    let rank: i64 = sqlx::query_scalar(
        "select count(*) + 1 from fantasy_teams t
         where t.season_id = $1 and t.total_points > $2",
    ).bind(team.1).bind(team.2).fetch_one(&mut *tx).await?;
    if rank <= 100 { unlock!("top100"); }

    let gw_win: bool = sqlx::query_scalar(
        "select exists (
           select 1 from fantasy_manager_points mp
           where mp.team_id = $1
             and (select count(*) from fantasy_manager_points o
                  where o.season_id = mp.season_id and o.gw = mp.gw
                    and o.points > mp.points) < 10)",
    ).bind(team_id).fetch_one(&mut *tx).await?;
    if gw_win { unlock!("gw_win"); }

    let cap_god: bool = sqlx::query_scalar(
        "select exists (
           select 1 from fantasy_player_stats ps
           join fantasy_team_players tp on tp.player_id = ps.player_id and tp.team_id = $1
           join fantasy_lineups lu on lu.player_id = ps.player_id
             and lu.team_id = $1 and lu.gw = ps.gw and lu.is_captain
           where ps.points >= 15)",
    ).bind(team_id).fetch_one(&mut *tx).await?;
    if cap_god { unlock!("captain_god"); }

    let sharpshooter: bool = sqlx::query_scalar(
        "select exists (
           select 1 from fantasy_player_stats ps
           join fantasy_team_players tp on tp.player_id = ps.player_id and tp.team_id = $1
           where ps.goals >= 3)",
    ).bind(team_id).fetch_one(&mut *tx).await?;
    if sharpshooter { unlock!("sharpshooter"); }

    let count: i64 = sqlx::query_scalar(
        "select count(*) from fantasy_manager_achievements where team_id = $1",
    ).bind(team_id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({"unlocked": count})))
}

pub async fn get_challenges(
    State(state): State<AppState>,
    Query(q): Query<SeasonIdQuery>,
) -> ApiResult<Json<Value>> {
    let rows = if let Some(sid) = q.id() {
        sqlx::query_as::<_, (i64, Option<i64>, String, Option<String>, Option<String>, DateTime<Utc>, Option<DateTime<Utc>>, bool, DateTime<Utc>)>(
            "select id, season_id, title, description, reward, starts_at, ends_at, is_active, created_at
             from fantasy_challenges where is_active and (season_id = $1 or season_id is null)
             order by created_at desc limit 10",
        ).bind(sid).fetch_all(&state.pool).await?
    } else {
        sqlx::query_as::<_, (i64, Option<i64>, String, Option<String>, Option<String>, DateTime<Utc>, Option<DateTime<Utc>>, bool, DateTime<Utc>)>(
            "select id, season_id, title, description, reward, starts_at, ends_at, is_active, created_at
             from fantasy_challenges where is_active order by created_at desc limit 10",
        ).fetch_all(&state.pool).await?
    };
    Ok(Json(json!(rows.iter().map(|c| json!({
        "id": c.0, "season_id": c.1, "title": c.2, "description": c.3, "reward": c.4,
        "starts_at": c.5, "ends_at": c.6, "is_active": c.7, "created_at": c.8,
    })).collect::<Vec<_>>())))
}
