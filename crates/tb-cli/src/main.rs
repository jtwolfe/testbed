use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use tracing::info;
use tracing_subscriber::EnvFilter;

use tb_gateway::{Gateway, GatewayConfig};
use tb_node::{Node, NodeConfig};

#[derive(Parser, Debug)]
#[command(name = "tb", about = "Desktop testbed CLI")]
struct Args {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Run tb-node (iroh accept + containers).
    Node {
        #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
        state_dir: PathBuf,
    },
    /// Run tb-gateway (MCP on loopback).
    Gateway {
        #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
        state_dir: PathBuf,
        #[arg(long, env = "TB_BIND", default_value = "127.0.0.1:8741")]
        bind: SocketAddr,
    },
    /// M1 proof: localhost gateway↔node over iroh runs `echo hi` in a throwaway container.
    EchoHi {
        #[arg(long, env = "TB_STATE_DIR")]
        state_dir: Option<PathBuf>,
        #[arg(long, default_value = "alpine:3.20")]
        image: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    match Args::parse().cmd {
        Cmd::Node { state_dir } => {
            let node = Node::start(NodeConfig::in_dir(state_dir)).await?;
            info!(id = %node.id(), "node ready");
            tokio::signal::ctrl_c().await?;
            node.shutdown().await?;
        }
        Cmd::Gateway { state_dir, bind } => {
            let mut cfg = GatewayConfig::in_dir(state_dir);
            cfg.bind = bind;
            let gw = Gateway::start(cfg).await?;
            let handle = gw.start_http(bind).await?;
            tokio::signal::ctrl_c().await?;
            handle.shutdown().await?;
        }
        Cmd::EchoHi { state_dir, image } => {
            let out = tb_cli::echo_hi(state_dir, image).await?;
            println!("{out}");
        }
    }
    Ok(())
}
