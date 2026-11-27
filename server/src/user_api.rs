use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::auth::{hash_password, random_token, token_from_headers, user_json, AdminUser, AuthUser, StaffUser};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

fn ua(headers: &HeaderMap) -> Option<String> {
    headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).map(|s| s.chars().take(300).collect())
}

// ============================== AUTH ==============================

#[derive(Deserialize)]
pub struct Credentials {
    email: String,
    password: String,
}

#[derive(Deserialize)]
pub struct SignupPayload {
    name: Option<String>,
    email: String,
    password: String,
}

fn session_cookie(state: &AppState, token: &str, max_age: i64) -> String {
    let secure = if state.config.secure_cookies { "; Secure" } else { "" };
    format!(
        "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        crate::auth::SESSION_COOKIE, token, max_age, secure
    )
}

fn clear_cookie(state: &AppState) -> String {
    let secure = if state.config.secure_cookies { "; Secure" } else { "" };
    format!("{}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{}", crate::auth::SESSION_COOKIE, secure)
}

pub async fn signup(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<SignupPayload>,
) -> ApiResult<Response> {
    let email = p.email.trim().to_lowercase();
    if !email.contains('@') {
        return Err(ApiError::bad_request("Email invalide"));
    }
    if p.password.len() < 6 {
        return Err(ApiError::bad_request("6 caractères minimum"));
    }
    let hash = hash_password(&p.password)?;
    let name = p.name.clone().unwrap_or_else(|| email.split('@').next().unwrap_or("User").to_string());
    let role = if state.config.admin_email.as_deref()
        .map(|a| a.eq_ignore_ascii_case(&email)).unwrap_or(false)
    {
        "admin"
    } else {
        "user"
    };
    let id: Uuid = sqlx::query_scalar(
        "insert into users (email, password_hash, username, full_name, role)
         values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(&email)
    .bind(&hash)
    .bind(email.split('@').next())
    .bind(&name)
    .bind(role)
    .fetch_one(&state.pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.is_unique_violation() =>
            ApiError::conflict("Un compte existe déjà avec cet email"),
        other => ApiError::from(other),
    })?;
    let row = sqlx::query_as::<_, crate::auth::UserRow>(
        "select id, email, username, full_name, avatar_url, role, created_at from users where id = $1",
    )
    .bind(id)
    .fetch_one(&state.pool)
    .await?;
    let (token, max_age) = crate::auth::create_session(&state.pool, id, ua(&headers).as_deref()).await?;
    crate::auth::touch_last_sign_in(&state.pool, id).await;
    let mut res = Json(user_json(&row)).into_response();
    res.headers_mut().append(header::SET_COOKIE, session_cookie(&state, &token, max_age).parse().unwrap());
    Ok(res)
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<Credentials>,
) -> ApiResult<Response> {
    let email = p.email.trim().to_lowercase();
    let row = sqlx::query_as::<_, (Uuid, Option<String>)>(
        "select id, password_hash from users where lower(email) = $1",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::unauthorized("Email ou mot de passe incorrect"))?;
    let Some(hash) = row.1 else {
        return Err(ApiError::unauthorized("Ce compte utilise une connexion externe"));
    };
    if !crate::auth::verify_password(&hash, &p.password) {
        return Err(ApiError::unauthorized("Email ou mot de passe incorrect"));
    }
    // Upgrade legacy bcrypt hashes (imported from Supabase) to argon2.
    if crate::auth::needs_rehash(&hash) {
        if let Ok(new_hash) = hash_password(&p.password) {
            let _ = sqlx::query("update users set password_hash = $1 where id = $2")
                .bind(&new_hash)
                .bind(row.0)
                .execute(&state.pool)
                .await;
        }
    }
    let user = sqlx::query_as::<_, crate::auth::UserRow>(
        "select id, email, username, full_name, avatar_url, role, created_at from users where id = $1",
    )
    .bind(row.0)
    .fetch_one(&state.pool)
    .await?;
    let (token, max_age) = crate::auth::create_session(&state.pool, user.id, ua(&headers).as_deref()).await?;
    crate::auth::touch_last_sign_in(&state.pool, user.id).await;
    let mut res = Json(user_json(&user)).into_response();
    res.headers_mut().append(header::SET_COOKIE, session_cookie(&state, &token, max_age).parse().unwrap());
    Ok(res)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(t) = token_from_headers(&headers) {
        crate::auth::delete_session(&state.pool, &t).await;
    }
    let mut res = Json(json!({"ok": true})).into_response();
    res.headers_mut().append(header::SET_COOKIE, clear_cookie(&state).parse().unwrap());
    Ok(res)
}

pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = crate::auth::resolve_user(&state, &headers).await?
        .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
    Ok(Json(user_json(&user)))
}

#[derive(Deserialize)]
pub struct ForgotPayload {
    email: String,
}

