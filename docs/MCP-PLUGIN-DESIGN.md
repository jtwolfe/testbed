# MCP tool map

All MCP requests need the bearer. Only `tb_info` and `tb_session_open` omit the application session. Use MCP tools/list for parameter schemas.

| Area | Behavior |
| --- | --- |
| Sessions | `tb_session_status` checks the session. `tb_session_close` requests cleanup by default. `tb_session_await_approval` cannot grant elevated scopes. |
| Inventory | `tb_nodes_list` describes the configured node. The remote pool is a placeholder. `tb_info` reads gateway settings, which can differ from node enforcement. |
| Runs | `tb_run_create`, `tb_run_status`, `tb_run_list`, `tb_run_extend`, `tb_run_teardown`. `tb_cleanup` removes this session's runs without closing the session. |
| Commands | `tb_exec` runs argv. `tb_test_run` summarizes one command's exit status or returns a stub without cmd. There is no framework integration or JUnit parsing. |
| Files | `tb_fs_read`, `tb_fs_write`, `tb_fs_list` use paths under /work or /tmp. Reads pass through text conversion. Avoid binary round trips. |
| Processes | `tb_proc_start`, `tb_proc_list`, `tb_proc_stop`, `tb_logs_read`. Tracking is best effort. `tb_health` checks container state. `tb_port_list` does not publish ports. |
| Artifacts | `tb_artifact_ingest` is a compatibility stub. Only create-time work_git attempts a clone. Check the artifact status. The default image lacks git and networking is disabled. URL downloads are unimplemented. |

See [limitations](GAPS.md) before use.
