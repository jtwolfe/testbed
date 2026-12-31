use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "tb-node", about = "Desktop testbed node (iroh + containers)")]
struct Args {
    /// Shared state directory (node + gateway identities and tickets).
    #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
    state_dir: PathBuf,

    /// Kill file. Presence makes the node refuse new work (HTTP/MCP 503 on gateway).
    #[arg(long, env = "TB_KILL_FILE")]
    kill_file: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let mut cfg = tb_node::NodeConfig::in_dir(&args.state_dir);
    if let Some(k) = args.kill_file {
        cfg.kill_file = k;
    }
    let node = tb_node::Node::start(cfg).await?;
    info!(ticket = %node.ticket, id = %node.id(), "node ready; ctrl-c to stop");
    tokio::signal::ctrl_c().await?;
    node.shutdown().await?;
    Ok(())
}