pub async fn forgot_password(
    State(state): State<AppState>,
    Json(p): Json<ForgotPayload>,
) -> ApiResult<Json<Value>> {
    let email = p.email.trim().to_lowercase();
    let row = sqlx::query_as::<_, (Uuid,)>("select id from users where lower(email) = $1")
        .bind(&email)
        .fetch_optional(&state.pool)
        .await?;
    // Always answer ok to avoid account enumeration.
    if let Some((uid,)) = row {
        let token = random_token();
        sqlx::query("insert into password_resets (token, user_id, expires_at) values ($1,$2, now() + interval '1 hour')")
            .bind(&token)
            .bind(uid)
            .execute(&state.pool)
            .await?;
        let link = format!("{}/reinitialiser-mot-de-passe?token={}", state.config.site_url, token);
        send_email(&state, &email, "Réinitialisation de votre mot de passe — Football Autopsie",
            &format!("Bonjour,\n\nCliquez sur ce lien pour choisir un nouveau mot de passe (valable 1 h) :\n{link}\n\nSi vous n'êtes pas à l'origine de cette demande, ignorez cet email.\n\n— Football Autopsie"),
        ).await;
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct ResetPayload {
    token: String,
    password: String,
}

pub async fn reset_password(
    State(state): State<AppState>,
    Json(p): Json<ResetPayload>,
) -> ApiResult<Json<Value>> {
    if p.password.len() < 6 {
        return Err(ApiError::bad_request("6 caractères minimum"));
    }
    let uid: Option<Uuid> = sqlx::query_scalar(
        "update password_resets set used = true
         where token = $1 and not used and expires_at > now()
         returning user_id",
    )
    .bind(&p.token)
    .fetch_optional(&state.pool)
    .await?;
    let uid = uid.ok_or_else(|| ApiError::bad_request("Lien invalide ou expiré"))?;
    let hash = hash_password(&p.password)?;
    sqlx::query("update users set password_hash = $1 where id = $2")
        .bind(&hash)
        .bind(uid)
        .execute(&state.pool)
        .await?;
    sqlx::query("delete from sessions where user_id = $1").bind(uid).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

/// Minimal SMTP send via lettre; logs the message when SMTP_URL is unset.
pub async fn send_email(state: &AppState, to: &str, subject: &str, body: &str) {
    let Some(smtp) = &state.config.smtp_url else {
        tracing::warn!("SMTP not configured — email to {to} subject={subject:?} body:\n{body}");
        return;
    };
    let result = async {
        // Accept smtp://[user:pass@]host[:port] — credentials are optional.
        let raw = smtp.trim().trim_start_matches("smtp://").trim_start_matches("smtps://");
        let (creds, hostport) = match raw.split_once('@') {
            Some((c, h)) => (Some(c), h),
            None => (None, raw),
        };
        let server = if hostport.contains(':') { hostport.to_string() } else { format!("{hostport}:587") };
        let mut builder = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(server);
        if let Some(c) = creds {
            if let Some((u, p)) = c.split_once(':') {
                builder = builder.credentials(lettre::transport::smtp::authentication::Credentials::new(
                    urlencoding::decode(u).map(|d| d.into_owned()).unwrap_or_else(|_| u.to_string()),
                    urlencoding::decode(p).map(|d| d.into_owned()).unwrap_or_else(|_| p.to_string()),
                ));
            }
        }
        let mailer = builder.build();
        use lettre::message::Mailbox;
        use lettre::Message;
        use lettre::AsyncTransport;
        let from: Mailbox = state.config.smtp_from.parse().map_err(|e: lettre::address::AddressError| e.to_string())?;
        let to_mb: Mailbox = to.parse().map_err(|e: lettre::address::AddressError| e.to_string())?;
        let msg = Message::builder()
            .from(from)
            .to(to_mb)
            .subject(subject)
            .body(body.to_string())
            .map_err(|e| e.to_string())?;
        mailer.send(msg).await.map_err(|e| e.to_string())?;
        Ok::<(), String>(())
    }.await;
    if let Err(e) = result {
        tracing::error!("email send failed: {e}");
    }
}

// ============================== GOOGLE OAUTH ==============================

pub async fn google_login(State(state): State<AppState>) -> ApiResult<Response> {
    let (Some(cid), Some(redir)) = (&state.config.google_client_id, &state.config.google_redirect_uri) else {
        return Err(ApiError::bad_request("Google login not configured"));
    };
    let url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=openid%20email%20profile&access_type=online",
        urlencoding::encode(cid),
        urlencoding::encode(redir),
    );
    Ok(axum::response::Redirect::temporary(&url).into_response())
}

#[derive(Deserialize)]
pub struct GoogleCallback {
    code: Option<String>,
    error: Option<String>,
}

pub async fn google_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GoogleCallback>,
) -> ApiResult<Response> {
    let site = state.config.site_url.trim_end_matches('/');
    if q.error.is_some() || q.code.is_none() {
        return Ok(axum::response::Redirect::temporary(&format!("{site}/compte?error=google")).into_response());
    }
    let (Some(cid), Some(csec), Some(redir)) = (
        &state.config.google_client_id,
        &state.config.google_client_secret,
        &state.config.google_redirect_uri,
    ) else {
        return Err(ApiError::bad_request("Google login not configured"));
    };
    let code = q.code.unwrap();
    let client = reqwest::Client::new();
    let token_res = client
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", cid.as_str()),
            ("client_secret", csec.as_str()),
            ("redirect_uri", redir.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await?;
    let token_json: Value = token_res.json().await?;
    let access = token_json["access_token"].as_str().ok_or_else(|| ApiError::internal("google token"))?;
    let info: Value = client
        .get("https://www.googleapis.com/oauth2/v3/userinfo")
        .bearer_auth(access)
        .send()
        .await?
        .json()
        .await?;
    let email = info["email"].as_str().unwrap_or("").to_lowercase();
    if email.is_empty() {
        return Err(ApiError::internal("google email missing"));
    }
    let name = info["name"].as_str().map(|s| s.to_string());
    let avatar = info["picture"].as_str().map(|s| s.to_string());
    let username = email.split('@').next().map(|s| s.to_string());

    // Upsert user (Google accounts have no password).
    let id: Uuid = sqlx::query_scalar(
        "insert into users (email, password_hash, username, full_name, avatar_url)
         values ($1, null, $2, $3, $4)
         on conflict (email) do update set
           full_name = coalesce(excluded.full_name, users.full_name),
           avatar_url = coalesce(excluded.avatar_url, users.avatar_url),
           username = coalesce(users.username, excluded.username)
         returning id",
    )
    .bind(&email)
    .bind(&username)
    .bind(&name)
    .bind(&avatar)
    .fetch_one(&state.pool)
    .await?;
    let (token, max_age) = crate::auth::create_session(&state.pool, id, ua(&headers).as_deref()).await?;
    crate::auth::touch_last_sign_in(&state.pool, id).await;
    let mut res = axum::response::Redirect::temporary(&format!("{site}/?auth=ok")).into_response();
    res.headers_mut().append(header::SET_COOKIE, session_cookie(&state, &token, max_age).parse().unwrap());
    Ok(res)
}

// ============================== PROFILE ==============================

pub async fn get_profile(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, (Option<String>, Option<String>, Option<String>, String)>(
        "select username, full_name, avatar_url, role from users where id = $1",
    )
    .bind(user.0.id)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({
        "id": user.0.id,
        "username": row.0,
        "full_name": row.1,
        "avatar_url": row.2,
        "role": row.3,
    })))
}

