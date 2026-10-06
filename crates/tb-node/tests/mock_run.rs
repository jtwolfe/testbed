use std::sync::Arc;

use tb_node::runtime::Engine;
use tb_node::state::NodeState;
use tb_proto::{NodeRequest, NodeResponse, RunSpec};

#[tokio::test]
async fn mock_create_exec_fs_teardown() {
    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(NodeState::new(Engine::Mock, dir.path().join("KILL")));
    let created = state
        .handle(NodeRequest::RunCreate {
            request_id: "1".into(),
            session: "s1".into(),
            spec: RunSpec::default(),
        })
        .await;
    let run_id = match created {
        NodeResponse::Ok { payload, .. } => payload["run_id"].as_str().unwrap().to_string(),
        NodeResponse::Err(e) => panic!("{e:?}"),
    };
    let exec = state
        .handle(NodeRequest::Exec {
            request_id: "2".into(),
            session: "s1".into(),
            run_id: run_id.clone(),
            argv: vec!["echo".into(), "hi".into()],
            cwd: None,
            timeout_ms: None,
        })
        .await;
    match exec {
        NodeResponse::Ok { payload, .. } => {
            assert_eq!(payload["stdout"].as_str().unwrap().trim(), "hi");
        }
        NodeResponse::Err(e) => panic!("{e:?}"),
    }
    let wr = state
        .handle(NodeRequest::FsWrite {
            request_id: "3".into(),
            session: "s1".into(),
            run_id: run_id.clone(),
            path: "note.txt".into(),
            content_b64: base64_std(b"hello"),
        })
        .await;
    assert!(matches!(wr, NodeResponse::Ok { .. }));
    let rd = state
        .handle(NodeRequest::FsRead {
            request_id: "4".into(),
            session: "s1".into(),
            run_id: run_id.clone(),
            path: "note.txt".into(),
        })
        .await;
    match rd {
        NodeResponse::Ok { payload, .. } => {
            assert_eq!(
                payload["content_b64"].as_str().unwrap(),
                base64_std(b"hello")
            );
        }
        NodeResponse::Err(e) => panic!("{e:?}"),
    }
    std::fs::write(dir.path().join("KILL"), "1").unwrap();
    let blocked = state
        .handle(NodeRequest::RunList {
            request_id: "5".into(),
            session: "s1".into(),
        })
        .await;
    match blocked {
        NodeResponse::Err(e) => assert_eq!(e.code, "killed"),
        NodeResponse::Ok { .. } => panic!("kill file should  block"),
    }
}

fn base64_std(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}
