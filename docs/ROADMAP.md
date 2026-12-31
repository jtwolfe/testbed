# Testbed roadmap

Primary design is in-repo: [`MCP-PLUGIN-DESIGN.md`](MCP-PLUGIN-DESIGN.md) (plugin/tools/milestones) and [`DESIGN.md`](DESIGN.md) (options research; §8–§9 iroh). `MCP-LANDSCAPE.md` was not provided. M1–M4 is a thin slice of those tables, not the full v1 tool surface.

## Landed (this repo)

| Milestone | Status | What |
| --- | --- | --- |
| **M1** | code + CI | Workspace, `tb-proto` framing, `tb-node` throwaway containers, `tb-gateway` ↔ node over iroh `tb-node/1` with mutual key pinning, `echo hi` proof (CI Docker + local Podman CLI). |
| **M2** | docs/scripts only | `deploy/` systemd units, install script, relay/pairing stubs. No live VPS. |
| **M3** | implemented, not deployed | 24h bearer on the gateway, fail-closed on MCP writes, loopback bind. |
| **M4** | local node tools | Session/run/exec/fs/proc/logs/health/ports + thin `tb_nodes_list` / `tb_test_run`. Remote pool stub. Audit + kill file + TTL/idle reaper. `tb_session_await_approval` refuses by default. `tb_cleanup`. GPU lease stubs. Artifacts: git clone into `/work` when possible, else stub. Remaining design-table tools: [`GAPS.md`](GAPS.md). |
| **Isolation / policy (stacked)** | code + CI | Read-only rootfs + tmpfs `/work`, network default none, image allow-list, CPU/mem/pids/disk watermarks, granted-scopes-only policy with audited denials. |

## Out of scope (do not pretend these work)

- **M5+** OAuth, admin UI
- Real VPS / physical desk pairing
- Remote virtualization infrastructure
- Full per-bot policy table / push approvals (in-protocol grant/deny + refuse-by-default is in)
- Real GPU images (M7)
- Modifying harmonics

## Deferred work

1. Point `deploy/` at a real box; replace 24h bearer with harmonics grants / pairing.
2. Wire `dialtone-core` (pinned SHA) if the private dep is acceptable in CI.
3. Remote node pool, desk pairing, GPU images (`docs/GPU.md`).
4. Approval UX (`tb_session_await_approval` refuses; needs admin/push to grant pending scopes).