#[derive(Deserialize)]
pub struct ProfilePatch {
    username: Option<String>,
    full_name: Option<String>,
    fullName: Option<String>,
    avatar_url: Option<String>,
    avatarUrl: Option<String>,
}

pub async fn update_profile(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<ProfilePatch>,
) -> ApiResult<Json<Value>> {
    let full_name = p.full_name.or(p.fullName);
    let avatar = p.avatar_url.or(p.avatarUrl);
    sqlx::query(
        "update users set
           username = coalesce($2, username),
           full_name = coalesce($3, full_name),
           avatar_url = coalesce($4, avatar_url)
         where id = $1",
    )
    .bind(user.0.id)
    .bind(&p.username)
    .bind(&full_name)
    .bind(&avatar)
    .execute(&state.pool)
    .await?;
    get_profile(State(state), user).await
}

// ============================== FAVORITES ==============================

#[derive(Deserialize)]
pub struct FavoritePayload {
    entity_type: Option<String>,
    entityType: Option<String>,
    entity_id: Option<String>,
    entityId: Option<serde_json::Value>,
    entity_name: Option<String>,
    entityName: Option<String>,
    entity_logo: Option<String>,
    entityLogo: Option<String>,
}

impl FavoritePayload {
    fn ty(&self) -> Option<String> { self.entity_type.clone().or_else(|| self.entityType.clone()) }
    fn id(&self) -> Option<String> {
        self.entity_id.clone().or_else(|| self.entityId.as_ref().map(|v| match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        }))
    }
    fn name(&self) -> Option<String> { self.entity_name.clone().or_else(|| self.entityName.clone()) }
    fn logo(&self) -> Option<String> { self.entity_logo.clone().or_else(|| self.entityLogo.clone()) }
}

#[derive(Deserialize)]
pub struct TypeQuery {
    #[serde(rename = "type")]
    ty: Option<String>,
}

pub async fn get_favorites(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<TypeQuery>,
) -> ApiResult<Json<Value>> {
    let rows = if let Some(t) = q.ty {
        sqlx::query_as::<_, FavoriteRow>(
            "select id, user_id, entity_type, entity_id, entity_name, entity_logo, created_at
             from user_favorites where user_id = $1 and entity_type = $2 order by created_at desc",
        )
        .bind(user.0.id).bind(t).fetch_all(&state.pool).await?
    } else {
        sqlx::query_as::<_, FavoriteRow>(
            "select id, user_id, entity_type, entity_id, entity_name, entity_logo, created_at
             from user_favorites where user_id = $1 order by created_at desc",
        )
        .bind(user.0.id).fetch_all(&state.pool).await?
    };
    Ok(Json(json!(rows.iter().map(fav_json).collect::<Vec<_>>())))
}

#[derive(FromRow)]
struct FavoriteRow {
    id: Uuid, user_id: Uuid, entity_type: String, entity_id: String,
    entity_name: Option<String>, entity_logo: Option<String>,
    created_at: chrono::DateTime<Utc>,
}

fn fav_json(r: &FavoriteRow) -> Value {
    json!({
        "id": r.id, "user_id": r.user_id, "entity_type": r.entity_type,
        "entity_id": r.entity_id, "entity_name": r.entity_name,
        "entity_logo": r.entity_logo, "created_at": r.created_at,
    })
}

pub async fn toggle_favorite(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<FavoritePayload>,
) -> ApiResult<Json<Value>> {
    let (Some(ty), Some(eid)) = (p.ty(), p.id()) else {
        return Err(ApiError::bad_request("entityType et entityId requis"));
    };
    if !["team", "player", "competition", "match"].contains(&ty.as_str()) {
        return Err(ApiError::bad_request("type invalide"));
    }
    let existing: Option<(Uuid,)> = sqlx::query_as(
        "select id from user_favorites where user_id=$1 and entity_type=$2 and entity_id=$3",
    )
    .bind(user.0.id).bind(&ty).bind(&eid)
    .fetch_optional(&state.pool).await?;
    if let Some((id,)) = existing {
        sqlx::query("delete from user_favorites where id = $1").bind(id).execute(&state.pool).await?;
        return Ok(Json(json!({"favorited": false})));
    }
    sqlx::query(
        "insert into user_favorites (user_id, entity_type, entity_id, entity_name, entity_logo)
         values ($1,$2,$3,$4,$5)",
    )
    .bind(user.0.id).bind(&ty).bind(&eid).bind(p.name()).bind(p.logo())
    .execute(&state.pool).await?;
    Ok(Json(json!({"favorited": true})))
}

