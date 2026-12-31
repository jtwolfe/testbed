# Disposable local setup

Use a fresh Linux VM, a non-root account and a trusted image. Avoid machines with sensitive workloads. Install rustup with stable Rust, rustfmt and Clippy. Configure rootless Podman with cgroup support. Docker is the CI alternative and access to its daemon may grant host-level privileges. Use one engine consistently.

## Real smoke test

Start with no inherited Testbed overrides. For Docker, replace `podman` with `docker` in the export below. Run from the repository root.

```sh
umask 077
export TB_RUNTIME=podman TB_REQUIRE_CONTAINERS=1
"$TB_RUNTIME" info
"$TB_RUNTIME" pull docker.io/library/alpine:3.20
cargo run --locked -p tb-cli -- echo-hi --image alpine:3.20
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets -- --nocapture
```

The CLI should print `hi`. Without `TB_REQUIRE_CONTAINERS=1`, two real-runtime tests can return early. In a separate clean shell, `TB_RUNTIME=mock cargo run --locked -p tb-cli -- echo-hi` exercises local RPC only. It cannot demonstrate process execution or isolation.

## MCP over HTTP

For a separate experiment, use the same VM and account. In each terminal run `umask 077` and `export TB_STATE_DIR="$PWD/.tb-state" TB_RUNTIME=podman TB_REQUIRE_CONTAINERS=1` from the repository root. Use an empty private directory, never a shared or untrusted path. Start one pair only. Avoid running echo-hi against the same directory while the pair is live.

1. Run `cargo run --locked -p tb-cli -- node`. Wait for the ready message.
2. Run `cargo run --locked -p tb-cli -- gateway --bind 127.0.0.1:8741` in another terminal.
3. Check `curl -fsS http://127.0.0.1:8741/health` in a third terminal. This checks the gateway and kill switch, not container availability.
4. Configure a trusted Streamable HTTP client at `http://127.0.0.1:8741/mcp`. Send `Authorization: Bearer <token>` on every request using the token field from `$TB_STATE_DIR/bearer.json`. Keep it out of shell history, logs and source control.
5. Call `tb_info`, then `tb_session_open` with `{}`. Pass its session to `tb_run_create`. Pass both session and returned run_id to `tb_exec` with `argv` set to `["echo","hi"]`. Check exit code zero and stdout. Call `tb_session_close` with the session to remove its runs.

## Stop and inspect

Use Ctrl-C on the gateway then the node. For emergency refusal, create `$TB_STATE_DIR/KILL` with `touch`. Both commands also support the same explicit `--kill-file` or `TB_KILL_FILE`. The gateway returns 503 and the node reaper attempts cleanup. In-flight work can continue. Keep the file until cleanup is verified.

Inspect `"$TB_RUNTIME" ps -a --filter label=tb.managed=1` after shutdown or errors. Confirm ownership before removing any leftover container individually by ID. State contains private keys, bearer, tickets and audit records. A stored 24-hour bearer stays expired on restart. Start with fresh private state for a new experiment. Discard the VM when finished.
