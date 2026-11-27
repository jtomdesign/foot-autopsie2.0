use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use chrono::{Duration, Utc};
use rand::rngs::OsRng;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::AppState;

pub const SESSION_COOKIE: &str = "fa_session";
const SESSION_DAYS: i64 = 30;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub username: Option<String>,
    pub full_name: Option<String>,
    pub avatar_url: Option<String>,
    pub role: String,
    pub created_at: chrono::DateTime<Utc>,
}

/// Shape consumed by the frontend `toAppUser`.
pub fn user_json(u: &UserRow) -> Value {
    let name = u
        .full_name
        .clone()
        .or_else(|| u.username.clone())
        .or_else(|| u.email.split('@').next().map(|s| s.to_string()))
        .unwrap_or_else(|| "User".into());
    json!({
        "id": u.id,
        "name": name,
        "email": u.email,
        "createdAt": u.created_at,
        "avatarUrl": u.avatar_url,
        "role": u.role,
        "username": u.username,
        "fullName": u.full_name,
    })
}

pub fn hash_password(password: &str) -> ApiResult<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiError::internal("Password hashing failed"))
}

/// Verify a password against an argon2 PHC hash, or a bcrypt `$2*` hash
/// imported from Supabase Auth (`auth.users.encrypted_password`).
/// Returns true on match; callers should rehash to argon2 when the stored
/// hash is not argon2.
pub fn verify_password(hash: &str, password: &str) -> bool {
    if hash.starts_with("$argon2") {
        PasswordHash::new(hash)
            .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
            .unwrap_or(false)
    } else if hash.starts_with("$2") {
        bcrypt::verify(password, hash).unwrap_or(false)
    } else {
        false
    }
}

/// True when the stored hash is a legacy bcrypt hash that should be upgraded.
pub fn needs_rehash(hash: &str) -> bool {
    !hash.starts_with("$argon2")
}

pub fn random_token() -> String {
    use rand::RngCore;
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Create a session row and return the token + max-age seconds.
pub async fn create_session(
    pool: &PgPool,
    user_id: Uuid,
    user_agent: Option<&str>,
) -> ApiResult<(String, i64)> {
    let token = random_token();
    let expires = Utc::now() + Duration::days(SESSION_DAYS);
    sqlx::query(
        "insert into sessions (token, user_id, user_agent, expires_at) values ($1,$2,$3,$4)",
    )
    .bind(&token)
    .bind(user_id)
    .bind(user_agent.map(|s| s.chars().take(300).collect::<String>()))
    .bind(expires)
    .execute(pool)
    .await?;
    Ok((token, SESSION_DAYS * 86400))
}

pub async fn delete_session(pool: &PgPool, token: &str) {
    let _ = sqlx::query("delete from sessions where token = $1")
        .bind(token)
        .execute(pool)
        .await;
}

pub async fn user_by_token(pool: &PgPool, token: &str) -> ApiResult<Option<UserRow>> {
    let row = sqlx::query_as::<_, UserRow>(
        "select u.id, u.email, u.username, u.full_name, u.avatar_url, u.role, u.created_at
         from sessions s join users u on u.id = s.user_id
         where s.token = $1 and s.expires_at > now()",
    )
    .bind(token)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn touch_last_sign_in(pool: &PgPool, user_id: Uuid) {
    let _ = sqlx::query("update users set last_sign_in_at = now() where id = $1")
        .bind(user_id)
        .execute(pool)
        .await;
}

/// Extract the session token from cookie or Authorization header.
pub fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = auth.strip_prefix("Bearer ") {
            return Some(t.trim().to_string());
        }
    }
    let cookie = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix(&format!("{SESSION_COOKIE}=")) {
            return Some(v.to_string());
        }
    }
    None
}

pub async fn resolve_user(state: &AppState, headers: &HeaderMap) -> ApiResult<Option<UserRow>> {
    let Some(token) = token_from_headers(headers) else { return Ok(None) };
    user_by_token(&state.pool, &token).await
}

/// Authenticated user (any role).
#[derive(Debug, Clone)]
pub struct AuthUser(pub UserRow);

/// Staff = admin or editor (content management).
#[derive(Debug, Clone)]
pub struct StaffUser(pub UserRow);

/// Full admin only.
#[derive(Debug, Clone)]
pub struct AdminUser(pub UserRow);

impl StaffUser {
    pub fn is_admin(&self) -> bool { self.0.role == "admin" }
}

macro_rules! extractor {
    ($name:ident, $check:expr, $err:literal) => {
        impl FromRequestParts<AppState> for $name {
            type Rejection = ApiError;
            async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
                let headers = parts.headers.clone();
                let user = resolve_user(state, &headers)
                    .await?
                    .ok_or_else(|| ApiError::unauthorized("Non authentifié"))?;
                if !($check)(&user) {
                    return Err(ApiError::forbidden($err));
                }
                Ok(Self(user))
            }
        }
    };
}

extractor!(AuthUser, |_| true, "Forbidden");
extractor!(StaffUser, |u: &UserRow| u.role == "admin" || u.role == "editor", "Forbidden");
extractor!(AdminUser, |u: &UserRow| u.role == "admin", "Forbidden: admin only");

/// Like AuthUser but returns Option (public endpoints that personalize).
pub async fn optional_user(state: &AppState, headers: &HeaderMap) -> Option<UserRow> {
    resolve_user(state, headers).await.ok().flatten()
}
