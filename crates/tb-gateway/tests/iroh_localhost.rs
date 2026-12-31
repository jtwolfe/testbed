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

#[tokio::test]
async fn loopback_and_bearer_gate_all_mcp_methods() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = NodeConfig::in_dir(dir.path());
    cfg.engine = Some(Engine::Mock);
    let node = Node::start(cfg).await.unwrap();
    let gw = Gateway::start(GatewayConfig::in_dir(dir.path()))
        .await
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(dir.path().join("bearer.json")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    }
    assert!(gw
        .clone()
        .start_http("0.0.0.0:0".parse().unwrap())
        .await
        .is_err());
    let handle = gw.start_http("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("http://{}/mcp", handle.local);
    for method in [
        reqwest::Method::GET,
        reqwest::Method::POST,
        reqwest::Method::DELETE,
    ] {
        assert_eq!(
            client.request(method, &url).send().await.unwrap().status(),
            401
        );
    }
    std::fs::write(dir.path().join("KILL"), "").unwrap();
    assert_eq!(client.post(url).send().await.unwrap().status(), 503);
    handle.shutdown().await.unwrap();
    node.shutdown().await.unwrap();
}
