use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::Json;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

use crate::auth::{optional_user, AdminUser, StaffUser};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

#[derive(Debug, FromRow)]
struct PostJoin {
    id: Uuid,
    title: String,
    slug: String,
    excerpt: Option<String>,
    content: Option<String>,
    status: String,
    category_id: Option<i64>,
    author_id: Option<i64>,
    publish_at: Option<chrono::DateTime<Utc>>,
    featured_image: Option<String>,
    image_credit: Option<String>,
    views: i32,
    reading_time: Option<i32>,
    is_breaking: bool,
    title_en: Option<String>,
    excerpt_en: Option<String>,
    content_en: Option<String>,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
    cat_id: Option<i64>,
    cat_name: Option<String>,
    cat_slug: Option<String>,
    cat_color: Option<String>,
}

const POST_SELECT: &str = r#"
  select p.id, p.title, p.slug, p.excerpt, p.content, p.status, p.category_id,
         p.author_id, p.publish_at, p.featured_image, p.image_credit, p.views,
         p.reading_time, p.is_breaking, p.title_en, p.excerpt_en, p.content_en,
         p.created_at, p.updated_at,
         c.id as cat_id, c.name as cat_name, c.slug as cat_slug, c.color as cat_color
  from posts p left join categories c on c.id = p.category_id"#;

fn post_json(r: &PostJoin) -> Value {
    let categories = match r.cat_id {
        Some(id) => json!({
            "id": id, "name": r.cat_name, "slug": r.cat_slug, "color": r.cat_color
        }),
        None => Value::Null,
    };
    json!({
        "id": r.id,
        "title": r.title,
        "slug": r.slug,
        "excerpt": r.excerpt,
        "content": r.content,
        "status": r.status,
        "categoryId": r.category_id,
        "authorId": r.author_id,
        "publishAt": r.publish_at,
        "featuredImage": r.featured_image,
        "imageCredit": r.image_credit,
        "views": r.views,
        "readingTime": r.reading_time,
        "isBreaking": r.is_breaking,
        "title_en": r.title_en,
        "excerpt_en": r.excerpt_en,
        "content_en": r.content_en,
        "created_at": r.created_at,
        "updated_at": r.updated_at,
        "Categories": categories,
    })
}

async fn fetch_posts(state: &AppState, where_sql: &str, order: &str, limit: Option<i64>) -> ApiResult<Vec<PostJoin>> {
    let mut q = format!("{POST_SELECT} where {where_sql} order by {order}");
    if let Some(l) = limit {
        q.push_str(&format!(" limit {l}"));
    }
    Ok(sqlx::query_as::<_, PostJoin>(&q).fetch_all(&state.pool).await?)
}

const PUBLIC_WHERE: &str =
    "(p.status = 'published' or (p.status = 'scheduled' and p.publish_at is not null and p.publish_at <= now()))";

// ---------- Public ----------

pub async fn list_published(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = fetch_posts(&state, PUBLIC_WHERE, "p.created_at desc", None).await?;
    Ok(Json(json!(rows.iter().map(post_json).collect::<Vec<_>>())))
}

pub async fn get_by_slug(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, PostJoin>(&format!(
        "{POST_SELECT} where p.slug = $1 and {PUBLIC_WHERE}"
    ))
    .bind(&slug)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("Article introuvable"))?;
    Ok(Json(post_json(&row)))
}

#[derive(Deserialize)]
pub struct SearchQuery {
    q: String,
}

pub async fn search_posts(
    State(state): State<AppState>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let like = format!("%{}%", q.q.replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query_as::<_, PostJoin>(&format!(
        "{POST_SELECT} where {PUBLIC_WHERE} and p.status = 'published'
         and (p.title ilike $1 or p.excerpt ilike $1) order by p.created_at desc limit 8"
    ))
    .bind(&like)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(json!(rows.iter().map(post_json).collect::<Vec<_>>())))
}