pub async fn remove_favorite(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from user_favorites where id = $1 and user_id = $2")
        .bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct FollowersQuery {
    #[serde(rename = "type")]
    ty: Option<String>,
    id: Option<String>,
}

/// Public follower count — matches count_entity_followers RPC.
pub async fn follower_count(
    State(state): State<AppState>,
    Query(q): Query<FollowersQuery>,
) -> ApiResult<Json<Value>> {
    let (Some(ty), Some(id)) = (q.ty, q.id) else {
        return Ok(Json(json!({"count": 0})));
    };
    let count: i64 = sqlx::query_scalar(
        "select count(*) from user_favorites where entity_type = $1 and entity_id = $2",
    )
    .bind(&ty).bind(&id).fetch_one(&state.pool).await?;
    Ok(Json(json!({"count": count})))
}

// ============================== SAVED ARTICLES ==============================

pub async fn get_saved_articles(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (Uuid, Uuid, chrono::DateTime<Utc>)>(
        "select id, post_id, created_at from saved_articles where user_id = $1 order by created_at desc",
    )
    .bind(user.0.id).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|(id, pid, c)| json!({
        "id": id, "post_id": pid, "created_at": c
    })).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct SavedPayload {
    post_id: Option<Uuid>,
    postId: Option<Uuid>,
}

pub async fn toggle_saved_article(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<SavedPayload>,
) -> ApiResult<Json<Value>> {
    let post_id = p.post_id.or(p.postId).ok_or_else(|| ApiError::bad_request("post_id requis"))?;
    let existing: Option<(Uuid,)> = sqlx::query_as(
        "select id from saved_articles where user_id=$1 and post_id=$2",
    )
    .bind(user.0.id).bind(post_id).fetch_optional(&state.pool).await?;
    if let Some((id,)) = existing {
        sqlx::query("delete from saved_articles where id = $1").bind(id).execute(&state.pool).await?;
        return Ok(Json(json!({"saved": false})));
    }
    sqlx::query("insert into saved_articles (user_id, post_id) values ($1,$2)")
        .bind(user.0.id).bind(post_id).execute(&state.pool).await?;
    Ok(Json(json!({"saved": true})))
}

pub async fn is_article_saved(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let post_id = q.get("post_id").and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| ApiError::bad_request("post_id requis"))?;
    let exists: bool = sqlx::query_scalar(
        "select exists(select 1 from saved_articles where user_id=$1 and post_id=$2)",
    )
    .bind(user.0.id).bind(post_id).fetch_one(&state.pool).await?;
    Ok(Json(json!({"saved": exists})))
}

pub async fn unsave_article(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from saved_articles where id = $1 and user_id = $2")
        .bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ============================== COMMENTS ==============================

#[derive(Deserialize)]
pub struct CommentsQuery {
    entity: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
    id: Option<String>,
}

fn comment_table(entity: &str) -> &'static str {
    if entity == "match" { "match_comments" } else { "comments" }
}

#[derive(FromRow)]
struct CommentRow {
    id: Uuid,
    user_id: Uuid,
    parent_id: Option<Uuid>,
    content: String,
    status: String,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
    match_id: Option<i64>,
    post_id: Option<Uuid>,
}

fn comment_json(r: &CommentRow) -> Value {
    json!({
        "id": r.id, "user_id": r.user_id, "parent_id": r.parent_id,
        "content": r.content, "status": r.status,
        "created_at": r.created_at, "updated_at": r.updated_at,
        "match_id": r.match_id, "post_id": r.post_id,
    })
}

const COMMENT_COLS: &str = "id, user_id, parent_id, content, status, created_at, updated_at";

