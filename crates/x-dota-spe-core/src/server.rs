use crate::{config::Store, files, model::*, tls};
use anyhow::{Context, Result};
use axum::{
    body::{Body, Bytes},
    extract::{DefaultBodyLimit, Path as RoutePath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Extension, Json, Router,
};
use futures_util::{Stream, StreamExt};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::{io::AsyncWriteExt, net::TcpListener, sync::Semaphore};
use tokio_util::{io::ReaderStream, sync::CancellationToken};

#[derive(Clone)]
struct AppState {
    store: Store,
    transfers: Arc<Semaphore>,
}

#[derive(Clone)]
struct Session {
    fingerprint: String,
    certificate_hex: String,
}

#[derive(Debug)]
struct ApiError(StatusCode, String);
impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self(StatusCode::BAD_REQUEST, format!("{error:#}"))
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({"error": self.1}))).into_response()
    }
}
type ApiResult<T> = std::result::Result<T, ApiError>;

fn authorize(state: &AppState, session: &Session) -> ApiResult<()> {
    if !state.store.trusted(&session.fingerprint) {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "device is not paired".into(),
        ));
    }
    Ok(())
}

fn shared_root(
    state: &AppState,
    session: &Session,
    id: &str,
    write: bool,
) -> ApiResult<LocalShare> {
    authorize(state, session)?;
    let share = state
        .store
        .load()?
        .shares
        .into_iter()
        .find(|s| s.share.id == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "share not found".into()))?;
    if write && !share.share.writable {
        return Err(ApiError(StatusCode::FORBIDDEN, "share is read-only".into()));
    }
    Ok(share)
}

async fn identity(State(state): State<AppState>) -> ApiResult<Json<Identity>> {
    Ok(Json(state.store.load()?.identity))
}

async fn pair(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
    Json(request): Json<PairRequest>,
) -> ApiResult<Json<PairStatus>> {
    if request.identity.fingerprint != session.fingerprint
        || request.identity.id != session.fingerprint
        || request.identity.protocol_version != PROTOCOL_VERSION
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "identity does not match TLS certificate or protocol".into(),
        ));
    }
    if request.identity.name.len() > 128 || request.identity.platform.len() > 64 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "identity fields too long".into(),
        ));
    }
    let status = state.store.update(|c| {
        c.pending.retain(|p| p.expires_at > unix_time());
        if c.peers
            .iter()
            .any(|p| p.identity.fingerprint == session.fingerprint)
        {
            return Ok(PairStatus {
                id: session.fingerprint.clone(),
                status: "approved".into(),
            });
        }
        if let Some(p) = c
            .pending
            .iter()
            .find(|p| p.identity.fingerprint == session.fingerprint)
        {
            return Ok(PairStatus {
                id: p.id.clone(),
                status: "pending".into(),
            });
        }
        anyhow::ensure!(c.pending.len() < 32, "too many pending pairing requests");
        let id = uuid::Uuid::new_v4().to_string();
        c.pending.push(PendingPair {
            id: id.clone(),
            identity: request.identity,
            certificate_hex: session.certificate_hex,
            expires_at: unix_time() + 120,
        });
        Ok(PairStatus {
            id,
            status: "pending".into(),
        })
    })?;
    Ok(Json(status))
}

async fn pair_status(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
    RoutePath(id): RoutePath<String>,
) -> ApiResult<Json<PairStatus>> {
    let config = state.store.load()?;
    let status = if config
        .peers
        .iter()
        .any(|p| p.identity.fingerprint == session.fingerprint)
    {
        "approved"
    } else if config.pending.iter().any(|p| {
        p.id == id && p.identity.fingerprint == session.fingerprint && p.expires_at > unix_time()
    }) {
        "pending"
    } else {
        "rejected"
    };
    Ok(Json(PairStatus {
        id,
        status: status.into(),
    }))
}

async fn shares(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
) -> ApiResult<Json<Vec<Share>>> {
    authorize(&state, &session)?;
    Ok(Json(
        state
            .store
            .load()?
            .shares
            .into_iter()
            .map(|s| s.share)
            .collect(),
    ))
}

