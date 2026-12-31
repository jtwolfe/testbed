# Protocol

## iroh

- ALPN: `tb-node/1`
- Frame: `u32be length || bytes[length]`, cap 1 MiB (harmonics `dialtone-core` layout).
- Payload: JSON `NodeRequest` / `NodeResponse` (`tb-proto`).
- Mutual pin: gateway and node persist `SecretKey` under `$TB_STATE_DIR/{node,gateway}/secret.key`. Each side pins the other's `EndpointId`. Mismatch closes the QUIC connection.
- Ticket: `$TB_STATE_DIR/node.ticket` is `serde_json` of `iroh::EndpointAddr`. Localhost uses `Endpoint::builder(presets::Minimal)` (crypto provider, no n0 relay).

## MCP

- Official `rmcp` Streamable HTTP at `http://127.0.0.1:8741/mcp` (loopback only).
- Unauthenticated `GET /healthz` and `/readyz` (also `/health`).
- Tools are prefixed `tb_`.
- Required `session` from `tb_session_open` on every tool except `tb_info` and `tb_session_open`.
- Errors: `{code,message,request_id}` plus `X-Request-Id` on HTTP.
- Unauthenticated MCP request → `401` + `WWW-Authenticate: Bearer`.

## Auth / kill / reaper

- Bearer, 24h TTL, file `$TB_STATE_DIR/bearer.json` or `TB_BEARER_TOKEN`. Required on all MCP methods. An environment override is persisted on startup.
- Kill file (`TB_KILL_FILE` or `$TB_STATE_DIR/KILL`): node refuses work; gateway `/mcp` returns **503**.
- Sessions (default maximum 2 h) and runs (default 1 h) are reaped about every 5s. Sessions also expire after **30 min idle** (`TB_IDLE_TTL_SECS`).

## Isolation

- Rootless Podman preferred (`TB_RUNTIME=podman`). Docker is used in GHA.
- No Docker socket in jobs. No host mounts (writable `/work` is tmpfs).
- Container flags: `--label tb=1` / `tb.managed=1`, `--cap-drop ALL`, `no-new-privileges`, `--read-only`, `--network none` (unless a granted `net:*` scope allows egress/full), `--pids-limit 256`, `--memory 512m`, `--cpus 1`.
- tmpfs: `/tmp` 64m (noexec), `/run` 16m, `/work` 1g (exec). Disk watermark uses `TB_DISK_WATERMARK_PATH`, otherwise the runtime graph root with a fallback to the kill file’s parent directory: refuse at 85% used or <512 MiB free. CI sets `TB_DISK_WATERMARK_PCT=98`.
- Image allow-list fail-closed (default `alpine:3.20`; `TB_ALLOWED_IMAGES` comma list).
- Default image `alpine:3.20`. Workdir `/work`.
