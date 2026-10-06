# Local run (Podman)

## Prerequisites

- Rust 1.91+ (`rustup`)
- Rootless [Podman](https://podman.io/)
- `podman pull alpine:3.20`

## M1 proof

```bash
export TB_RUNTIME=podman
cargo run -p tb-cli -- echo-hi --image alpine:3.20
# prints: hi
```

## Two processes

```bash
export TB_STATE_DIR="$PWD/.tb-state"
export TB_RUNTIME=podman

# terminal 1
cargo run -p tb-node -- --state-dir "$TB_STATE_DIR"

# terminal 2
cargo run -p tb-gateway -- --state-dir "$TB_STATE_DIR" --bind 127.0.0.1:8741
# bearer is in .tb-state/bearer.json
curl -sS http://127.0.0.1:8741/health
```

Point an MCP client (Cursor, Claude, …) at `http://127.0.0.1:8741/mcp` with

```
Authorization: Bearer <token>
```

Then: `tb_info` → `tb_session_open` → `tb_run_create` → `tb_exec` `{argv:["echo","hi"]}`.

## Kill switch

```bash
touch "$TB_STATE_DIR/KILL"
# gateway /mcp → 503 {code: killed, ...}
rm "$TB_STATE_DIR/KILL"
```
