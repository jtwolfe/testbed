use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(name = "tb", about = "Desktop testbed CLI")]
struct Args {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Run tb-node (iroh accept + containers).
    Node(tb_node::NodeArgs),
    /// Run tb-gateway (MCP on loopback).
    Gateway(tb_gateway::GatewayArgs),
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
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    match Args::parse().cmd {
        Cmd::Node(args) => args.run().await?,
        Cmd::Gateway(args) => args.run().await?,
        Cmd::EchoHi { state_dir, image } => {
            let out = tb_cli::echo_hi(state_dir, image).await?;
            println!("{out}");
        }
    }
    Ok(())
}