pub async fn get_comments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CommentsQuery>,
) -> ApiResult<Json<Value>> {
    let entity = q.entity.or(q.ty).unwrap_or_else(|| "post".into());
    let entity_id = q.id.ok_or_else(|| ApiError::bad_request("id requis"))?;
    let me = crate::auth::resolve_user(&state, &headers).await.ok().flatten();
    let is_staff = me.as_ref().map(|u| u.role == "admin" || u.role == "editor").unwrap_or(false);

    let rows = if entity == "match" {
        let mid: i64 = entity_id.parse().map_err(|_| ApiError::bad_request("match id invalide"))?;
        sqlx::query_as::<_, CommentRow>(&format!(
            "select {COMMENT_COLS}, null::uuid as post_id, match_id from match_comments
             where match_id = $1 and (status = 'published' or $2) order by created_at"
        ))
        .bind(mid).bind(is_staff).fetch_all(&state.pool).await?
    } else {
        let pid = Uuid::parse_str(&entity_id).map_err(|_| ApiError::bad_request("post id invalide"))?;
        sqlx::query_as::<_, CommentRow>(&format!(
            "select {COMMENT_COLS}, post_id, null::bigint as match_id from comments
             where post_id = $1 and (status = 'published' or $2) order by created_at"
        ))
        .bind(pid).bind(is_staff).fetch_all(&state.pool).await?
    };
    Ok(Json(json!(rows.iter().map(comment_json).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct CommentPayload {
    entity_type: Option<String>,
    entityType: Option<String>,
    entity_id: Option<serde_json::Value>,
    entityId: Option<serde_json::Value>,
    post_id: Option<Uuid>,
    postId: Option<Uuid>,
    match_id: Option<i64>,
    matchId: Option<i64>,
    content: String,
    parent_id: Option<Uuid>,
    parentId: Option<Uuid>,
}

pub async fn add_comment(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<CommentPayload>,
) -> ApiResult<Json<Value>> {
    let content = p.content.trim().to_string();
    if content.is_empty() || content.chars().count() > 2000 {
        return Err(ApiError::bad_request("commentaire invalide"));
    }
    let entity = p.entity_type.or(p.entityType).unwrap_or_else(|| "post".into());
    let parent = p.parent_id.or(p.parentId);

    let row = if entity == "match" {
        let mid = p.match_id.or(p.matchId)
            .or_else(|| p.entity_id.as_ref().and_then(|v| v.as_i64()).or_else(|| p.entityId.as_ref().and_then(|v| v.as_i64())))
            .or_else(|| p.entity_id.as_ref().and_then(|v| v.as_str()).and_then(|s| s.parse().ok()))
            .ok_or_else(|| ApiError::bad_request("match_id requis"))?;
        sqlx::query_as::<_, CommentRow>(&format!(
            "insert into match_comments (match_id, user_id, parent_id, content)
             values ($1,$2,$3,$4) returning {COMMENT_COLS}, match_id, null::uuid as post_id"
        ))
        .bind(mid).bind(user.0.id).bind(parent).bind(&content)
        .fetch_one(&state.pool).await?
    } else {
        let pid = p.post_id.or(p.postId)
            .or_else(|| p.entity_id.as_ref().and_then(|v| v.as_str()).and_then(|s| Uuid::parse_str(s).ok()))
            .or_else(|| p.entityId.as_ref().and_then(|v| v.as_str()).and_then(|s| Uuid::parse_str(s).ok()))
            .ok_or_else(|| ApiError::bad_request("post_id requis"))?;
        sqlx::query_as::<_, CommentRow>(&format!(
            "insert into comments (post_id, user_id, parent_id, content)
             values ($1,$2,$3,$4) returning {COMMENT_COLS}, post_id, null::bigint as match_id"
        ))
        .bind(pid).bind(user.0.id).bind(parent).bind(&content)
        .fetch_one(&state.pool).await?
    };
    Ok(Json(comment_json(&row)))
}

#[derive(Deserialize)]
pub struct CommentPatch {
    content: Option<String>,
    status: Option<String>,
    entity: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
}

pub async fn update_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(q): Query<CommentsQuery>,
    Json(p): Json<CommentPatch>,
) -> ApiResult<Json<Value>> {
    let entity = q.entity.or(q.ty).or(p.entity).or(p.ty).unwrap_or_else(|| "post".into());
    let me = crate::auth::resolve_user(&state, &headers).await?
        .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
    let is_staff = me.role == "admin" || me.role == "editor";
    let table = comment_table(&entity);

    if let Some(status) = &p.status {
        if !is_staff {
            return Err(ApiError::forbidden("Forbidden"));
        }
        if !["published", "hidden", "deleted"].contains(&status.as_str()) {
            return Err(ApiError::bad_request("status invalide"));
        }
        sqlx::query(&format!("update {table} set status = $2 where id = $1"))
            .bind(id).bind(status).execute(&state.pool).await?;
        return Ok(Json(json!({"ok": true})));
    }
    let content = p.content.ok_or_else(|| ApiError::bad_request("content requis"))?;
    let content = content.trim().to_string();
    if content.is_empty() || content.chars().count() > 2000 {
        return Err(ApiError::bad_request("commentaire invalide"));
    }
    let res = sqlx::query(&format!(
        "update {table} set content = $2, updated_at = now() where id = $1 and (user_id = $3 or $4)"
    ))
    .bind(id).bind(&content).bind(me.id).bind(is_staff)
    .execute(&state.pool).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::forbidden("Forbidden"));
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn delete_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Query(q): Query<CommentsQuery>,
) -> ApiResult<Json<Value>> {
    let entity = q.entity.or(q.ty).unwrap_or_else(|| "post".into());
    let me = crate::auth::resolve_user(&state, &headers).await?
        .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
    let is_staff = me.role == "admin" || me.role == "editor";
    let table = comment_table(&entity);
    let res = sqlx::query(&format!(
        "delete from {table} where id = $1 and (user_id = $2 or $3)"
    ))
    .bind(id).bind(me.id).bind(is_staff)
    .execute(&state.pool).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::forbidden("Forbidden"));
    }
    Ok(Json(json!({"ok": true})))
}

// ---------- Comment likes ----------

#[derive(Deserialize)]
pub struct IdsQuery {
    ids: Option<String>,
}

pub async fn get_comment_likes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<IdsQuery>,
) -> ApiResult<Json<Value>> {
    let Some(ids_str) = &q.ids else { return Ok(Json(json!({"counts": {}, "mine": {}}))) };
    let ids: Vec<Uuid> = ids_str.split(',').filter_map(|s| Uuid::parse_str(s.trim()).ok()).collect();
    if ids.is_empty() {
        return Ok(Json(json!({"counts": {}, "mine": {}})));
    }
    let me = crate::auth::resolve_user(&state, &headers).await.ok().flatten();
    let rows = sqlx::query_as::<_, (Uuid, Uuid)>(
        "select comment_id, user_id from comment_likes where comment_id = any($1)",
    )
    .bind(&ids).fetch_all(&state.pool).await?;
    let mut counts = serde_json::Map::new();
    let mut mine = serde_json::Map::new();
    for (cid, uid) in rows {
        let key = cid.to_string();
        let c = counts.entry(key.clone()).or_insert(json!(0));
        *c = json!(c.as_i64().unwrap_or(0) + 1);
        if Some(uid) == me.as_ref().map(|u| u.id) {
            mine.insert(key, json!(true));
        }
    }
    Ok(Json(json!({"counts": counts, "mine": mine})))
}

pub async fn toggle_comment_like(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    let existing: Option<(Uuid,)> = sqlx::query_as(
        "select id from comment_likes where comment_id=$1 and user_id=$2",
    )
    .bind(id).bind(user.0.id).fetch_optional(&state.pool).await?;
    if let Some((lid,)) = existing {
        sqlx::query("delete from comment_likes where id = $1").bind(lid).execute(&state.pool).await?;
        return Ok(Json(json!({"liked": false})));
    }
    sqlx::query("insert into comment_likes (comment_id, user_id) values ($1,$2)")
        .bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"liked": true})))
}

#[derive(Deserialize)]
pub struct ReportPayload {
    reason: Option<String>,
}

