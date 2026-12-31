//! Prove the sandbox cannot open a network connection or write the rootfs
//! when those are not allowed. Uses a real container when Docker/Podman is
//! available (same skip-or-fail pattern as echo-hi CI).

use std::time::{SystemTime, UNIX_EPOCH};

use tb_node::runtime::{require_real_runtime, Runtime};
use tb_node::state::NodeState;
use tb_proto::policy::{image_allowed, IsolationConfig, IsolationLimits};
use tb_proto::{NodeRequest, NodeResponse, RunSpec};

fn unique_name(prefix: &str) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{prefix}-{}-{ms}", std::process::id())
}

#[tokio::test]
async fn sandbox_denies_network_and_rootfs_write() {
    let Some(engine) = require_real_runtime() else {
        eprintln!("skipping sandbox isolation: no container runtime");
        return;
    };
    let rt = Runtime::new(engine);
    let name = unique_name("tb-iso");
    let spec = RunSpec {
        image: "alpine:3.20".into(),
        ttl_secs: 120,
        ..Default::default()
    };
    // Honor TB_DISK_WATERMARK_PCT / TB_DISK_MIN_FREE_MB (CI sets 98% so GHA's
    // pre-filled graph root does not skip the real-container proof).
    let limits = IsolationLimits::from_env();
    rt.create_container(&name, &spec, &limits)
        .await
        .expect("create isolated alpine container (pull alpine:3.20 in CI)");

    let work = rt
        .exec(
            &name,
            &[
                "sh".into(),
                "-c".into(),
                "echo ok > /work/tb-ok && cat /work/tb-ok".into(),
            ],
            None,
            Some(std::time::Duration::from_secs(15)),
        )
        .await
        .expect("exec /work write");
    assert_eq!(work.exit_code, 0, "writable /work: {}", work.stderr);
    assert_eq!(work.stdout.trim(), "ok");

    let rootfs = rt
        .exec(
            &name,
            &[
                "sh".into(),
                "-c".into(),
                "echo pwned > /etc/tb-isolation-test".into(),
            ],
            None,
            Some(std::time::Duration::from_secs(15)),
        )
        .await
        .expect("exec rootfs write");
    assert_ne!(
        rootfs.exit_code, 0,
        "rootfs write must fail; stdout={} stderr={}",
        rootfs.stdout, rootfs.stderr
    );
    let combined = format!("{}{}", rootfs.stdout, rootfs.stderr).to_ascii_lowercase();
    assert!(
        combined.contains("read-only") || combined.contains("erofs") || rootfs.exit_code != 0,
        "expected read-only rootfs error, got {combined:?}"
    );

    let ifaces = rt
        .exec(
            &name,
            &["sh".into(), "-c".into(), "ls -1 /sys/class/net".into()],
            None,
            Some(std::time::Duration::from_secs(15)),
        )
        .await
        .expect("list netifs");
    let nets: Vec<&str> = ifaces
        .stdout
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    assert_eq!(
        nets,
        vec!["lo"],
        "network none must expose only lo, got {nets:?}"
    );

    let net = rt
        .exec(
            &name,
            &[
                "sh".into(),
                "-c".into(),
                "wget -T 2 -O /dev/null http://1.1.1.1/ ; echo EXIT:$?".into(),
            ],
            None,
            Some(std::time::Duration::from_secs(15)),
        )
        .await
        .expect("wget probe");
    let net_out = format!("{}{}", net.stdout, net.stderr).to_ascii_lowercase();
    assert!(
        !net_out.contains("exit:0") || net.exit_code != 0,
        "sandbox must not open an outbound connection: {net_out}"
    );
    assert!(
        net_out.contains("network")
            || net_out.contains("bad address")
            || net_out.contains("can't connect")
            || net_out.contains("unreachable")
            || net_out.contains("wget:")
            || net.exit_code != 0,
        "expected a network failure, got {net_out}"
    );

    let _ = rt.remove_container(&name).await;
}

#[tokio::test]
async fn node_refuses_non_allowlisted_image() {
    let dir = tempfile::tempdir().unwrap();
    let state = NodeState::with_isolation(
        tb_node::runtime::Engine::Mock,
        dir.path().join("KILL"),
        IsolationConfig {
            allowed_images: vec!["alpine:3.20".into()],
            limits: IsolationLimits::default(),
        },
    );
    assert!(!image_allowed(
        "not-allowlisted.example/evil:latest",
        &state.isolation.allowed_images
    ));
    let resp = state
        .handle(NodeRequest::RunCreate {
            request_id: "img".into(),
            session: "s1".into(),
            spec: RunSpec {
                image: "not-allowlisted.example/evil:latest".into(),
                ..Default::default()
            },
        })
        .await;
    match resp {
        NodeResponse::Err(e) => {
            assert_eq!(e.code, "forbidden");
            assert!(e.message.contains("allow-list"));
        }
        NodeResponse::Ok { payload, .. } => panic!("expected deny, got {payload}"),
    }
}