pub async fn increment_view(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("update posts set views = coalesce(views,0) + 1 where id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- Categories ----------

pub async fn list_categories(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let rows: Vec<Value> = sqlx::query_as::<_, (i64, String, String, Option<String>)>(
        "select id, name, slug, color from categories order by name",
    )
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .map(|(id, name, slug, color)| json!({"id": id, "name": name, "slug": slug, "color": color}))
    .collect();
    Ok(Json(json!(rows)))
}

#[derive(Deserialize)]
pub struct CategoryPayload {
    name: Option<String>,
    slug: Option<String>,
    color: Option<String>,
}

fn slugify(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

pub async fn create_category(
    State(state): State<AppState>,
    _staff: StaffUser,
    Json(p): Json<CategoryPayload>,
) -> ApiResult<Json<Value>> {
    let name = p.name.filter(|s| !s.trim().is_empty()).ok_or_else(|| ApiError::bad_request("name requis"))?;
    let slug = p.slug.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| slugify(&name));
    let row = sqlx::query_as::<_, (i64, String, String, Option<String>)>(
        "insert into categories (name, slug, color) values ($1,$2,$3)
         on conflict (slug) do update set name = excluded.name, color = excluded.color
         returning id, name, slug, color",
    )
    .bind(&name)
    .bind(&slug)
    .bind(&p.color)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({"id": row.0, "name": row.1, "slug": row.2, "color": row.3})))
}

pub async fn update_category(
    State(state): State<AppState>,
    _staff: StaffUser,
    Path(id): Path<i64>,
    Json(p): Json<CategoryPayload>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, (i64, String, String, Option<String>)>(
        "update categories set
           name = coalesce($2, name),
           slug = coalesce($3, slug),
           color = coalesce($4, color)
         where id = $1 returning id, name, slug, color",
    )
    .bind(id)
    .bind(&p.name)
    .bind(&p.slug)
    .bind(&p.color)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("Catégorie introuvable"))?;
    Ok(Json(json!({"id": row.0, "name": row.1, "slug": row.2, "color": row.3})))
}

pub async fn delete_category(
    State(state): State<AppState>,
    _staff: StaffUser,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from categories where id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- Admin posts ----------

pub async fn admin_list_posts(State(state): State<AppState>, _staff: StaffUser) -> ApiResult<Json<Value>> {
    let rows = fetch_posts(&state, "true", "p.created_at desc", None).await?;
    Ok(Json(json!(rows.iter().map(post_json).collect::<Vec<_>>())))
}

pub async fn admin_get_post(
    State(state): State<AppState>,
    _staff: StaffUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query_as::<_, PostJoin>(&format!("{POST_SELECT} where p.id = $1"))
        .bind(id)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("Article introuvable"))?;
    Ok(Json(post_json(&row)))
}

const VALID_STATUS: &[&str] = &["draft", "unpublished", "published", "scheduled"];

