# Testbed roadmap

Historical design sources were maintained separately.

## Landed (this repo)

| Milestone | Status | What |
| --- | --- | --- |
| **M1** | code + CI | Workspace, `tb-proto` framing, `tb-node` throwaway containers, `tb-gateway` ↔ node over iroh `tb-node/1` with mutual key pinning, `echo hi` proof (CI Docker + local Podman CLI). |
| **M2** | docs/scripts only | `deploy/` systemd units, install script, relay/pairing stubs. No live VPS. |
| **M3** | implemented, not deployed | 24h bearer on the gateway, fail-closed on MCP writes, loopback bind. |
| **M4** | local node tools | Session/run/exec/fs/proc/logs/health/ports. Remote pool stub. Audit + kill file + TTL reaper. `tb_session_await_approval` stubs approved. GPU lease stubs. Artifacts: git clone into `/work` when possible, else stub. |

## Out of scope (do not pretend these work)

- **M5+** OAuth, admin UI
- Real VPS / physical desk pairing
- Remote virtualization infrastructure
- Full policy / push approvals
- Real GPU images (M7)
- Modifying harmonics

## Deferred work

1. Point `deploy/` at a real box; replace 24h bearer with harmonics grants / pairing.
2. Wire `dialtone-core` (pinned SHA) if the private dep is acceptable in CI.
3. Remote node pool, desk pairing, GPU images (`docs/GPU.md`).
4. Approval UX (`tb_session_await_approval` is a stub).
