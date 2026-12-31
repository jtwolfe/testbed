//! Local testbed node: iroh `tb-node/1` accept loop and throwaway containers.

pub mod endpoint;
pub mod protocol;
pub mod runtime;
pub mod state;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use iroh::protocol::Router;
use iroh::{Endpoint, EndpointId};
use tokio::sync::watch;
use tracing::info;

use crate::endpoint::{bind_endpoint, ticket_json};
use crate::protocol::NodeProtocol;
use crate::runtime::{detect_engine, Engine};
use crate::state::NodeState;
use tb_proto::{alpn, Identity};

#[derive(Clone, Debug)]
pub struct NodeConfig {
    pub state_dir: PathBuf,
    pub kill_file: PathBuf,
    pub engine: Option<Engine>,
    pub reaper_interval: Duration,
}

impl NodeConfig {
    pub fn in_dir(state_dir: impl Into<PathBuf>) -> Self {
        let state_dir = state_dir.into();
        let kill_file = state_dir.join("KILL");
        Self {
            state_dir,
            kill_file,
            engine: None,
            reaper_interval: Duration::from_secs(5),
        }
    }
}

pub struct Node {
    pub state: Arc<NodeState>,
    pub endpoint: Endpoint,
    pub router: Router,
    pub ticket: String,
    shutdown: watch::Sender<bool>,
}

impl Node {
    pub async fn start(config: NodeConfig) -> Result<Self> {
        std::fs::create_dir_all(&config.state_dir)?;
        let node_ident = Identity::load_or_create(config.state_dir.join("node"))?;
        let gw_ident = Identity::load_or_create(config.state_dir.join("gateway"))?;
        let pin = gw_ident.endpoint_id();

        let engine = match config.engine {
            Some(e) => e,
            None => detect_engine()?,
        };
        let state = Arc::new(NodeState::new(engine, config.kill_file.clone()));
        let endpoint = bind_endpoint(node_ident.secret.clone()).await?;
        let ticket = ticket_json(&endpoint)?;
        std::fs::write(config.state_dir.join("node.ticket"), &ticket)?;
        std::fs::write(config.state_dir.join("node.id"), endpoint.id().to_string())?;

        let proto = NodeProtocol {
            state: state.clone(),
            pin,
        };
        let router = Router::builder(endpoint.clone())
            .accept(alpn::ALPN, proto)
            .spawn();

        let (shutdown, rx) = watch::channel(false);
        state.spawn_reaper(config.reaper_interval, rx);

        info!(
            id = %endpoint.id(),
            pin = %pin,
            engine = %state.engine,
            "tb-node online"
        );

        Ok(Self {
            state,
            endpoint,
            router,
            ticket,
            shutdown,
        })
    }

    pub fn id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub async fn shutdown(self) -> Result<()> {
        let _ = self.shutdown.send(true);
        let stopped = self.router.shutdown().await;
        self.state.teardown_all().await?;
        stopped?;
        Ok(())
    }
}

#[derive(clap::Parser, Debug)]
#[command(name = "tb-node", about = "Desktop testbed node (iroh + containers)")]
pub struct NodeArgs {
    /// Shared state directory (node + gateway identities and tickets).
    #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
    state_dir: PathBuf,

    /// Kill file. Presence makes the node refuse new work (HTTP/MCP 503 on gateway).
    #[arg(long, env = "TB_KILL_FILE")]
    kill_file: Option<PathBuf>,
}

impl NodeArgs {
    pub async fn run(self) -> Result<()> {
        let mut cfg = NodeConfig::in_dir(&self.state_dir);
        if let Some(k) = self.kill_file {
            cfg.kill_file = k;
        }
        let node = Node::start(cfg).await?;
        info!(id = %node.id(), "node ready; ctrl-c to stop");
        tokio::signal::ctrl_c().await?;
        node.shutdown().await?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tb_proto::{NodeRequest, NodeResponse};

    #[tokio::test]
    async fn ping_local_without_iroh() {
        let engine = runtime::Engine::Mock;
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(NodeState::new(engine, dir.path().join("KILL")));
        let resp = state
            .handle(NodeRequest::Ping {
                request_id: "r1".into(),
            })
            .await;
        match resp {
            NodeResponse::Ok { request_id, .. } => assert_eq!(request_id, "r1"),
            NodeResponse::Err(e) => panic!("{e:?}"),
        }
    }
}
