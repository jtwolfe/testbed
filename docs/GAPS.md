# M1–M4 vs design: remaining gaps

Companion to [`DESIGN.md`](DESIGN.md) and [`MCP-PLUGIN-DESIGN.md`](MCP-PLUGIN-DESIGN.md). Thin-MVP delta only — not a promise to build M5+.

This document records the limitations of the prototype.

## Tools

- **Present:** `tb_info`, `tb_session_open` / `status` / `close` (close can teardown runs), `tb_session_await_approval` (**refuses by default**; no auto-approve), `tb_nodes_list` (localhost + remote-pool stub), `tb_run_*`, `tb_exec`, `tb_fs_read`/`write`/`list`, `tb_proc_start`/`list`/`stop`, `tb_logs_read` (tail, **no follow/cursor**), `tb_health` (container running?), `tb_port_list` (usually empty), `tb_artifact_ingest` (git clone on `tb_run_create` if `work_git`; url/chunks **stub**), `tb_test_run` (exec `cmd` if given; JUnit/counts **stub**), `tb_cleanup` (tears down the session's runs; GPU leases still stub so `leases_released=0`).
- **M4 design table, not built (later / stub):** `tb_node_info`, `tb_run_snapshot`, `tb_exec_async` / `tb_job_status`, PTY suite, `tb_fs_patch`/`delete`/`move`/`search`, `tb_proc_signal`, compose, `tb_logs_subscribe`, `tb_port_publish`, `tb_http`, `tb_health_wait`, `tb_port_expose_public`, GPU lease/queue tools, screenshots/GUI, `tb_artifact_fetch`/`upload_*`/`collect`/`get`, `tb_report_pr`, all `tb_admin_*`.
- No MCP resources (`testbed://instructions|policy|nodes`) or `testbed_quickstart` prompt. No `readOnlyHint` / `destructiveHint` annotations.

## Session / policy

- **Closed (this slice):** `tb_session_open` evaluates requested scopes. A session **only receives granted scopes** (`run` is auto-granted). Elevated known scopes (`net:egress`, `net:full`, `gpu`, …) stay **pending**. `host` / `admin` / unknown scopes are **denied** and written to the audit JSONL. Tools that need a scope (`network=egress|full`, `gpu:true`) fail closed if it is not granted. Idle timeout **30 min** (override `TB_IDLE_TTL_SECS`) plus absolute TTL (default 2 h). `tb_session_await_approval` **always denies** (no auto-approve; no admin approval path yet).
- Per-client policies and interactive approvals are outside this prototype. Client labels are self-reported.
- Session ids are `s{uuid}`, not `ses_…`.

## Auth / HTTP

- **24h bearer** on MCP POSTs, fail-closed, loopback `127.0.0.1:8741`. `401` includes `WWW-Authenticate: Bearer` (no `resource_metadata` / OAuth AS — **M5**).
- `/healthz` and `/readyz` exist and skip the kill-file 503 (they still report `killed`).
- No public `mcp.<domain>`, no TLS, no admin UI.

## iroh / nodes

- ALPN `tb-node/1`, length-prefixed **JSON** (not CBOR), 1 MiB cap, mutual EndpointId pin, `presets::Minimal` (no n0 relay/discovery).
- **Localhost topology:** gateway **dials** the node via `node.ticket`. Design option A is the reverse (nodes dial a public gateway). No signed call envelope. Remote pool / pairing / self-hosted relay are **docs + scripts only**.

## Isolation / GPU / lifecycle

- **Closed (this slice):** throwaway containers with labels `tb=1`/`tb.managed=1`, `--cap-drop ALL`, `no-new-privileges`, **read-only rootfs**, tmpfs `/tmp` + `/run` + writable `/work` (no host mounts, no docker.sock). **Network default `none`**; `egress`/`full` only when a granted `net:*` scope allows it (LAN-block nftables for egress is still later). **Image allow-list** fail-closed (`alpine:3.20` default; `TB_ALLOWED_IMAGES` replaces the list). Enforced watermarks/limits: **pids 256**, **memory 512m**, **cpus 1**, `/work` tmpfs **1g**, `/tmp` tmpfs **64m**, runtime-volume disk refuse at **85% used or <512 MiB free** (path = container graph root / `TB_DISK_WATERMARK_PATH` / state dir; `TB_DISK_WATERMARK_PCT`, `TB_DISK_MIN_FREE_MB`; CI uses 98% because GHA images sit ~87% full).
- **Still later:** git URL allow-list, SSRF guard, nightly prune, byte accounting on cleanup, digest-pinned GHCR images.
- GPU access is not implemented. Lease fields are placeholders.
- Default run TTL 1 h, session TTL 2 h, idle 30 min, reaper ~5 s (design said 60 s). Kill file: gateway `/mcp` → 503; node refuses work and tears down runs.
- Audit is append-only **JSONL** (no SQLite, no hash chain, no `tb_admin_audit`). Scope denials are recorded.

## Deploy / CI / reuse

- `deploy/` systemd + pairing/relay stubs. **Not deployed.** No live VPS, DNS, or desk enrolment.
- CI: `cargo fmt`, `clippy -D warnings`, `cargo test` (real Docker `alpine:3.20`), documented `echo-hi`, plus isolation tests (no-network + no-rootfs-write). Isolation tests skip-or-fail if the runner has no container runtime (`TB_REQUIRE_CONTAINERS=1` fails closed). Design M4 hello-world (fetch PR SHA → `cargo test` → JUnit → PR comment) is **not** an automated gate.
- `dialtone-core` is **not** a git dep; identity/frame patterns were copied so CI needs no private token.
