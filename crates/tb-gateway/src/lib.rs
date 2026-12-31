//! Gateway: session store, 24h bearer, MCP Streamable HTTP, iroh client to `tb-node`.

pub mod audit;
pub mod auth;
pub mod client;
pub mod mcp;
pub mod sessions;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::extract::State;
use axum::http::{HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tracing::info;
use uuid::Uuid;

use crate::audit::AuditLog;
use crate::auth::Bearer;
use crate::client::NodeClient;
use crate::mcp::TestbedMcp;
use crate::sessions::SessionStore;
use tb_proto::policy::{idle_ttl_from_env, session_ttl_from_env};
use tb_proto::{alpn, Identity, NodeRequest};

#[derive(Clone, Debug)]
pub struct GatewayConfig {
    pub state_dir: PathBuf,
    pub kill_file: PathBuf,
    pub bind: SocketAddr,
    pub session_ttl: Duration,
    pub idle_ttl: Duration,
}

impl GatewayConfig {
    pub fn in_dir(state_dir: impl Into<PathBuf>) -> Self {
        let state_dir = state_dir.into();
        Self {
            kill_file: state_dir.join("KILL"),
            state_dir,
            bind: "127.0.0.1:8741".parse().expect("loopback"),
            session_ttl: Duration::from_secs(session_ttl_from_env()),
            idle_ttl: Duration::from_secs(idle_ttl_from_env()),
        }
    }
}

#[derive(Clone)]
pub struct Gateway {
    pub config: GatewayConfig,
    pub bearer: Bearer,
    pub sessions: Arc<SessionStore>,
    pub client: NodeClient,
    pub audit: Arc<AuditLog>,
    pub node_id: String,
    shutdown: watch::Sender<bool>,
}

impl Gateway {
    pub async fn start(config: GatewayConfig) -> Result<Self> {
        anyhow::ensure!(
            config.bind.ip().is_loopback(),
            "MCP requires a loopback address"
        );
        std::fs::create_dir_all(&config.state_dir)?;
        let gw_ident = Identity::load_or_create(config.state_dir.join("gateway"))?;
        let node_ident = Identity::load_or_create(config.state_dir.join("node"))?;
        let pin = node_ident.endpoint_id();

        let ticket_path = config.state_dir.join("node.ticket");
        let ticket = std::fs::read_to_string(&ticket_path)
            .map_err(|_| anyhow::anyhow!("node.ticket missing; start tb-node first"))?;
        let addr = tb_node::endpoint::parse_ticket(ticket.trim())?;

        anyhow::ensure!(addr.id == pin, "node ticket pin mismatch");
        let endpoint = tb_node::endpoint::bind_endpoint(gw_ident.secret.clone()).await?;
        std::fs::write(
            config.state_dir.join("gateway.id"),
            endpoint.id().to_string(),
        )?;

        let client = NodeClient {
            endpoint,
            addr,
            pin,
        };
        // prove iroh now (fail fast)
        let ping = client
            .rpc(&NodeRequest::Ping {
                request_id: "boot".into(),
            })
            .await?;
        info!(?ping, "iroh ping ok");

        let bearer = Bearer::load_or_create(&config.state_dir)?;
        let sessions = Arc::new(SessionStore::with_idle(config.session_ttl, config.idle_ttl));
        let audit = Arc::new(AuditLog::open(config.state_dir.join("audit.jsonl"))?);
        let (shutdown, rx) = watch::channel(false);
        sessions.spawn_reaper(Duration::from_secs(5), rx);

        Ok(Self {
            node_id: pin.to_string(),
            config,
            bearer,
            sessions,
            client,
            audit,
            shutdown,
        })
    }

    pub async fn start_http(self, bind: SocketAddr) -> Result<GatewayHandle> {
        anyhow::ensure!(bind.ip().is_loopback(), "MCP requires a loopback address");
        let listener = tokio::net::TcpListener::bind(bind).await?;
        let local = listener.local_addr()?;
        let ct = CancellationToken::new();
        let app = http_router(self.clone())?;
        let ct2 = ct.clone();
        let task = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move { ct2.cancelled().await })
                .await
        });
        info!(%local, "gateway listening");
        Ok(GatewayHandle {
            local,
            token: ct,
            task,
            gateway: self,
        })
    }

    pub fn request_id() -> String {
        Uuid::new_v4().to_string()
    }

    pub async fn shutdown(self) {
        let _ = self.shutdown.send(true);
        self.client.endpoint.close().await;
    }
}

