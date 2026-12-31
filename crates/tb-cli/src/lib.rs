use std::path::PathBuf;
use std::time::Duration;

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
        tmp = std::env::temp_dir().join(format!(
            "tb-echo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&tmp)?;
        tmp.clone()
    };

    let mut ncfg = NodeConfig::in_dir(&dir);
    ncfg.reaper_interval = Duration::from_secs(30);
    let node = Node::start(ncfg).await?;
    let gw = Gateway::start(GatewayConfig::in_dir(&dir)).await?;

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
            run_id: run_id.clone(),
            argv: vec!["echo".into(), "hi".into()],
            cwd: None,
            timeout_ms: Some(15_000),
        })
        .await?;
    let stdout = match exec {
        NodeResponse::Ok { payload, .. } => payload
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        NodeResponse::Err(e) => bail!("{e}"),
    };
    let _ = gw
        .client
        .rpc(&NodeRequest::RunTeardown {
            request_id: "echo-hi-down".into(),
            session: session.session,
            run_id,
        })
        .await;
    gw.shutdown().await;
    node.shutdown().await?;

    let trimmed = stdout.trim().to_string();
    if trimmed != "hi" {
        bail!("expected stdout 'hi', got {stdout:?}");
    }
    Ok(trimmed)
}
