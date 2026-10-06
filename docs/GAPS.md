# M1–M4 vs design: remaining gaps

Companion to [`DESIGN.md`](DESIGN.md) and [`MCP-PLUGIN-DESIGN.md`](MCP-PLUGIN-DESIGN.md). Thin-MVP delta only — not a promise to build M5+.

This document records the limitations of the prototype.

## Tools

- **Present:** `tb_info`, `tb_session_open` / `status` / `close` (close can teardown runs), `tb_session_await_approval` (**always approved**), `tb_nodes_list` (localhost + remote-pool stub), `tb_run_*`, `tb_exec`, `tb_fs_read`/`write`/`list`, `tb_proc_start`/`list`/`stop`, `tb_logs_read` (tail, **no follow/cursor**), `tb_health` (container running?), `tb_port_list` (usually empty), `tb_artifact_ingest` (git clone on `tb_run_create` if `work_git`; url/chunks **stub**), `tb_test_run` (exec `cmd` if given; JUnit/counts **stub**).
- **M4 design table, not built (later / stub):** `tb_node_info`, `tb_run_snapshot`, `tb_exec_async` / `tb_job_status`, PTY suite, `tb_fs_patch`/`delete`/`move`/`search`, `tb_proc_signal`, compose, `tb_logs_subscribe`, `tb_port_publish`, `tb_http`, `tb_health_wait`, `tb_port_expose_public`, GPU lease/queue tools, screenshots/GUI, `tb_artifact_fetch`/`upload_*`/`collect`/`get`, `tb_report_pr`, `tb_cleanup`, all `tb_admin_*`.
- No MCP resources (`testbed://instructions|policy|nodes`) or `testbed_quickstart` prompt. No `readOnlyHint` / `destructiveHint` annotations.

## Session / policy

- `tb_session_open` accepts `bot_name`, `project`, `purpose`, `requested_scopes`, `ttl_*` and stores them. **Always grants `["run"]`.** No policy table, no pending scopes, no node pinning, no idle-30m expiry, no token-family bind. `bot_name` is self-reported and unused for auth.
- Session ids are `s{uuid}`, not `ses_…`.

## Auth / HTTP

- **24h bearer** on MCP POSTs, fail-closed, loopback `127.0.0.1:8741`. `401` includes `WWW-Authenticate: Bearer` (no `resource_metadata` / OAuth AS — **M5**).
- `/healthz` and `/readyz` exist and skip the kill-file 503 (they still report `killed`).
- No public `mcp.<domain>`, no TLS, no admin UI.

## iroh / nodes

- ALPN `tb-node/1`, length-prefixed **JSON** (not CBOR), 1 MiB cap, mutual EndpointId pin, `presets::Minimal` (no n0 relay/discovery).
- **Localhost topology:** gateway **dials** the node via `node.ticket`. Design option A is the reverse (nodes dial a public gateway). No signed call envelope. Remote pool / pairing / self-hosted relay are **docs + scripts only**.

## Isolation / GPU / lifecycle

- Throwaway containers: labels `tb=1`/`tb.managed=1`, `--cap-drop ALL`, `no-new-privileges`, `--pids-limit 256`, 512m/1 CPU. No host mounts, no docker.sock.
- **Not applied:** read-only rootfs + tmpfs, network `none|egress|full`, image/git allow-lists, SSRF guard, disk watermark, nightly prune.
- GPU access is not implemented. Lease fields are placeholders.
- Default run TTL 1 h, session TTL 2 h, reaper ~5 s (design said 60 s). Kill file: gateway `/mcp` → 503; node refuses work and tears down runs.
- Audit is append-only **JSONL** (no SQLite, no hash chain, no `tb_admin_audit`).

## Deploy / CI / reuse

- `deploy/` systemd + pairing/relay stubs. **Not deployed.** No live VPS, DNS, or desk enrolment.
- CI: `cargo fmt`, `clippy -D warnings`, `cargo test` (real Docker `alpine:3.20`), documented `echo-hi`. Design M4 hello-world (fetch PR SHA → `cargo test` → JUnit → PR comment) is **not** an automated gate.
- `dialtone-core` is **not** a git dep; identity/frame patterns were copied so CI needs no private token.