pub async fn report_comment(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(p): Json<ReportPayload>,
) -> ApiResult<Json<Value>> {
    let reason = p.reason.unwrap_or_else(|| "signalement".into());
    sqlx::query(
        "insert into comment_reports (comment_id, reporter_id, reason) values ($1,$2,$3)
         on conflict (comment_id, reporter_id) do nothing",
    )
    .bind(id).bind(user.0.id).bind(&reason).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ---------- Comment authors (public display fields) ----------

#[derive(Deserialize)]
pub struct AuthorsQuery {
    ids: Option<String>,
}

pub async fn comment_authors(
    State(state): State<AppState>,
    Query(q): Query<AuthorsQuery>,
) -> ApiResult<Json<Value>> {
    let Some(ids_str) = &q.ids else { return Ok(Json(json!([]))) };
    let ids: Vec<Uuid> = ids_str.split(',').filter_map(|s| Uuid::parse_str(s.trim()).ok()).collect();
    if ids.is_empty() {
        return Ok(Json(json!([])));
    }
    let rows = sqlx::query_as::<_, (Uuid, Option<String>, Option<String>, Option<String>, String)>(
        "select u.id, u.username, u.full_name, u.avatar_url, u.email from users u where u.id = any($1)",
    )
    .bind(&ids).fetch_all(&state.pool).await?;
    let out: Vec<Value> = rows.iter().map(|(id, username, full_name, avatar, email)| {
        let email_prefix = email.split('@').next().unwrap_or("");
        let uname = username.clone().filter(|s| !s.is_empty())
            .or_else(|| full_name.clone().filter(|s| !s.is_empty()))
            .or_else(|| Some(email_prefix.to_string()).filter(|s| !s.is_empty()));
        let fname = full_name.clone().filter(|s| !s.is_empty())
            .or_else(|| username.clone().filter(|s| !s.is_empty()))
            .or_else(|| Some(email_prefix.to_string()).filter(|s| !s.is_empty()));
        json!({"id": id, "username": uname, "full_name": fname, "avatar_url": avatar})
    }).collect();
    Ok(Json(json!(out)))
}

// ============================== NOTIFICATIONS ==============================

pub async fn get_notifications(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (Uuid, String, String, Option<String>, Option<String>, bool, chrono::DateTime<Utc>)>(
        "select id, type, title, message, target_url, is_read, created_at
         from notifications where user_id = $1 order by created_at desc limit 100",
    )
    .bind(user.0.id).fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|(id, t, title, msg, url, read, c)| json!({
        "id": id, "type": t, "title": title, "message": msg,
        "target_url": url, "is_read": read, "created_at": c
    })).collect::<Vec<_>>())))
}

pub async fn unread_count(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    let count: i64 = sqlx::query_scalar(
        "select count(*) from notifications where user_id = $1 and is_read = false",
    )
    .bind(user.0.id).fetch_one(&state.pool).await?;
    Ok(Json(json!({"count": count})))
}

