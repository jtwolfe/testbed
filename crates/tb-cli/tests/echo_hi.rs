//! M1: prove localhost gateway+node can run `echo hi` in a container.
//! CI sets TB_REQUIRE_CONTAINERS=1 so this fails closed without a runtime.

#[tokio::test]
async fn echo_hi_via_localhost_iroh() {
    if tb_node::runtime::detect_engine().is_err() {
        if std::env::var("TB_REQUIRE_CONTAINERS").ok().as_deref() == Some("1") {
            panic!("TB_REQUIRE_CONTAINERS=1 but no podman/docker");
        }
        eprintln!("skipping echo_hi: no container runtime");
        return;
    }
    let out = tb_cli::echo_hi(None, "alpine:3.20".into())
        .await
        .expect("echo hi");
    assert_eq!(out, "hi");
}