pub struct GatewayHandle {
    pub local: SocketAddr,
    pub token: CancellationToken,
    pub task: tokio::task::JoinHandle<std::io::Result<()>>,
    pub gateway: Gateway,
}

impl GatewayHandle {
    pub async fn shutdown(self) -> Result<()> {
        self.token.cancel();
        let _ = self.task.await;
        self.gateway.shutdown().await;
        Ok(())
    }
}

pub fn http_router(gw: Gateway) -> Result<Router> {
    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };

    let inner = gw.clone();
    let service = StreamableHttpService::new(
        move || Ok(TestbedMcp::new(inner.clone())),
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default(),
    );

    let app = Router::new()
        .route("/health", get(health))
        .route("/healthz", get(health))
        .route("/readyz", get(health))
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(gw.clone(), gate))
        .with_state(gw);
    Ok(app)
}

async fn health(State(gw): State<Gateway>) -> impl IntoResponse {
    let killed = gw.config.kill_file.exists();
    let status = if killed {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    (
        status,
        Json(json!({
            "ok": !killed,
            "alpn": alpn::alpn_str(),
            "node": gw.node_id,
            "killed": killed,
        })),
    )
}

async fn gate(
    State(gw): State<Gateway>,
    mut req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let rid = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .unwrap_or_else(Gateway::request_id);
    req.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(&rid).unwrap_or_else(|_| HeaderValue::from_static("invalid")),
    );

    let path = req.uri().path().to_string();
    let is_health = matches!(path.as_str(), "/health" | "/healthz" | "/readyz");
    if gw.config.kill_file.exists() && !is_health {
        let mut resp = (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "code": "killed",
                "message": "kill file present",
                "request_id": rid,
            })),
        )
            .into_response();
        resp.headers_mut().insert(
            "x-request-id",
            HeaderValue::from_str(&rid).unwrap_or_else(|_| HeaderValue::from_static("-")),
        );
        return resp;
    }

    if !is_health {
        match gw
            .bearer
            .check(req.headers().get(http::header::AUTHORIZATION))
        {
            Ok(()) => {}
            Err(e) => {
                let mut resp = (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({
                        "code": "unauthorized",
                        "message": e.to_string(),
                        "request_id": rid,
                    })),
                )
                    .into_response();
                resp.headers_mut().insert(
                    "x-request-id",
                    HeaderValue::from_str(&rid).unwrap_or_else(|_| HeaderValue::from_static("-")),
                );
                resp.headers_mut()
                    .insert("www-authenticate", HeaderValue::from_static("Bearer"));
                return resp;
            }
        }
    }

    let mut resp = next.run(req).await;
    resp.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(&rid).unwrap_or_else(|_| HeaderValue::from_static("-")),
    );
    resp
}

#[derive(clap::Parser, Debug)]
#[command(name = "tb-gateway", about = "Desktop testbed MCP gateway")]
pub struct GatewayArgs {
    #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
    state_dir: PathBuf,
    #[arg(long, env = "TB_BIND", default_value = "127.0.0.1:8741")]
    bind: SocketAddr,
    #[arg(long, env = "TB_KILL_FILE")]
    kill_file: Option<PathBuf>,
}

impl GatewayArgs {
    pub async fn run(self) -> Result<()> {
        let mut cfg = GatewayConfig::in_dir(&self.state_dir);
        cfg.bind = self.bind;
        if let Some(k) = self.kill_file {
            cfg.kill_file = k;
        }
        let gw = Gateway::start(cfg).await?;
        info!(
            token_file = %gw.config.state_dir.join("bearer.json").display(),
            "24h bearer written; Authorization: Bearer <token> required on MCP requests"
        );
        let handle = gw.start_http(self.bind).await?;
        info!(addr = %handle.local, "mcp at http://{}/mcp", handle.local);
        tokio::signal::ctrl_c().await?;
        handle.shutdown().await?;
        Ok(())
    }
}