pub async fn mark_notification_read(
    State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("update notifications set is_read = true where id = $1 and user_id = $2")
        .bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn mark_all_read(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<Value>> {
    sqlx::query("update notifications set is_read = true where user_id = $1 and is_read = false")
        .bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn delete_notification(
    State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from notifications where id = $1 and user_id = $2")
        .bind(id).bind(user.0.id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct NotifyPayload {
    user_id: Option<Uuid>,
    userId: Option<Uuid>,
    #[serde(rename = "type")]
    ty: Option<String>,
    r#type: Option<String>,
    title: String,
    message: Option<String>,
    target_url: Option<String>,
    targetUrl: Option<String>,
}

/// Internal notify helper — respects notification_preferences.
pub async fn notify_user(
    state: &AppState,
    user_id: Uuid,
    ty: &str,
    title: &str,
    message: Option<&str>,
    target_url: Option<&str>,
) {
    let disabled: bool = sqlx::query_scalar(
        "select exists(select 1 from notification_preferences
          where user_id = $1 and notification_type = $2 and enabled = false)",
    )
    .bind(user_id).bind(ty).fetch_one(&state.pool).await.unwrap_or(false);
    if disabled { return; }
    let _ = sqlx::query(
        "insert into notifications (user_id, type, title, message, target_url) values ($1,$2,$3,$4,$5)",
    )
    .bind(user_id).bind(ty).bind(title).bind(message).bind(target_url)
    .execute(&state.pool).await;
}

pub async fn notify(
    State(state): State<AppState>,
    user: AuthUser,
    Json(p): Json<NotifyPayload>,
) -> ApiResult<Json<Value>> {
    // Only allow notifying yourself or staff broadcasting to others.
    let target = p.user_id.or(p.userId).unwrap_or(user.0.id);
    if target != user.0.id && !(user.0.role == "admin" || user.0.role == "editor") {
        return Err(ApiError::forbidden("Forbidden"));
    }
    let ty = p.ty.or(p.r#type).unwrap_or_else(|| "announcement".into());
    notify_user(&state, target, &ty, &p.title, p.message.as_deref(), p.target_url.as_deref().or(p.targetUrl.as_deref())).await;
    Ok(Json(json!({"ok": true})))
}

// ============================== CONTACT ==============================

#[derive(Deserialize)]
pub struct ContactPayload {
    name: String,
    email: String,
    subject: Option<String>,
    message: String,
}

pub async fn submit_contact(
    State(state): State<AppState>,
    Json(p): Json<ContactPayload>,
) -> ApiResult<Json<Value>> {
    if p.name.trim().is_empty() || p.email.trim().is_empty() || p.message.trim().is_empty() {
        return Err(ApiError::bad_request("champs requis"));
    }
    sqlx::query(
        "insert into contact_messages (name, email, subject, message) values ($1,$2,$3,$4)",
    )
    .bind(p.name.trim()).bind(p.email.trim())
    .bind(p.subject.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(p.message.trim())
    .execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}

// ============================== ANALYTICS ==============================

#[derive(Deserialize)]
pub struct PageViewPayload {
    path: String,
    referrer: Option<String>,
    session_id: Option<Uuid>,
    sessionId: Option<Uuid>,
    user_agent: Option<String>,
    userAgent: Option<String>,
}

pub async fn track_page_view(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(p): Json<PageViewPayload>,
) -> ApiResult<Json<Value>> {
    if p.path.is_empty() || p.path.len() > 500 {
        return Ok(Json(json!({"ok": true})));
    }
    let _ = sqlx::query(
        "insert into page_views (path, referrer, session_id, user_agent) values ($1,$2,$3,$4)",
    )
    .bind(&p.path)
    .bind(p.referrer.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(p.session_id.or(p.sessionId))
    .bind(p.user_agent.or(p.userAgent).or_else(|| ua(&headers)))
    .execute(&state.pool).await;
    Ok(Json(json!({"ok": true})))
}

const BOT_FILTER: &str = "coalesce(user_agent, '') !~* '(bot|crawl|spider|slurp|headless|pingdom|uptime|lighthouse|facebookexternal|crawler)'";

/// Same shape as the old admin_analytics_stats() RPC.
pub async fn admin_analytics(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let stats = sqlx::query_as::<_, (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64)>(
        &format!(
            "select
              count(*) filter (where created_at >= date_trunc('day', now())),
              count(distinct session_id) filter (where created_at >= date_trunc('day', now())),
              count(*) filter (where created_at >= now() - interval '7 days'),
              count(distinct session_id) filter (where created_at >= now() - interval '7 days'),
              count(*) filter (where created_at >= now() - interval '28 days'),
              count(distinct session_id) filter (where created_at >= now() - interval '28 days'),
              count(*) filter (where created_at >= now() - interval '365 days'),
              count(distinct session_id) filter (where created_at >= now() - interval '365 days'),
              count(*), count(distinct session_id)
             from page_views where {BOT_FILTER}"
        ),
    )
    .fetch_one(&state.pool).await?;

    let daily = sqlx::query_as::<_, (String, i64, i64)>(
        &format!(
            "select to_char(day, 'YYYY-MM-DD'), count(p.id), count(distinct p.session_id)
             from generate_series((now() - interval '27 days')::date, now()::date, interval '1 day') as day
             left join page_views p on p.created_at::date = day::date and {BOT_FILTER}
             group by day order by day"
        ),
    )
    .fetch_all(&state.pool).await?;

    let top_pages = sqlx::query_as::<_, (String, i64, i64)>(
        &format!(
            "select path, count(*) as views, count(distinct session_id) as visitors
             from page_views where {BOT_FILTER} group by path order by views desc limit 10"
        ),
    )
    .fetch_all(&state.pool).await?;

    let top_refs = sqlx::query_as::<_, (String, i64)>(
        &format!(
            "select coalesce(nullif(referrer, ''), 'Direct') as referrer, count(*) as views
             from page_views where {BOT_FILTER} group by 1 order by views desc limit 8"
        ),
    )
    .fetch_all(&state.pool).await?;

    Ok(Json(json!({
        "today":   {"views": stats.0, "visitors": stats.1},
        "week":    {"views": stats.2, "visitors": stats.3},
        "month":   {"views": stats.4, "visitors": stats.5},
        "year":    {"views": stats.6, "visitors": stats.7},
        "total":   {"views": stats.8, "visitors": stats.9},
        "daily":   daily.iter().map(|(d, v, vi)| json!({"day": d, "views": v, "visitors": vi})).collect::<Vec<_>>(),
        "top_pages": top_pages.iter().map(|(p, v, vi)| json!({"path": p, "views": v, "visitors": vi})).collect::<Vec<_>>(),
        "top_referrers": top_refs.iter().map(|(r, v)| json!({"referrer": r, "views": v})).collect::<Vec<_>>(),
    })))
}

// ============================== UPLOADS ==============================

/// POST /api/uploads — staff image upload (multipart field "file").
pub async fn upload_file(
    State(state): State<AppState>,
    _staff: StaffUser,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    while let Some(field) = multipart.next_field().await.map_err(|e| ApiError::bad_request(e.to_string()))? {
        let filename = field.file_name().unwrap_or("image").replace('/', "");
        let content_type = field.content_type().unwrap_or("application/octet-stream").to_string();
        if !content_type.starts_with("image/") {
            return Err(ApiError::bad_request("seules les images sont acceptées"));
        }
        let data = field.bytes().await.map_err(|e| ApiError::bad_request(e.to_string()))?;
        if data.len() > 10 * 1024 * 1024 {
            return Err(ApiError::bad_request("fichier trop volumineux (max 10 Mo)"));
        }
        let ext = filename.rsplit('.').next().unwrap_or("bin");
        let safe_ext: String = ext.chars().filter(|c| c.is_alphanumeric()).take(5).collect();
        let key = format!("{}-{}-{}.{}",
            chrono::Utc::now().timestamp_millis(),
            &random_token()[..8],
            filename.trim_end_matches(&format!(".{ext}")).chars().take(60).collect::<String>().replace(' ', "-"),
            safe_ext);
        state.storage.put(&key, data.to_vec(), &content_type).await?;
        return Ok(Json(json!({"url": format!("/api/files/{key}"), "key": key})));
    }
    Err(ApiError::bad_request("aucun fichier"))
}

// ============================== ADMIN: users ==============================

pub async fn admin_list_users(State(state): State<AppState>, _admin: AdminUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (Uuid, String, Option<String>, Option<String>, Option<String>, String, chrono::DateTime<Utc>, Option<chrono::DateTime<Utc>>)>(
        "select u.id, u.email, u.username, u.full_name, u.avatar_url, u.role, u.created_at, u.last_sign_in_at
         from users u order by u.created_at desc",
    )
    .fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|(id, email, username, full_name, avatar, role, created, last)| {
        let email_prefix = email.split('@').next().unwrap_or("");
        json!({
            "id": id, "email": email,
            "username": username.clone().filter(|s| !s.is_empty())
                .or_else(|| full_name.clone().filter(|s| !s.is_empty()))
                .or_else(|| Some(email_prefix.to_string())),
            "full_name": full_name.clone().filter(|s| !s.is_empty())
                .or_else(|| username.clone().filter(|s| !s.is_empty()))
                .or_else(|| Some(email_prefix.to_string())),
            "avatar_url": avatar, "role": role,
            "created_at": created, "last_sign_in_at": last,
        })
    }).collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct RolePayload {
    role: String,
}

pub async fn admin_set_role(
    State(state): State<AppState>,
    admin: AdminUser,
    Path(id): Path<Uuid>,
    Json(p): Json<RolePayload>,
) -> ApiResult<Json<Value>> {
    if !["admin", "editor", "user"].contains(&p.role.as_str()) {
        return Err(ApiError::bad_request("Invalid role"));
    }
    if id == admin.0.id {
        return Err(ApiError::bad_request("You cannot change your own role"));
    }
    let res = sqlx::query("update users set role = $1 where id = $2")
        .bind(&p.role).bind(id).execute(&state.pool).await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::not_found("User not found"));
    }
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
pub struct BroadcastPayload {
    title: String,
    message: Option<String>,
    target_url: Option<String>,
    targetUrl: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
}

/// Fan-out notification to every user (admin only) — mirrors admin_broadcast_notification.
pub async fn admin_broadcast(
    State(state): State<AppState>,
    _admin: AdminUser,
    Json(p): Json<BroadcastPayload>,
) -> ApiResult<Json<Value>> {
    let ty = p.ty.unwrap_or_else(|| "announcement".into());
    let target = p.target_url.or(p.targetUrl);
    let res = sqlx::query(
        "insert into notifications (user_id, type, title, message, target_url)
         select u.id, $1, $2, $3, $4 from users u
         where not exists (
           select 1 from notification_preferences np
           where np.user_id = u.id and np.notification_type = $1 and np.enabled = false
         )",
    )
    .bind(&ty).bind(&p.title).bind(&p.message).bind(&target)
    .execute(&state.pool).await?;
    Ok(Json(json!({"count": res.rows_affected() as i64})))
}

/// Most followed teams/players (admin only).
pub async fn admin_top_followed(State(state): State<AppState>, _admin: AdminUser) -> ApiResult<Json<Value>> {
    let teams = sqlx::query_as::<_, (String, Option<String>, Option<String>, i64)>(
        "select entity_id, max(entity_name), max(entity_logo), count(*)
         from user_favorites where entity_type = 'team' group by entity_id
         order by count(*) desc limit 8",
    )
    .fetch_all(&state.pool).await?;
    let players = sqlx::query_as::<_, (String, Option<String>, Option<String>, i64)>(
        "select entity_id, max(entity_name), max(entity_logo), count(*)
         from user_favorites where entity_type = 'player' group by entity_id
         order by count(*) desc limit 8",
    )
    .fetch_all(&state.pool).await?;
    let map = |rows: Vec<(String, Option<String>, Option<String>, i64)>| -> Vec<Value> {
        rows.iter().map(|(id, name, logo, c)| json!({
            "entity_id": id, "name": name, "logo": logo, "followers": c
        })).collect()
    };
    Ok(Json(json!({"teams": map(teams), "players": map(players)})))
}

/// All comments for moderation (post + match), newest first.
pub async fn admin_all_comments(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let posts = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>, String, String, chrono::DateTime<Utc>, chrono::DateTime<Utc>, Option<String>)>(
        "select c.id, c.user_id, c.parent_id, c.content, c.status, c.created_at, c.updated_at, p.title
         from comments c left join posts p on p.id = c.post_id
         order by c.created_at desc limit 200",
    )
    .fetch_all(&state.pool).await?;
    let matches = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>, String, String, chrono::DateTime<Utc>, chrono::DateTime<Utc>)>(
        "select id, user_id, parent_id, content, status, created_at, updated_at
         from match_comments order by created_at desc limit 200",
    )
    .fetch_all(&state.pool).await?;
    let mut out: Vec<Value> = posts.iter().map(|(id, uid, pid, content, status, c, u, title)| json!({
        "id": id, "user_id": uid, "parent_id": pid, "content": content,
        "status": status, "created_at": c, "updated_at": u,
        "post_id": Value::Null, "match_id": Value::Null,
        "post": title.as_ref().map(|t| json!({"title": t})),
        "_entity": "post",
    })).collect();
    out.extend(matches.iter().map(|(id, uid, pid, content, status, c, u)| json!({
        "id": id, "user_id": uid, "parent_id": pid, "content": content,
        "status": status, "created_at": c, "updated_at": u,
        "_entity": "match",
    })));
    out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
    Ok(Json(json!(out)))
}

// ============================== ADMIN: contact ==============================

pub async fn admin_contact_messages(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rows = sqlx::query_as::<_, (Uuid, String, String, Option<String>, String, chrono::DateTime<Utc>)>(
        "select id, name, email, subject, message, created_at from contact_messages
         order by created_at desc limit 200",
    )
    .fetch_all(&state.pool).await?;
    Ok(Json(json!(rows.iter().map(|(id, n, e, s, m, c)| json!({
        "id": id, "name": n, "email": e, "subject": s, "message": m, "created_at": c
    })).collect::<Vec<_>>())))
}

pub async fn admin_delete_contact_message(
    State(state): State<AppState>, _staff: StaffUser, Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from contact_messages where id = $1").bind(id).execute(&state.pool).await?;
    Ok(Json(json!({"ok": true})))
}
