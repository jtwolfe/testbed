use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars, tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::sessions::SessionOpen;
use crate::Gateway;
use tb_proto::error::{ErrorBody, ErrorCode};
use tb_proto::policy::{
    allowed_images_from_env, await_approval_decision, image_allowed, IsolationLimits, NetworkMode,
};
use tb_proto::{NodeRequest, NodeResponse, RunSpec};

#[derive(Clone)]
pub struct TestbedMcp {
    gw: Gateway,
    tool_router: ToolRouter<Self>,
}

impl TestbedMcp {
    pub fn new(gw: Gateway) -> Self {
        Self {
            gw,
            tool_router: Self::tool_router(),
        }
    }

    fn rid() -> String {
        Uuid::new_v4().to_string()
    }

    fn ok_json(v: Value) -> Result<CallToolResult, McpError> {
        Ok(CallToolResult::success(vec![Content::text(v.to_string())]))
    }

    fn err(e: ErrorBody) -> Result<CallToolResult, McpError> {
        let body = serde_json::to_string(&e).unwrap_or_else(|_| e.to_string());
        Ok(CallToolResult::error(vec![Content::text(body)]))
    }

    async fn require_session(
        &self,
        session: &str,
        rid: &str,
    ) -> Result<tb_proto::SessionInfo, ErrorBody> {
        self.gw.sessions.get(session, rid).await
    }

    fn deny(
        &self,
        rid: &str,
        tool: &str,
        session: Option<&str>,
        reason: &str,
        extra: Value,
    ) -> Result<CallToolResult, McpError> {
        self.gw.audit.record(
            rid,
            tool,
            session,
            json!({"denied": true, "reason": reason, "detail": extra}),
        );
        Self::err(ErrorBody::new(ErrorCode::FORBIDDEN, reason, rid))
    }

    async fn rpc(&self, req: NodeRequest) -> Result<CallToolResult, McpError> {
        let rid = req.request_id().to_string();
        let session = req.session().map(|s| s.to_string());
        if let Some(s) = &session {
            if let Err(e) = self.require_session(s, &rid).await {
                self.gw
                    .audit
                    .record(&rid, req_op_name(&req), Some(s), json!({"error": e.code}));
                return Self::err(e);
            }
        }
        self.gw.audit.record(
            &rid,
            req_op_name(&req),
            session.as_deref(),
            json!({"forward": true}),
        );
        match self.gw.client.rpc(&req).await {
            Ok(NodeResponse::Ok { payload, .. }) => Self::ok_json(payload),
            Ok(NodeResponse::Err(e)) => Self::err(e),
            Err(e) => Self::err(ErrorBody::new("unavailable", e.to_string(), rid)),
        }
    }
}