#[derive(Deserialize)]
struct FileQuery {
    #[serde(default)]
    path: String,
}

async fn list(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<FileQuery>,
) -> ApiResult<Json<Vec<FileEntry>>> {
    let share = shared_root(&state, &session, &id, false)?;
    let entries =
        tokio::task::spawn_blocking(move || files::list(Path::new(&share.path), &query.path))
            .await
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(entries))
}

async fn download(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<FileQuery>,
) -> ApiResult<Response> {
    let share = shared_root(&state, &session, &id, false)?;
    let permit = state
        .transfers
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    let (file, size, digest) = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut file = files::open_file(Path::new(&share.path), &query.path)?;
        let (size, digest) = files::digest(&mut file)?;
        Ok((file, size, digest))
    })
    .await
    .map_err(|e| anyhow::anyhow!(e))??;
    authorize(&state, &session)?;
    let mut reader = ReaderStream::with_capacity(tokio::fs::File::from_std(file), 128 * 1024);
    let stream = async_stream::try_stream! {
        let _permit = permit;
        while let Some(chunk) = reader.next().await {
            if !state.store.trusted(&session.fingerprint) {
                Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "trust revoked"))?;
            }
            yield chunk?;
        }
    };
    fn stream_body(
        stream: impl futures_util::Stream<Item = std::io::Result<axum::body::Bytes>> + Send + 'static,
    ) -> Body {
        Body::from_stream(stream)
    }
    let body = stream_body(stream);
    Ok((
        [
            ("content-type", "application/octet-stream".to_string()),
            ("content-length", size.to_string()),
            ("x-dota-sha256", digest),
        ],
        body,
    )
        .into_response())
}

async fn upload(
    State(state): State<AppState>,
    Extension(session): Extension<Session>,
    RoutePath(id): RoutePath<String>,
    Query(query): Query<FileQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Json<Receipt>> {
    let share = shared_root(&state, &session, &id, true)?;
    let _permit = state
        .transfers
        .clone()
        .acquire_owned()
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    let expected_size: u64 = headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .context("content-length is required")?
        .parse()
        .context("invalid content-length")?;
    let expected_hash = headers
        .get("x-dota-sha256")
        .and_then(|v| v.to_str().ok())
        .context("SHA-256 is required")?
        .to_lowercase();
    if expected_hash.len() != 64 || hex::decode(&expected_hash).is_err() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "invalid SHA-256".into()));
    }
    let mut incoming = files::Incoming::create(Path::new(&share.path), &query.path)?;
    let mut file =
        tokio::fs::File::from_std(incoming.file.take().context("missing temporary file")?);
    let mut stream = body.into_data_stream();
    let mut hash = Sha256::new();
    let mut received = 0u64;
    loop {
        let next = next_upload_chunk(
            &mut stream,
            received,
            expected_size,
            crate::upload::IDLE_TIMEOUT,
        )
        .await?;
        let Some(chunk) = next else {
            break;
        };
        shared_root(&state, &session, &id, true)?;
        received = received
            .checked_add(chunk.len() as u64)
            .context("size overflow")?;
        if received > expected_size {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "file exceeds advertised size".into(),
            ));
        }
        file.write_all(&chunk)
            .await
            .context("cannot write destination (check disk space)")?;
        hash.update(&chunk);
    }
    let digest = hex::encode(hash.finalize());
    if received != expected_size || digest != expected_hash {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "file integrity check failed".into(),
        ));
    }
    file.flush().await.map_err(|e| anyhow::anyhow!(e))?;
    file.sync_all().await.map_err(|e| anyhow::anyhow!(e))?;
    drop(file);
    shared_root(&state, &session, &id, true)?;
    incoming.commit()?;
    Ok(Json(Receipt {
        size: received,
        sha256: digest,
    }))
}

