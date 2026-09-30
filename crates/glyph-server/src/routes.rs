use std::str::FromStr;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post, put},
};
use bytes::Bytes;
use glyph_protocol::{BlobHash, EndpointId, KeyPackageUpload, ServerEnvelope, SyncRequest};
use serde::{Deserialize, Serialize};

use crate::db::ServerDb;

#[derive(Clone)]
pub struct AppState {
    pub db: ServerDb,
}

#[derive(Serialize, Deserialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

pub fn make_router(db: ServerDb) -> Router {
    let state = AppState { db };
    Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/devices/register", post(register_device_handler))
        .route("/api/keys/upload", post(upload_keys_handler))
        .route("/api/keys/{endpoint_id}", get(fetch_key_handler))
        .route("/api/messages/send", post(send_message_handler))
        .route("/api/messages/sync", post(sync_messages_handler))
        .route("/api/blobs/{hash}", put(upload_blob_handler).get(download_blob_handler))
        .with_state(state)
}

async fn health_handler() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: "0.1.0",
    })
}

#[derive(Deserialize)]
struct RegisterDeviceReq {
    device_id: String,
}

async fn register_device_handler(
    State(state): State<AppState>,
    Json(req): Json<RegisterDeviceReq>,
) -> Result<StatusCode, (StatusCode, String)> {
    let endpoint_id = EndpointId::from_str(&req.device_id)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid endpoint_id: {e}")))?;
    state
        .db
        .register_device(endpoint_id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::OK)
}

async fn upload_keys_handler(
    State(state): State<AppState>,
    Json(req): Json<KeyPackageUpload>,
) -> Result<StatusCode, (StatusCode, String)> {
    state
        .db
        .upload_key_packages(&req)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::OK)
}

#[derive(Serialize)]
struct KeyResponse {
    key_package: Option<String>,
}

async fn fetch_key_handler(
    State(state): State<AppState>,
    Path(endpoint_id_str): Path<String>,
) -> Result<Json<KeyResponse>, (StatusCode, String)> {
    let endpoint_id = EndpointId::from_str(&endpoint_id_str)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid endpoint_id: {e}")))?;
    let pkg = state
        .db
        .fetch_key_package(endpoint_id)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(KeyResponse {
        key_package: pkg.map(|b| data_encoding::HEXLOWER.encode(&b)),
    }))
}

async fn send_message_handler(
    State(state): State<AppState>,
    Json(envelope): Json<ServerEnvelope>,
) -> Result<Json<ServerEnvelope>, (StatusCode, String)> {
    let saved = state
        .db
        .save_envelope(envelope)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(saved))
}

async fn sync_messages_handler(
    State(state): State<AppState>,
    Json(req): Json<SyncRequest>,
) -> Result<Json<glyph_protocol::SyncResponse>, (StatusCode, String)> {
    let res = state
        .db
        .sync_envelopes(&req)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(res))
}

async fn upload_blob_handler(
    State(state): State<AppState>,
    Path(hash_str): Path<String>,
    body: Bytes,
) -> Result<StatusCode, (StatusCode, String)> {
    let hash = BlobHash::from_str(&hash_str)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid hash: {e}")))?;
    state
        .db
        .save_blob(&hash, &body)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

async fn download_blob_handler(
    State(state): State<AppState>,
    Path(hash_str): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let hash = BlobHash::from_str(&hash_str)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid hash: {e}")))?;
    match state
        .db
        .read_blob(&hash)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        Some(data) => Ok((StatusCode::OK, [("content-type", "application/octet-stream")], data)),
        None => Err((StatusCode::NOT_FOUND, "Blob not found".to_string())),
    }
}
