use std::env;

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub port: u16,
    pub site_url: String,
    /// Public base URL of this API (used to build absolute file/reset links).
    /// Empty = derive from request host.
    pub api_public_url: String,
    pub allowed_origins: Vec<String>,
    pub secure_cookies: bool,
    pub football_api_key: String,
    pub football_api_host: String,
    pub fantasy_sync_key: Option<String>,
    pub cron_secret: Option<String>,
    pub ai_api_key: Option<String>,
    pub ai_base_url: String,
    pub ai_model: String,
    // Object storage (S3-compatible: AWS S3, Cloudflare R2, MinIO)
    pub s3_endpoint: Option<String>,
    pub s3_bucket: String,
    pub s3_access_key: Option<String>,
    pub s3_secret_key: Option<String>,
    pub s3_region: String,
    /// Local disk fallback when S3 is not configured.
    pub storage_dir: String,
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub google_redirect_uri: Option<String>,
    pub smtp_url: Option<String>,
    pub smtp_from: String,
    /// Email promoted to admin on startup (must already have an account).
    pub admin_email: Option<String>,
    /// Fantasy points sync interval in minutes (0 = disabled, cron only).
    pub fantasy_sync_interval_min: u64,
    /// Built React app directory served at / (SPA fallback).
    pub static_dir: String,
}

fn env(key: &str) -> Option<String> {
    env::var(key).ok().filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Self {
        let site_url = env("SITE_URL")
            .or_else(|| env("VITE_SITE_URL"))
            .unwrap_or_else(|| "https://www.footautopsie.com".into());
        let allowed = env("ALLOWED_ORIGINS")
            .map(|s| s.split(',').map(|o| o.trim().to_string()).collect())
            .unwrap_or_else(|| {
                vec![
                    "http://localhost:5173".into(),
                    "http://localhost:4173".into(),
                    site_url.clone(),
                    site_url.replace("www.", ""),
                ]
            });
        Config {
            database_url: env("DATABASE_URL")
                .unwrap_or_else(|| "postgres://postgres:postgres@localhost:5432/football_autopsie".into()),
            port: env("PORT").and_then(|p| p.parse().ok()).unwrap_or(8080),
            site_url,
            api_public_url: env("API_PUBLIC_URL").unwrap_or_default(),
            allowed_origins: allowed,
            secure_cookies: env("COOKIE_SECURE").map(|v| v == "1" || v == "true").unwrap_or(false),
            football_api_key: env("FOOTBALL_API_KEY")
                .or_else(|| env("VITE_FOOTBALL_API_KEY"))
                .unwrap_or_default(),
            football_api_host: env("FOOTBALL_API_HOST")
                .unwrap_or_else(|| "v3.football.api-sports.io".into()),
            fantasy_sync_key: env("FANTASY_SYNC_KEY"),
            cron_secret: env("CRON_SECRET"),
            ai_api_key: env("AI_API_KEY"),
            ai_base_url: env("AI_BASE_URL")
                .unwrap_or_else(|| "https://generativelanguage.googleapis.com/v1beta/openai".into()),
            ai_model: env("AI_MODEL").unwrap_or_else(|| "gemini-3.5-flash-lite".into()),
            s3_endpoint: env("S3_ENDPOINT"),
            s3_bucket: env("S3_BUCKET").unwrap_or_else(|| "posts-images".into()),
            s3_access_key: env("S3_ACCESS_KEY"),
            s3_secret_key: env("S3_SECRET_KEY"),
            s3_region: env("S3_REGION").unwrap_or_else(|| "auto".into()),
            storage_dir: env("STORAGE_DIR").unwrap_or_else(|| "./storage".into()),
            google_client_id: env("GOOGLE_CLIENT_ID"),
            google_client_secret: env("GOOGLE_CLIENT_SECRET"),
            google_redirect_uri: env("GOOGLE_REDIRECT_URI"),
            smtp_url: env("SMTP_URL"),
            smtp_from: env("SMTP_FROM").unwrap_or_else(|| "Football Autopsie <no-reply@footautopsie.com>".into()),
            admin_email: env("ADMIN_EMAIL"),
            fantasy_sync_interval_min: env("FANTASY_SYNC_INTERVAL_MIN")
                .and_then(|v| v.parse().ok())
                .unwrap_or(15),
            static_dir: env("STATIC_DIR").unwrap_or_else(|| "./static".into()),
        }
    }
}
