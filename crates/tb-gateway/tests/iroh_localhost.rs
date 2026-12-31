//! Gateway talks to a local node over iroh (mock runtime, no daemon).

use std::time::Duration;

use tb_gateway::sessions::SessionOpen;
use tb_gateway::{Gateway, GatewayConfig};
use tb_node::runtime::Engine;
use tb_node::{Node, NodeConfig};
use tb_proto::{NodeRequest, NodeResponse, RunSpec};

#[tokio::test]
async fn gateway_pings_and_echoes_via_iroh() {
    let dir = tempfile::tempdir().unwrap();
    let mut ncfg = NodeConfig::in_dir(dir.path());
    ncfg.engine = Some(Engine::Mock);
    ncfg.reaper_interval = Duration::from_secs(30);
    let node = Node::start(ncfg).await.expect("node");
    let gw = Gateway::start(GatewayConfig::in_dir(dir.path()))
        .await
        .expect("gateway");

    let ping = gw
        .client
        .rpc(&NodeRequest::Ping {
            request_id: "t-ping".into(),
        })
        .await
        .expect("ping");
    match ping {
        NodeResponse::Ok { payload, .. } => assert_eq!(payload["pong"], true),
        NodeResponse::Err(e) => panic!("{e:?}"),
    }

    let session = gw
        .sessions
        .open(SessionOpen {
            label: Some("iroh".into()),
            ttl_secs: Some(120),
            ..Default::default()
        })
        .await;
    let created = gw
        .client
        .rpc(&NodeRequest::RunCreate {
            request_id: "t-create".into(),
            session: session.session.clone(),
            spec: RunSpec::default(),
        })
        .await
        .expect("create");
    let run_id = match created {
        NodeResponse::Ok { payload, .. } => payload["run_id"].as_str().unwrap().to_string(),
        NodeResponse::Err(e) => panic!("{e:?}"),
    };
    let exec = gw
        .client
        .rpc(&NodeRequest::Exec {
            request_id: "t-exec".into(),
            session: session.session.clone(),
            run_id,
            argv: vec!["echo".into(), "hi".into()],
            cwd: None,
            timeout_ms: None,
        })
        .await
        .expect("exec");
    match exec {
        NodeResponse::Ok { payload, .. } => {
            assert_eq!(payload["stdout"].as_str().unwrap().trim(), "hi");
        }
        NodeResponse::Err(e) => panic!("{e:?}"),
    }

    let cleaned = gw
        .client
        .rpc(&NodeRequest::Cleanup {
            request_id: "t-cleanup".into(),
            session: session.session.clone(),
        })
        .await
        .expect("cleanup");
    match cleaned {
        NodeResponse::Ok { payload, .. } => {
            assert_eq!(payload["runs_removed"].as_u64().unwrap(), 1);
        }
        NodeResponse::Err(e) => panic!("{e:?}"),
    }
    let denied = gw
        .client
        .rpc(&NodeRequest::RunCreate {
            request_id: "t-deny-image".into(),
            session: session.session,
            spec: RunSpec {
                image: "not-allowlisted.example/evil:latest".into(),
                ..Default::default()
            },
        })
        .await
        .expect("deny image");
    match denied {
        NodeResponse::Err(e) => assert_eq!(e.code, "forbidden"),
        NodeResponse::Ok { payload, .. } => panic!("allow-list should fail closed: {payload}"),
    }

    gw.shutdown().await;
    node.shutdown().await.expect("shutdown");
}
