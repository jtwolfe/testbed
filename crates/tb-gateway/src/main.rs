use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "tb-gateway", about = "Desktop testbed MCP gateway")]
struct Args {
    #[arg(long, env = "TB_STATE_DIR", default_value = ".tb-state")]
    state_dir: PathBuf,
    #[arg(long, env = "TB_BIND", default_value = "127.0.0.1:8741")]
    bind: SocketAddr,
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
    let mut cfg = tb_gateway::GatewayConfig::in_dir(&args.state_dir);
    cfg.bind = args.bind;
    if let Some(k) = args.kill_file {
        cfg.kill_file = k;
    }
    let gw = tb_gateway::Gateway::start(cfg).await?;
    info!(
        token_file = %gw.config.state_dir.join("bearer.json").display(),
        "24h bearer written; Authorization: Bearer <token> required on MCP writes"
    );
    let handle = gw.start_http(args.bind).await?;
    info!(addr = %handle.local, "mcp at http://{}/mcp", handle.local);
    tokio::signal::ctrl_c().await?;
    handle.shutdown().await?;
    Ok(())
}