fn opt_str(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Apply a camelCase post payload (as sent by the editor) to an insert/update.
fn post_fields(p: &Value) -> ApiResult<Vec<(&'static str, Option<String>)>> {
    let get = |k: &str| p.get(k);
    let status = get("status").and_then(|v| v.as_str()).unwrap_or("draft");
    if !VALID_STATUS.contains(&status) {
        return Err(ApiError::bad_request("statut invalide"));
    }
    Ok(vec![
        ("title", get("title").and_then(|v| v.as_str()).map(|s| s.to_string())),
        ("slug", opt_str(get("slug").unwrap_or(&Value::Null))),
        ("excerpt", opt_str(get("excerpt").unwrap_or(&Value::Null))),
        ("content", opt_str(get("content").unwrap_or(&Value::Null))),
        ("status", Some(status.to_string())),
        ("category_id", opt_str(get("categoryId").unwrap_or(&Value::Null))),
        ("author_id", opt_str(get("authorId").unwrap_or(&Value::Null))),
        ("publish_at", opt_str(get("publishAt").unwrap_or(&Value::Null))),
        ("featured_image", opt_str(get("featuredImage").unwrap_or(&Value::Null))),
        ("image_credit", opt_str(get("imageCredit").unwrap_or(&Value::Null))),
        ("reading_time", opt_str(get("readingTime").unwrap_or(&Value::Null))),
        ("title_en", opt_str(get("title_en").unwrap_or(&Value::Null))),
        ("excerpt_en", opt_str(get("excerpt_en").unwrap_or(&Value::Null))),
        ("content_en", opt_str(get("content_en").unwrap_or(&Value::Null))),
    ])
}

fn bool_field(p: &Value, key: &str) -> Option<bool> {
    p.get(key).and_then(|v| v.as_bool())
}

pub async fn admin_create_post(
    State(state): State<AppState>,
    staff: StaffUser,
    Json(payload): Json<Value>,
) -> ApiResult<Json<Value>> {
    let fields = post_fields(&payload)?;
    let get = |k: &str| fields.iter().find(|(kk, _)| *kk == k).and_then(|(_, v)| v.clone());
    let title = get("title").filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::bad_request("title requis"))?;
    let slug = get("slug").filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| slugify(&title));
    let is_breaking = bool_field(&payload, "isBreaking").unwrap_or(false);

    let id: Uuid = sqlx::query_scalar(
        "insert into posts (title, slug, excerpt, content, status, category_id,
                            author_id, publish_at, featured_image, image_credit,
                            reading_time, is_breaking, title_en, excerpt_en, content_en)
         values ($1,$2,$3,$4,$5,$6::bigint,$7::bigint,$8::timestamptz,$9,$10,$11::int,$12,$13,$14,$15)
         returning id",
    )
    .bind(&title).bind(&slug)
    .bind(get("excerpt")).bind(get("content"))
    .bind(get("status").unwrap_or_else(|| "draft".into()))
    .bind(get("category_id")).bind(get("author_id"))
    .bind(get("publish_at")).bind(get("featured_image")).bind(get("image_credit"))
    .bind(get("reading_time")).bind(is_breaking)
    .bind(get("title_en")).bind(get("excerpt_en")).bind(get("content_en"))
    .fetch_one(&state.pool)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(db) if db.is_unique_violation() =>
            ApiError::conflict("Ce slug est déjà utilisé"),
        other => ApiError::from(other),
    })?;
    admin_get_post(State(state), staff, Path(id)).await
}

/// Update only the keys present in the payload.
pub async fn admin_update_post(
    State(state): State<AppState>,
    staff: StaffUser,
    Path(id): Path<Uuid>,
    Json(payload): Json<Value>,
) -> ApiResult<Json<Value>> {
    use sqlx::QueryBuilder;
    let mut qb = QueryBuilder::<sqlx::Postgres>::new("update posts set ");
    let mut first = true;
    macro_rules! sep {
        () => {
            if first { first = false; } else { qb.push(", "); }
        };
    }

    for (api_key, col, kind) in [
        ("title", "title", "text"), ("slug", "slug", "text"),
        ("excerpt", "excerpt", "text"), ("content", "content", "text"),
        ("status", "status", "text"), ("featuredImage", "featured_image", "text"),
        ("imageCredit", "image_credit", "text"), ("title_en", "title_en", "text"),
        ("excerpt_en", "excerpt_en", "text"), ("content_en", "content_en", "text"),
        ("categoryId", "category_id", "int"), ("authorId", "author_id", "int"),
        ("publishAt", "publish_at", "ts"), ("readingTime", "reading_time", "int"),
    ] {
        let Some(v) = payload.get(api_key) else { continue };
        sep!();
        qb.push(format!("{col} = "));
        match (kind, v) {
            ("text", Value::Null) | ("int", Value::Null) | ("ts", Value::Null) => {
                qb.push("null");
            }
            ("text", Value::String(s)) if s.is_empty() => { qb.push("null"); }
            ("text", Value::String(s)) => {
                if col == "status" && !VALID_STATUS.contains(&s.as_str()) {
                    return Err(ApiError::bad_request("statut invalide"));
                }
                qb.push_bind(Some(s.clone()));
            }
            ("text", Value::Number(n)) => { qb.push_bind(Some(n.to_string())); }
            ("text", _) => continue,
            ("int", Value::Number(n)) => { qb.push_bind(n.as_i64()); }
            ("int", Value::String(s)) if s.is_empty() => { qb.push("null"); }
            ("int", Value::String(s)) => { qb.push_bind(s.parse::<i64>().ok()); }
            ("int", _) => continue,
            ("ts", Value::String(s)) if s.is_empty() => { qb.push("null"); }
            ("ts", Value::String(s)) => {
                qb.push_bind(chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc)));
            }
            ("ts", _) => continue,
            _ => unreachable!(),
        }
    }
    if let Some(b) = bool_field(&payload, "isBreaking") {
        sep!();
        qb.push("is_breaking = ").push_bind(b);
    }
    if first {
        return admin_get_post(State(state), staff, Path(id)).await;
    }
    qb.push(", updated_at = now() where id = ").push_bind(id);
    qb.build().execute(&state.pool).await.map_err(|e| match e {
        sqlx::Error::Database(db) if db.is_unique_violation() =>
            ApiError::conflict("Ce slug est déjà utilisé"),
        other => ApiError::from(other),
    })?;
    admin_get_post(State(state), staff, Path(id)).await
}