async fn next_upload_chunk(
    stream: &mut (impl Stream<Item = std::result::Result<Bytes, axum::Error>> + Unpin),
    received: u64,
    expected: u64,
    idle: Duration,
) -> ApiResult<Option<Bytes>> {
    let deadline = tokio::time::Instant::now() + idle;
    loop {
        let next = tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline) => return Err(ApiError(
                StatusCode::REQUEST_TIMEOUT,
                format!("upload stalled: no data received for {} seconds ({received}/{expected} bytes); check sender file reads and network connectivity", idle.as_secs_f64()),
            )),
            next = stream.next() => next,
        };
        match next {
            Some(Ok(chunk)) if chunk.is_empty() => {
                // Empty frames are not progress and must not keep a request alive.
                tokio::task::yield_now().await;
            }
            Some(Ok(chunk)) => return Ok(Some(chunk)),
            Some(Err(error)) => {
                return Err(ApiError(
                    StatusCode::BAD_REQUEST,
                    format!("upload body read failed after {received}/{expected} bytes: {error}"),
                ))
            }
            None => return Ok(None),
        }
    }
}

pub struct ServerHandle {
    pub port: u16,
    pub cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
    _lock: std::fs::File,
}

impl ServerHandle {
    pub async fn stop(self) {
        self.cancel.cancel();
        let _ = self.task.await;
    }
}

pub async fn start(store: Store, bind: &str) -> Result<ServerHandle> {
    let lock = store.service_lock()?;
    let config = store.load()?;
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls::server_config(&config)?));
    let listener = TcpListener::bind(bind).await?;
    let port = listener.local_addr()?.port();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let state = AppState {
        store: store.clone(),
        transfers: Arc::new(Semaphore::new(2)),
    };
    let router = Router::new()
        .route("/v1/identity", get(identity))
        .route("/v1/pair", post(pair))
        .route("/v1/pair/{id}", get(pair_status))
        .route("/v1/shares", get(shares))
        .route("/v1/shares/{id}/entries", get(list))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .route(
            "/v1/shares/{id}/file",
            put(upload).get(download).layer(DefaultBodyLimit::disable()),
        )
        .with_state(state);
    let task = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        let slots = Arc::new(Semaphore::new(64));
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                Some(_) = connections.join_next(), if !connections.is_empty() => {},
                accept = listener.accept() => {
                    let Ok((socket, _)) = accept else { break; };
                    let Ok(slot) = slots.clone().try_acquire_owned() else { continue; };
                    let acceptor = acceptor.clone();
                    let router = router.clone();
                    let stop = stop.clone();
                    let store = store.clone();
                    connections.spawn(async move {
                        let _slot = slot;
                        let Ok(Ok(stream)) = tokio::time::timeout(Duration::from_secs(10), acceptor.accept(socket)).await else { return; };
                        let Some(cert) = stream.get_ref().1.peer_certificates().and_then(|c| c.first()) else { return; };
                        let fp = tls::fingerprint(cert);
                        let session = Session { fingerprint: fp.clone(), certificate_hex: hex::encode(cert) };
                        let service = TowerToHyperService::new(router.layer(Extension(session)));
                        let mut builder = hyper::server::conn::http1::Builder::new();
                        builder.timer(hyper_util::rt::TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                        let connection = builder.serve_connection(TokioIo::new(stream), service);
                        tokio::pin!(connection);
                        let mut tick = tokio::time::interval(Duration::from_millis(250));
                        let connected_at = tokio::time::Instant::now();
                        let mut ever_trusted = store.trusted(&fp);
                        loop {
                            tokio::select! {
                                _ = stop.cancelled() => break,
                                _ = &mut connection => break,
                                _ = tick.tick() => {
                                    let trusted = store.trusted(&fp);
                                    if ever_trusted && !trusted { break; }
                                    if !trusted && connected_at.elapsed() > Duration::from_secs(130) { break; }
                                    ever_trusted |= trusted;
                                }
                            }
                        }
                    });
                }
            }
        }
        connections.abort_all();
        while connections.join_next().await.is_some() {}
    });
    Ok(ServerHandle {
        port,
        cancel,
        task,
        _lock: lock,
    })
}

#[cfg(test)]
mod tests;
