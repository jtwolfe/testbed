# testbed

Desktop testbed: Rust gateway + nodes over **iroh**, Streamable HTTP **MCP**, throwaway containers.

M1–M4 MVP. Design: [`docs/MCP-PLUGIN-DESIGN.md`](docs/MCP-PLUGIN-DESIGN.md) (primary) and [`docs/DESIGN.md`](docs/DESIGN.md) (§8–§9 iroh). Harmonics is **not** modified (identity/framing patterns copied). Remaining deltas: [`docs/GAPS.md`](docs/GAPS.md).

## Crates

| Crate | Role |
| --- | --- |
| `tb-proto` | ALPN `tb-node/1`, length-prefixed JSON frames, RPC types, persisted iroh keys |
| `tb-node` | Accept iroh, start throwaway Podman/Docker containers, exec/fs/proc/logs, reaper |
| `tb-gateway` | Loopback MCP (`rmcp` Streamable HTTP), 24h bearer, sessions, pin + dial the node |
| `tb-cli` | `tb node`, `tb gateway`, `tb echo-hi` |

Also: `images/`, `deploy/` (stubs), `docs/`.

## M1 proof

CI (GitHub Actions, Docker):

```bash
cargo test --workspace
cargo run -p tb-cli -- echo-hi --image alpine:3.20
```

Local Podman:

```bash
export TB_RUNTIME=podman
podman pull alpine:3.20
cargo run -p tb-cli -- echo-hi --image alpine:3.20
# => hi
```

See [docs/LOCAL.md](docs/LOCAL.md).

## MCP tools (`tb_`*)

`tb_info` and `tb_session_open` take no session. **Every other tool requires `session`.**

Session: `tb_info`, `tb_session_open`, `tb_session_status`, `tb_session_close`, `tb_session_await_approval` (refuses by default), `tb_nodes_list` (localhost + remote stub), `tb_cleanup`.  
Runs: `tb_run_create`, `tb_run_status`, `tb_run_list`, `tb_run_extend`, `tb_run_teardown`.  
In-run: `tb_exec`, `tb_fs_read` / `tb_fs_write` / `tb_fs_list`, `tb_proc_start` / `tb_proc_list` / `tb_proc_stop`, `tb_logs_read`, `tb_health`, `tb_port_list`, `tb_artifact_ingest` (git-on-create / url stub), `tb_test_run` (exec `cmd` or stub).

Errors are `{code,message,request_id}` with HTTP `X-Request-Id`. MCP writes fail-closed without a valid 24h bearer. Kill file → **503**. TTL reaper on sessions and runs.

Remote pool is a stub in `tb_info`. GPU lease is a stub ([docs/GPU.md](docs/GPU.md)).

## Isolation

Rootless Podman preferred (`TB_RUNTIME=podman`; Docker OK in CI). No Docker socket in jobs. No host mounts.

Defaults (enforced): **read-only rootfs**, tmpfs `/work` (1g, writable) + `/tmp` + `/run`, **network none**, pids 256, memory 512m, 1 CPU, runtime-volume disk refuse at 85% or <512 MiB free, image allow-list (`alpine:3.20` unless `TB_ALLOWED_IMAGES` is set). Egress requires a granted `net:egress` or `net:full` scope — sessions only get scopes the policy granted (`run` is auto-granted; approvals refuse by default).

## Docs

- [docs/ROADMAP.md](docs/ROADMAP.md)
- [docs/PROTOCOL.md](docs/PROTOCOL.md)
- [docs/LOCAL.md](docs/LOCAL.md)
- [docs/GPU.md](docs/GPU.md)
- [deploy/README.md](deploy/README.md) — systemd / pairing / relay stubs; **not deployed**