pub async fn admin_delete_post(
    State(state): State<AppState>,
    _staff: StaffUser,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    sqlx::query("delete from posts where id = $1")
        .bind(id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- OG meta (for middleware) ----------

pub async fn og_post(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> ApiResult<Json<Value>> {
    let r = sqlx::query_as::<_, (String, Option<String>, Option<String>, Option<String>, Option<String>)>(
        "select p.title, p.excerpt, p.featured_image, c.name, p.slug
         from posts p left join categories c on c.id = p.category_id
         where p.slug = $1 and (p.status = 'published'
           or (p.status = 'scheduled' and p.publish_at is not null and p.publish_at <= now()))",
    )
    .bind(&slug)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| ApiError::not_found("not found"))?;
    let site = &state.config.site_url;
    let image = r.2.clone().map(|i| if i.starts_with('/') { format!("{site}{i}") } else { i });
    Ok(Json(json!({
        "title": format!("{} — Football Autopsie", r.0),
        "description": r.1.clone().unwrap_or_else(|| "Article Football Autopsie".into()).chars().take(300).collect::<String>(),
        "image": image.unwrap_or_else(|| format!("{site}/wp-content/uploads/2025/12/Barca-prince-1.jpg")),
        "url": format!("{site}/news/{}", r.4.unwrap_or(slug)),
        "category": r.3,
    })))
}

// ---------- Sitemap ----------

const STATIC_ROUTES: &[(&str, &str, &str)] = &[
    ("/", "1.0", "daily"),
    ("/news", "0.9", "hourly"),
    ("/scores", "0.8", "hourly"),
    ("/matchs", "0.8", "hourly"),
    ("/ligues", "0.8", "daily"),
    ("/equipes", "0.8", "daily"),
    ("/joueurs", "0.7", "daily"),
    ("/recherche", "0.4", "monthly"),
    ("/assistant", "0.6", "weekly"),
    ("/contact", "0.3", "yearly"),
];

fn esc_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;")
}

pub async fn sitemap(State(state): State<AppState>) -> ApiResult<axum::response::Response> {
    let site = state.config.site_url.trim_end_matches('/');
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n");
    for (loc, pri, freq) in STATIC_ROUTES {
        xml.push_str(&format!(
            "  <url><loc>{}{}</loc><priority>{}</priority><changefreq>{}</changefreq></url>\n",
            site, loc, pri, freq
        ));
    }
    let posts = sqlx::query_as::<_, (String, Option<chrono::DateTime<Utc>>, Option<chrono::DateTime<Utc>>)>(
        "select slug, created_at, updated_at from posts
         where status = 'published'
            or (status = 'scheduled' and publish_at is not null and publish_at <= now())
         order by created_at desc limit 5000",
    )
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();
    for (slug, created, updated) in posts {
        let lastmod = updated.or(created).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
        xml.push_str(&format!(
            "  <url><loc>{}/news/{}</loc><lastmod>{}</lastmod><priority>0.7</priority><changefreq>weekly</changefreq></url>\n",
            site, esc_xml(&slug), lastmod
        ));
    }
    xml.push_str("</urlset>");
    Ok((
        [(axum::http::header::CONTENT_TYPE, "application/xml; charset=utf-8"),
         (axum::http::header::CACHE_CONTROL, "public, max-age=3600")],
        xml,
    ).into_response())
}
