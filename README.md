# Testbed

**Retired experiment.** This Rust workspace demonstrates one local MCP gateway running commands in disposable containers on a single node. Use a disposable Linux VM with trusted inputs. Keep the gateway private and never forward its port.

## Try the command line

Install stable Rust with rustup and configure rootless Podman with working resource limits. From the repository root, in a fresh shell with no existing Testbed state or credential overrides, run

```sh
podman pull docker.io/library/alpine:3.20
TB_RUNTIME=podman TB_REQUIRE_CONTAINERS=1 cargo run --locked -p tb-cli -- echo-hi --image alpine:3.20
```

Expect `hi`. This starts a temporary node and gateway, uses iroh RPC directly and removes the run during node shutdown. It skips the MCP HTTP layer. The [local guide](docs/LOCAL.md) covers Docker, two processes, verification and cleanup.

## What survived

- `tb-cli` provides `tb node`, `tb gateway` and `tb echo-hi`. The standalone binaries share the first two commands' options and startup code.
- `tb-gateway` serves Streamable HTTP MCP on loopback. It checks the bearer and session policy, then connects to the node.
- `tb-node` owns container execution, run ownership checks, image policy and expiry. The mock engine simulates selected responses without isolation.
- `tb-proto` defines the [wire protocol](docs/PROTOCOL.md). Framing and identity follow harmonics.

Read the [design](docs/DESIGN.md), [tool map](docs/MCP-PLUGIN-DESIGN.md) and [limitations](docs/GAPS.md) before experimenting. The [deployment examples](deploy/README.md) are historical stubs.
