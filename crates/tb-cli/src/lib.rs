use std::path::PathBuf;

use anyhow::{bail, Result};

use tb_gateway::sessions::SessionOpen;
use tb_gateway::{Gateway, GatewayConfig};
use tb_node::{Node, NodeConfig};
use tb_proto::{NodeRequest, NodeResponse, RunSpec};

/// M1 proof: localhost gateway↔node over iroh runs `echo hi` in a throwaway container.
pub async fn echo_hi(state_dir: Option<PathBuf>, image: String) -> Result<String> {
    let tmp;
    let dir = if let Some(d) = state_dir {
        std::fs::create_dir_all(&d)?;
        d
    } else {
        tmp = tempfile::tempdir()?;
        tmp.path().to_owned()
    };

    let mut ncfg = NodeConfig::in_dir(&dir);
    if let Some(path) = std::env::var_os("TB_KILL_FILE") {
        ncfg.kill_file = path.into();
    }
    let node = Node::start(ncfg).await?;
    if node.state.engine == tb_node::runtime::Engine::Mock {
        eprintln!("Mock runtime only. No container was started.");
    }
    let result = run_echo(&dir, image).await;
    node.shutdown().await?;
    result
}

async fn run_echo(dir: &std::path::Path, image: String) -> Result<String> {
    let gw = Gateway::start(GatewayConfig::in_dir(dir)).await?;
    let result = execute(&gw, image).await;
    gw.shutdown().await;
    result
}

async fn execute(gw: &Gateway, image: String) -> Result<String> {
    let session = gw
        .sessions
        .open(SessionOpen {
            label: Some("echo-hi".into()),
            ttl_secs: Some(600),
            ..Default::default()
        })
        .await;
    let resp = gw
        .client
        .rpc(&NodeRequest::RunCreate {
            request_id: "echo-hi-create".into(),
            session: session.session.clone(),
            spec: RunSpec {
                image,
                ttl_secs: 120,
                ..Default::default()
            },
        })
        .await?;
    let run_id = match resp {
        NodeResponse::Ok { payload, .. } => payload
            .get("run_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("no run_id in {payload}"))?
            .to_string(),
        NodeResponse::Err(e) => bail!("{e}"),
    };
    let exec = gw
        .client
        .rpc(&NodeRequest::Exec {
            request_id: "echo-hi-exec".into(),
            session: session.session.clone(),
            run_id,
            argv: vec!["echo".into(), "hi".into()],
            cwd: None,
            timeout_ms: Some(15_000),
        })
        .await?;
    let stdout = match exec {
        NodeResponse::Ok { payload, .. } if payload["exit_code"] != 0 => bail!("echo failed"),
        NodeResponse::Ok { payload, .. } => payload
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        NodeResponse::Err(e) => bail!("{e}"),
    };
    // Node shutdown removes all runs, including after an RPC error.
    let trimmed = stdout.trim().to_string();
    if trimmed != "hi" {
        bail!("expected stdout 'hi', got {stdout:?}");
    }
    Ok(trimmed)
}
