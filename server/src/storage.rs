use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use object_store::aws::AmazonS3Builder;
use object_store::path::Path as ObjPath;
use object_store::ObjectStore;
use tokio::fs;

use crate::config::Config;
use crate::error::{ApiError, ApiResult};
use crate::AppState;

#[derive(Clone)]
pub enum Storage {
    S3(Arc<dyn ObjectStore>),
    Local(PathBuf),
}

impl Storage {
    pub fn from_config(cfg: &Config) -> ApiResult<Self> {
        if cfg.s3_access_key.is_some() && cfg.s3_secret_key.is_some() {
            let mut b = AmazonS3Builder::new()
                .with_bucket_name(&cfg.s3_bucket)
                .with_access_key_id(cfg.s3_access_key.clone().unwrap())
                .with_secret_access_key(cfg.s3_secret_key.clone().unwrap())
                .with_region(&cfg.s3_region);
            if let Some(ep) = &cfg.s3_endpoint {
                b = b.with_endpoint(ep).with_virtual_hosted_style_request(false);
            }
            let store = b.build().map_err(|e| ApiError::internal(format!("S3 init: {e}")))?;
            Ok(Storage::S3(Arc::new(store)))
        } else {
            let dir = PathBuf::from(&cfg.storage_dir);
            std::fs::create_dir_all(&dir).map_err(|e| ApiError::internal(format!("storage dir: {e}")))?;
            Ok(Storage::Local(dir))
        }
    }

    /// Store bytes under `key`; returns nothing (URL is /api/files/{key}).
    pub async fn put(&self, key: &str, bytes: Vec<u8>, content_type: &str) -> ApiResult<()> {
        match self {
            Storage::S3(store) => {
                use object_store::PutPayload;
                store
                    .put_opts(
                        &ObjPath::from(key),
                        PutPayload::from(bytes),
                        object_store::PutOptions {
                            attributes: {
                                let mut m = object_store::Attributes::new();
                                m.insert(
                                    object_store::Attribute::ContentType,
                                    content_type.to_string().into(),
                                );
                                m
                            },
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(|e| ApiError::internal(format!("S3 put: {e}")))?;
                Ok(())
            }
            Storage::Local(dir) => {
                let path = safe_local_path(dir, key)?;
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).await.map_err(|e| ApiError::internal(e.to_string()))?;
                }
                fs::write(&path, bytes).await.map_err(|e| ApiError::internal(e.to_string()))
            }
        }
    }

    pub async fn get(&self, key: &str) -> ApiResult<(Vec<u8>, Option<String>)> {
        match self {
            Storage::S3(store) => {
                let res = store
                    .get(&ObjPath::from(key))
                    .await
                    .map_err(|e| ApiError::not_found(format!("file: {e}")))?;
                let ct = res
                    .attributes
                    .get(&object_store::Attribute::ContentType)
                    .map(|v| v.to_string());
                let bytes = res.bytes().await.map_err(|e| ApiError::internal(e.to_string()))?;
                Ok((bytes.to_vec(), ct))
            }
            Storage::Local(dir) => {
                let path = safe_local_path(dir, key)?;
                let bytes = fs::read(&path).await.map_err(|_| ApiError::not_found("file"))?;
                let ct = mime_guess(&path);
                Ok((bytes, ct))
            }
        }
    }
}

fn safe_local_path(dir: &PathBuf, key: &str) -> ApiResult<PathBuf> {
    if key.contains("..") || key.starts_with('/') {
        return Err(ApiError::bad_request("invalid key"));
    }
    Ok(dir.join(key))
}

fn mime_guess(path: &PathBuf) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| match e.to_lowercase().as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "avif" => "image/avif",
            "svg" => "image/svg+xml",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            _ => "application/octet-stream",
        }.to_string())
}

/// GET /api/files/{key}
pub async fn serve_file(
    State(state): State<AppState>,
    axum::extract::Path(key): axum::extract::Path<String>,
) -> ApiResult<Response> {
    let (bytes, ct) = state.storage.get(&key).await?;
    let mut res = Response::new(Body::from(bytes));
    res.headers_mut().insert(
        header::CONTENT_TYPE,
        ct.unwrap_or_else(|| "application/octet-stream".into()).parse().unwrap(),
    );
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        "public, max-age=31536000, immutable".parse().unwrap(),
    );
    Ok(res.into_response())
}
