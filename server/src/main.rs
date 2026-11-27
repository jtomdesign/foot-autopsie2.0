mod ai;
mod auth;
mod config;
mod error;
mod fantasy;
mod fantasy_admin;
mod fantasy_scoring;
mod fantasy_sync;
mod football;
mod posts;
mod storage;
mod user_api;

use axum::extract::State;
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{middleware as axum_mw, Router};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use tower_http::cors::{AllowHeaders, CorsLayer};
use tower_http::trace::TraceLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::config::Config;

#[derive(Clone)]
pub struct AppState {
    pub pool: sqlx::PgPool,
    pub storage: storage::Storage,
    pub config: Config,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Load .env from the working directory or any parent (repo root works).
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env().add_directive("info".parse()?))
        .init();

    let config = Config::from_env();
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    tracing::info!("database migrations applied");

    let storage = storage::Storage::from_config(&config)?;
    let state = AppState { pool, storage, config };

    // Background fantasy points sync.
    let sync_state = state.clone();
    tokio::spawn(async move { fantasy_sync::run_loop(sync_state).await });

    let api = Router::new()
        // ---- public site ----
        .route("/api/posts", get(posts::list_published))
        .route("/api/posts/search", get(posts::search_posts))
        .route("/api/posts/{slug}", get(posts::get_by_slug))
        .route("/api/posts/{id}/views", post(posts::increment_view))
        .route("/api/categories", get(posts::list_categories))
        .route("/api/og/{slug}", get(posts::og_post))
        .route("/api/sitemap.xml", get(posts::sitemap))
        .route("/api/files/{key}", get(storage::serve_file))
        .route("/api/page-view", post(user_api::track_page_view))
        .route("/api/contact", post(user_api::submit_contact))
        .route("/api/followers/count", get(user_api::follower_count))
        .route("/api/comments", get(user_api::get_comments).post(user_api::add_comment))
        .route("/api/comments/{id}", patch(user_api::update_comment).delete(user_api::delete_comment))
        .route("/api/comments/{id}/like", post(user_api::toggle_comment_like))
        .route("/api/comments/{id}/report", post(user_api::report_comment))
        .route("/api/comment-likes", get(user_api::get_comment_likes))
        .route("/api/comment-authors", get(user_api::comment_authors))

        // ---- auth ----
        .route("/api/auth/signup", post(user_api::signup))
        .route("/api/auth/login", post(user_api::login))
        .route("/api/auth/logout", post(user_api::logout))
        .route("/api/auth/me", get(user_api::me))
        .route("/api/auth/forgot-password", post(user_api::forgot_password))
        .route("/api/auth/reset-password", post(user_api::reset_password))
        .route("/api/auth/google", get(user_api::google_login))
        .route("/api/auth/google/callback", get(user_api::google_callback))

        // ---- authed user ----
        .route("/api/profile", get(user_api::get_profile).patch(user_api::update_profile))
        .route("/api/favorites", get(user_api::get_favorites).post(user_api::toggle_favorite))
        .route("/api/favorites/{id}", delete(user_api::remove_favorite))
        .route("/api/saved-articles", get(user_api::get_saved_articles).post(user_api::toggle_saved_article))
        .route("/api/saved-articles/{id}", delete(user_api::unsave_article))
        .route("/api/saved-articles/check", get(user_api::is_article_saved))
        .route("/api/notifications", get(user_api::get_notifications))
        .route("/api/notifications/unread-count", get(user_api::unread_count))
        .route("/api/notifications/read-all", post(user_api::mark_all_read))
        .route("/api/notifications/{id}", patch(user_api::mark_notification_read).delete(user_api::delete_notification))
        .route("/api/notify", post(user_api::notify))

        // ---- uploads (staff) ----
        .route("/api/uploads", post(user_api::upload_file))

        // ---- admin site ----
        .route("/api/admin/posts", get(posts::admin_list_posts).post(posts::admin_create_post))
        .route("/api/admin/posts/{id}", get(posts::admin_get_post).patch(posts::admin_update_post).delete(posts::admin_delete_post))
        .route("/api/admin/categories", post(posts::create_category))
        .route("/api/admin/categories/{id}", patch(posts::update_category).delete(posts::delete_category))
        .route("/api/admin/users", get(user_api::admin_list_users))
        .route("/api/admin/users/{id}/role", patch(user_api::admin_set_role))
        .route("/api/admin/broadcast", post(user_api::admin_broadcast))
        .route("/api/admin/top-followed", get(user_api::admin_top_followed))
        .route("/api/admin/comments", get(user_api::admin_all_comments))
        .route("/api/admin/contact-messages", get(user_api::admin_contact_messages).delete(user_api::admin_delete_contact_message))
        .route("/api/admin/contact-messages/{id}", delete(user_api::admin_delete_contact_message))
        .route("/api/admin/analytics", get(user_api::admin_analytics))

        // ---- fantasy (public reads) ----
        .route("/api/fantasy/comps", get(fantasy::list_comps))
        .route("/api/fantasy/seasons/{id}", get(fantasy::get_season))
        .route("/api/fantasy/seasons/{id}/api-info", get(fantasy::season_api_info))
        .route("/api/fantasy/gameweeks", get(fantasy::list_gameweeks))
        .route("/api/fantasy/gameweeks/active", get(fantasy::active_gameweek))
        .route("/api/fantasy/rules", get(fantasy::scoring_rules))
        .route("/api/fantasy/players", get(fantasy::search_players))
        .route("/api/fantasy/leaderboard", get(fantasy::get_leaderboard))
        .route("/api/fantasy/points", get(fantasy::get_my_points))
        .route("/api/fantasy/player-stats", get(fantasy::get_player_gameweek_points))
        .route("/api/fantasy/teams/{id}/squad", get(fantasy::get_team_squad))
        .route("/api/fantasy/leagues", get(fantasy::get_leagues))
        .route("/api/fantasy/leagues/{id}", get(fantasy::get_league_detail))
        .route("/api/fantasy/leagues/{id}/table", get(fantasy::get_league_table))
        .route("/api/fantasy/stories", get(fantasy::get_stories).post(fantasy::create_story))
        .route("/api/fantasy/stories/{id}", delete(fantasy::delete_story))
        .route("/api/fantasy/stories/{id}/view", post(fantasy::mark_story_viewed))
        .route("/api/fantasy/stories/{id}/react", post(fantasy::react_to_story))
        .route("/api/fantasy/achievements", get(fantasy::get_achievements))
        .route("/api/fantasy/challenges", get(fantasy::get_challenges))

        // ---- fantasy (authed) ----
        .route("/api/fantasy/my-team", get(fantasy::get_my_team))
        .route("/api/fantasy/teams", post(fantasy::fantasy_create_team))
        .route("/api/fantasy/teams/{id}/transfer", post(fantasy::fantasy_transfer))
        .route("/api/fantasy/teams/{id}/lineup", post(fantasy::fantasy_set_lineup))
        .route("/api/fantasy/teams/{id}/check-achievements", post(fantasy::check_achievements))
        .route("/api/fantasy/leagues/join", post(fantasy::join_league))
        .route("/api/fantasy/leagues", post(fantasy::create_league))
        .route("/api/fantasy/leagues/{id}/leave", post(fantasy::leave_league))
        .route("/api/fantasy/leagues/{id}/h2h", post(fantasy::generate_h2h))

        // ---- fantasy sync ----
        .route("/api/fantasy/sync", post(fantasy_sync::trigger))
        .route("/api/fantasy/sync/status", get(fantasy_sync::status))

        // ---- fantasy admin ----
        .route("/api/admin/fantasy/overview", get(fantasy_admin::overview))
        .route("/api/admin/fantasy/seasons", post(fantasy_admin::create_season))
        .route("/api/admin/fantasy/seasons/{id}", patch(fantasy_admin::update_season))
        .route("/api/admin/fantasy/gameweeks", post(fantasy_admin::create_gameweek))
        .route("/api/admin/fantasy/gameweeks/{id}", patch(fantasy_admin::update_gameweek))
        .route("/api/admin/fantasy/gameweeks/{id}/fixtures", post(fantasy_admin::load_gw_fixtures))
        .route("/api/admin/fantasy/challenges", get(fantasy_admin::list_challenges_admin).post(fantasy_admin::create_challenge))
        .route("/api/admin/fantasy/challenges/{id}", delete(fantasy_admin::delete_challenge))
        .route("/api/admin/fantasy/leagues", get(fantasy_admin::admin_leagues))
        .route("/api/admin/fantasy/leagues/{id}", delete(fantasy_admin::admin_delete_league))
        .route("/api/admin/fantasy/teams", get(fantasy_admin::admin_teams))
        .route("/api/admin/fantasy/teams/{id}", delete(fantasy_admin::admin_delete_team))
        .route("/api/admin/fantasy/players", get(fantasy_admin::admin_search_players))
        .route("/api/admin/fantasy/players/{id}", patch(fantasy_admin::admin_update_player))
        .route("/api/admin/fantasy/rules", get(fantasy_admin::get_rules).put(fantasy_admin::put_rules))
        .route("/api/admin/fantasy/sync-players", post(fantasy_admin::sync_players))

        // ---- football proxy + AI ----
        .route("/api/football", get(football::proxy_query))
        .route("/api/football/{*path}", get(football::proxy))
        .route("/api/ai-chat", post(ai::chat))

        .with_state(state.clone());

    // CORS for the Vite dev server; cookies need explicit origins.
    let origins: Vec<HeaderValue> = state.config.allowed_origins.iter()
        .filter_map(|o| HeaderValue::from_str(o).ok()).collect();
    let cors = CorsLayer::new()
        .allow_origin(origins)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::PUT, Method::DELETE, Method::OPTIONS])
        .allow_headers(AllowHeaders::mirror_request())
        .allow_credentials(true);

    let port = state.config.port;
    let app = Router::new()
        .merge(api)
        .layer(axum_mw::from_fn_with_state(state.clone(), security_headers))
        .layer(TraceLayer::new_for_http())
        .layer(cors)
        .fallback_service(
            ServeDir::new(&state.config.static_dir)
                .not_found_service(ServeFile::new(format!("{}/index.html", state.config.static_dir))),
        )
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    tracing::info!("listening on :{port}");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn security_headers(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    h.insert("referrer-policy", HeaderValue::from_static("strict-origin-when-cross-origin"));
    res
}