fn req_op_name(req: &NodeRequest) -> &'static str {
    match req {
        NodeRequest::Ping { .. } => "ping",
        NodeRequest::RunCreate { .. } => "tb_run_create",
        NodeRequest::RunStatus { .. } => "tb_run_status",
        NodeRequest::RunList { .. } => "tb_run_list",
        NodeRequest::RunExtend { .. } => "tb_run_extend",
        NodeRequest::RunTeardown { .. } => "tb_run_teardown",
        NodeRequest::Cleanup { .. } => "tb_cleanup",
        NodeRequest::Exec { .. } => "tb_exec",
        NodeRequest::FsRead { .. } => "tb_fs_read",
        NodeRequest::FsWrite { .. } => "tb_fs_write",
        NodeRequest::FsList { .. } => "tb_fs_list",
        NodeRequest::ProcStart { .. } => "tb_proc_start",
        NodeRequest::ProcList { .. } => "tb_proc_list",
        NodeRequest::ProcStop { .. } => "tb_proc_stop",
        NodeRequest::LogsRead { .. } => "tb_logs_read",
        NodeRequest::Health { .. } => "tb_health",
        NodeRequest::PortList { .. } => "tb_port_list",
    }
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct EmptyArgs {}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionOpenArgs {
    pub label: Option<String>,
    pub bot_name: Option<String>,
    pub project: Option<String>,
    pub purpose: Option<String>,
    pub requested_scopes: Option<Vec<String>>,
    pub ttl_secs: Option<u64>,
    pub ttl_minutes: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionArgs {
    pub session: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct SessionCloseArgs {
    pub session: String,
    pub teardown_runs: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct TestRunArgs {
    pub session: String,
    pub run_id: String,
    pub framework: Option<String>,
    pub cmd: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RunCreateArgs {
    pub session: String,
    pub image: Option<String>,
    pub ttl_secs: Option<u64>,
    pub work_git: Option<String>,
    pub work_url: Option<String>,
    pub gpu: Option<bool>,
    /// `none` (default) | `egress` | `full`. Egress/full need a granted net scope.
    pub network: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct CleanupArgs {
    pub session: String,
    /// `session` (default) or `mine` — both tear down this session's runs in MVP.
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RunIdArgs {
    pub session: String,
    pub run_id: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct RunExtendArgs {
    pub session: String,
    pub run_id: String,
    pub ttl_secs: u64,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ExecArgs {
    pub session: String,
    pub run_id: String,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct FsPathArgs {
    pub session: String,
    pub run_id: String,
    pub path: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct FsWriteArgs {
    pub session: String,
    pub run_id: String,
    pub path: String,
    pub content_b64: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ProcStartArgs {
    pub session: String,
    pub run_id: String,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ProcStopArgs {
    pub session: String,
    pub run_id: String,
    pub proc_id: String,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct LogsArgs {
    pub session: String,
    pub run_id: String,
    pub proc_id: Option<String>,
    pub tail: Option<u32>,
}

#[tool_router]
impl TestbedMcp {
    #[tool(description = "Testbed info: local node, stub remote pool, ALPN, kill/auth status")]
    async fn tb_info(&self) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        self.gw.audit.record(&rid, "tb_info", None, json!({}));
        let limits = IsolationLimits::from_env();
        Self::ok_json(json!({
            "request_id": rid,
            "name": "testbed",
            "milestones": ["M1", "M2", "M3", "M4"],
            "alpn": "tb-node/1",
            "bind": "loopback",
            "killed": self.gw.config.kill_file.exists(),
            "nodes": [
                {"id": self.gw.node_id, "kind": "localhost-iroh", "status": "up"},
                {"id": "remote-pool", "kind": "pool", "status": "stub", "note": "M5+"}
            ],
            "auth": {"kind": "bearer-24h", "expired": self.gw.bearer.expired()},
            "isolation": {
                "read_only_rootfs": true,
                "writable": ["/work", "/tmp", "/run"],
                "network_default": "none",
                "pids_limit": limits.pids,
                "memory": limits.memory,
                "cpus": limits.cpus,
                "work_tmpfs": limits.work_tmpfs,
                "tmp_tmpfs": limits.tmp_tmpfs,
                "disk_watermark_pct": limits.disk_watermark_pct,
                "disk_min_free_mb": limits.disk_min_free_bytes / (1024 * 1024),
                "disk_watermark_path": "TB_DISK_WATERMARK_PATH or container graph root or state dir",
                "allowed_images": allowed_images_from_env(),
            },
            "session_ttl_secs": self.gw.config.session_ttl.as_secs(),
            "idle_ttl_secs": self.gw.config.idle_ttl.as_secs(),
        }))
    }

    #[tool(
        description = "Open a testbed session. Returns session id required by every other tool except tb_info."
    )]
    async fn tb_session_open(
        &self,
        Parameters(args): Parameters<SessionOpenArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        let ttl_secs = args.ttl_secs.or_else(|| args.ttl_minutes.map(|m| m * 60));
        let info = self
            .gw
            .sessions
            .open(SessionOpen {
                label: args.label,
                bot_name: args.bot_name,
                project: args.project,
                purpose: args.purpose,
                requested_scopes: args.requested_scopes.unwrap_or_default(),
                ttl_secs,
            })
            .await;
        self.gw.audit.record(
            &rid,
            "tb_session_open",
            Some(&info.session),
            json!({
                "ok": true,
                "granted_scopes": info.granted_scopes,
                "pending_scopes": info.pending_scopes,
                "denied_scopes": info.denied_scopes,
            }),
        );
        for scope in &info.denied_scopes {
            self.gw.audit.record(
                &rid,
                "tb_session_open",
                Some(&info.session),
                json!({"denied": true, "scope": scope, "phase": "session_open"}),
            );
        }
        Self::ok_json(json!({ "request_id": rid, "session": info }))
    }

    #[tool(description = "Session status")]
    async fn tb_session_status(
        &self,
        Parameters(args): Parameters<SessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        match self.gw.sessions.get(&args.session, &rid).await {
            Ok(info) => Self::ok_json(json!({
                "request_id": rid,
                "session": info,
                "idle_expires_at": info.idle_deadline(),
            })),
            Err(e) => Self::err(e),
        }
    }

    #[tool(description = "Close a session (default: teardown that session's runs)")]
    async fn tb_session_close(
        &self,
        Parameters(args): Parameters<SessionCloseArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        let mut runs_removed = 0u32;
        if args.teardown_runs.unwrap_or(true) {
            if let Ok(NodeResponse::Ok { payload, .. }) = self
                .gw
                .client
                .rpc(&NodeRequest::RunList {
                    request_id: format!("{rid}-list"),
                    session: args.session.clone(),
                })
                .await
            {
                if let Some(runs) = payload.get("runs").and_then(|v| v.as_array()) {
                    for run in runs {
                        if let Some(id) = run.get("run_id").and_then(|v| v.as_str()) {
                            let _ = self
                                .gw
                                .client
                                .rpc(&NodeRequest::RunTeardown {
                                    request_id: format!("{rid}-td-{id}"),
                                    session: args.session.clone(),
                                    run_id: id.to_string(),
                                })
                                .await;
                            runs_removed += 1;
                        }
                    }
                }
            }
        }
        match self.gw.sessions.close(&args.session, &rid).await {
            Ok(info) => {
                self.gw.audit.record(
                    &rid,
                    "tb_session_close",
                    Some(&args.session),
                    json!({"runs_removed": runs_removed}),
                );
                Self::ok_json(json!({
                    "request_id": rid,
                    "closed": true,
                    "runs_removed": runs_removed,
                    "session": info
                }))
            }
            Err(e) => Self::err(e),
        }
    }

    #[tool(description = "List the node pool (localhost real; remote pool is a stub)")]
    async fn tb_nodes_list(
        &self,
        Parameters(args): Parameters<SessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        if let Err(e) = self.require_session(&args.session, &rid).await {
            return Self::err(e);
        }
        self.gw
            .audit
            .record(&rid, "tb_nodes_list", Some(&args.session), json!({}));
        Self::ok_json(json!({
            "request_id": rid,
            "nodes": [
                {
                    "node_id": self.gw.node_id,
                    "label": "localhost",
                    "endpoint_id_short": self.gw.node_id.chars().take(8).collect::<String>(),
                    "online": true,
                    "os": std::env::consts::OS,
                    "cpus": None::<u32>,
                    "mem_gb": None::<u32>,
                    "gpu": {
                        "model": null,
                        "gfx": null,
                        "vram_gb": null,
                        "rocm_status": "unknown",
                        "vulkan": false,
                        "note": "GPU inventory is a stub until M7"
                    },
                    "tiers": ["container"],
                    "load": null,
                    "active_runs": null,
                    "labels": ["localhost-iroh"]
                },
                {
                    "node_id": "remote-pool",
                    "label": "remote-pool",
                    "online": false,
                    "status": "stub",
                    "note": "M5+ remote pool / desk pairing",
                    "tiers": [],
                    "labels": ["stub"]
                }
            ]
        }))
    }

    #[tool(description = "Await human approval (refuses by default; no auto-approve)")]
    async fn tb_session_await_approval(
        &self,
        Parameters(args): Parameters<SessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        let info = match self.require_session(&args.session, &rid).await {
            Ok(s) => s,
            Err(e) => return Self::err(e),
        };
        let state = await_approval_decision();
        self.gw.audit.record(
            &rid,
            "tb_session_await_approval",
            Some(&args.session),
            json!({
                "denied": true,
                "reason": "refuse_by_default",
                "state": state,
                "pending_scopes": info.pending_scopes,
            }),
        );
        Self::ok_json(json!({
            "request_id": rid,
            "session": args.session,
            "status": "denied",
            "state": state,
            "reason": "approvals refuse by default; no auto-approve path in this build",
            "granted_scopes": info.granted_scopes,
            "pending_scopes": info.pending_scopes,
        }))
    }

    #[tool(description = "Create a throwaway container run on the local node")]
    async fn tb_run_create(
        &self,
        Parameters(args): Parameters<RunCreateArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        let session = match self.require_session(&args.session, &rid).await {
            Ok(s) => s,
            Err(e) => return Self::err(e),
        };
        let mut spec = RunSpec::default();
        if let Some(i) = args.image {
            spec.image = i;
        }
        if let Some(t) = args.ttl_secs {
            spec.ttl_secs = t;
        }
        spec.work_git = args.work_git;
        spec.work_url = args.work_url;
        spec.gpu = args.gpu.unwrap_or(false);
        if let Some(net) = args.network.as_deref() {
            match NetworkMode::parse(net) {
                Ok(m) => spec.network = m,
                Err(e) => {
                    return Self::err(ErrorBody::new(ErrorCode::INVALID, e, rid));
                }
            }
        }
        let allow = allowed_images_from_env();
        if !image_allowed(&spec.image, &allow) {
            return self.deny(
                &rid,
                "tb_run_create",
                Some(&args.session),
                &format!(
                    "image '{}' is not on the allow-list (fail-closed)",
                    spec.image
                ),
                json!({"image": spec.image}),
            );
        }
        if !spec.network.allowed_by(&session.granted_scopes) {
            let need = spec.network.required_scope().unwrap_or("net:*");
            return self.deny(
                &rid,
                "tb_run_create",
                Some(&args.session),
                &format!(
                    "network '{}' requires granted scope {need} (session has {:?})",
                    spec.network, session.granted_scopes
                ),
                json!({"network": spec.network.as_str(), "scope": need}),
            );
        }
        if spec.gpu && !session.granted_scopes.iter().any(|s| s == "gpu") {
            return self.deny(
                &rid,
                "tb_run_create",
                Some(&args.session),
                "gpu:true requires granted scope gpu",
                json!({"scope": "gpu"}),
            );
        }
        self.rpc(NodeRequest::RunCreate {
            request_id: rid,
            session: args.session,
            spec,
        })
        .await
    }

    #[tool(description = "Run status")]
    async fn tb_run_status(
        &self,
        Parameters(args): Parameters<RunIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::RunStatus {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
        })
        .await
    }

    #[tool(description = "List runs in a session")]
    async fn tb_run_list(
        &self,
        Parameters(args): Parameters<SessionArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::RunList {
            request_id: Self::rid(),
            session: args.session,
        })
        .await
    }

    #[tool(description = "Extend a run TTL")]
    async fn tb_run_extend(
        &self,
        Parameters(args): Parameters<RunExtendArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::RunExtend {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            ttl_secs: args.ttl_secs,
        })
        .await
    }

    #[tool(description = "Tear down all runs for this session (design tb_cleanup)")]
    async fn tb_cleanup(
        &self,
        Parameters(args): Parameters<CleanupArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        if let Err(e) = self.require_session(&args.session, &rid).await {
            return Self::err(e);
        }
        let scope = args.scope.as_deref().unwrap_or("session");
        if !matches!(scope, "session" | "mine") {
            return Self::err(ErrorBody::new(
                ErrorCode::INVALID,
                "scope must be session or mine",
                rid,
            ));
        }
        self.rpc(NodeRequest::Cleanup {
            request_id: rid,
            session: args.session,
        })
        .await
    }

    #[tool(description = "Tear down a run and its container")]
    async fn tb_run_teardown(
        &self,
        Parameters(args): Parameters<RunIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::RunTeardown {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
        })
        .await
    }

    #[tool(description = "Exec a command in a run container")]
    async fn tb_exec(
        &self,
        Parameters(args): Parameters<ExecArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::Exec {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            argv: args.argv,
            cwd: args.cwd,
            timeout_ms: args.timeout_ms,
        })
        .await
    }

    #[tool(description = "Read a file under /work or /tmp in the run")]
    async fn tb_fs_read(
        &self,
        Parameters(args): Parameters<FsPathArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::FsRead {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            path: args.path,
        })
        .await
    }

    #[tool(description = "Write a file under /work or /tmp (base64 content)")]
    async fn tb_fs_write(
        &self,
        Parameters(args): Parameters<FsWriteArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::FsWrite {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            path: args.path,
            content_b64: args.content_b64,
        })
        .await
    }

    #[tool(description = "List a directory under /work or /tmp")]
    async fn tb_fs_list(
        &self,
        Parameters(args): Parameters<FsPathArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::FsList {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            path: args.path,
        })
        .await
    }

    #[tool(description = "Start a background process in the run")]
    async fn tb_proc_start(
        &self,
        Parameters(args): Parameters<ProcStartArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::ProcStart {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            argv: args.argv,
            cwd: args.cwd,
        })
        .await
    }

    #[tool(description = "List background processes")]
    async fn tb_proc_list(
        &self,
        Parameters(args): Parameters<RunIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::ProcList {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
        })
        .await
    }

    #[tool(description = "Stop a background process")]
    async fn tb_proc_stop(
        &self,
        Parameters(args): Parameters<ProcStopArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::ProcStop {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            proc_id: args.proc_id,
        })
        .await
    }

    #[tool(description = "Read container or process logs")]
    async fn tb_logs_read(
        &self,
        Parameters(args): Parameters<LogsArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::LogsRead {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
            proc_id: args.proc_id,
            tail: args.tail,
        })
        .await
    }

    #[tool(description = "Container health (running?)")]
    async fn tb_health(
        &self,
        Parameters(args): Parameters<RunIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::Health {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
        })
        .await
    }

    #[tool(description = "Published ports for a run (usually empty; no host publish by default)")]
    async fn tb_port_list(
        &self,
        Parameters(args): Parameters<RunIdArgs>,
    ) -> Result<CallToolResult, McpError> {
        self.rpc(NodeRequest::PortList {
            request_id: Self::rid(),
            session: args.session,
            run_id: args.run_id,
        })
        .await
    }

    #[tool(
        description = "Run a test framework in a run (thin: exec cmd if given; JUnit collect is a stub)"
    )]
    async fn tb_test_run(
        &self,
        Parameters(args): Parameters<TestRunArgs>,
    ) -> Result<CallToolResult, McpError> {
        let rid = Self::rid();
        if let Err(e) = self.require_session(&args.session, &rid).await {
            return Self::err(e);
        }
        let Some(cmd) = args.cmd.filter(|c| !c.is_empty()) else {
            self.gw.audit.record(
                &rid,
                "tb_test_run",
                Some(&args.session),
                json!({"stub": true, "framework": args.framework}),
            );
            return Self::ok_json(json!({
                "request_id": rid,
                "status": "stub",
                "framework": args.framework,
                "passed": null,
                "failed": null,
                "skipped": null,
                "duration_ms": 0,
                "failures": [],
                "report_artifact_id": null,
                "note": "pass cmd (argv) to exec tests; JUnit glob/collect and tb_report_pr are stubs until later",
            }));
        };
        match self
            .gw
            .client
            .rpc(&NodeRequest::Exec {
                request_id: rid.clone(),
                session: args.session.clone(),
                run_id: args.run_id,
                argv: cmd,
                cwd: None,
                timeout_ms: Some(600_000),
            })
            .await
        {
            Ok(NodeResponse::Ok { payload, .. }) => {
                let exit = payload
                    .get("exit_code")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(-1);
                Self::ok_json(json!({
                    "request_id": rid,
                    "framework": args.framework,
                    "passed": if exit == 0 { 1 } else { 0 },
                    "failed": if exit == 0 { 0 } else { 1 },
                    "skipped": 0,
                    "duration_ms": null,
                    "failures": [],
                    "report_artifact_id": null,
                    "exit_code": exit,
                    "stdout": payload.get("stdout"),
                    "stderr": payload.get("stderr"),
                    "note": "counts are exit-code only; JUnit parse is a stub",
                }))
            }
            Ok(NodeResponse::Err(e)) => Self::err(e),
            Err(e) => Self::err(ErrorBody::new("unavailable", e.to_string(), rid)),
        }
    }

    #[tool(description = "Ingest git/url artifacts into /work (git attempted; url is a stub)")]
    async fn tb_artifact_ingest(
        &self,
        Parameters(args): Parameters<RunCreateArgs>,
    ) -> Result<CallToolResult, McpError> {
        // Reuse create-time fields; this is a no-op pointer if the run already exists.
        let rid = Self::rid();
        if let Err(e) = self.require_session(&args.session, &rid).await {
            return Self::err(e);
        }
        Self::ok_json(json!({
            "request_id": rid,
            "status": "stub",
            "note": "pass work_git on tb_run_create to clone into /work",
            "work_git": args.work_git,
            "work_url": args.work_url,
        }))
    }
}

#[tool_handler]
impl ServerHandler for TestbedMcp {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: ProtocolVersion::V_2024_11_05,
            capabilities: ServerCapabilities::builder().enable_tools().build(),
            server_info: Implementation {
                name: "testbed".into(),
                title: Some("Desktop testbed".into()),
                version: env!("CARGO_PKG_VERSION").into(),
                icons: None,
                website_url: None,
            },
            instructions: Some(
                "Desktop testbed MCP. Call tb_info, then tb_session_open. Every other tool requires session. Runs are isolated (read-only rootfs, network none, image allow-list). Approvals refuse by default. Local node over iroh ALPN tb-node/1. Remote pool is a stub."
                    .into(),
            ),
        }
    }
}
