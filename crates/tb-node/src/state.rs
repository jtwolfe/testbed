use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use serde_json::json;
use tokio::sync::{watch, Mutex};
use tracing::warn;
use uuid::Uuid;

use crate::runtime::{Engine, Runtime};
use tb_proto::error::{ErrorBody, ErrorCode};
use tb_proto::policy::{image_allowed, IsolationConfig};
use tb_proto::{ExecResult, GpuLease, NodeRequest, NodeResponse, ProcInfo, RunInfo, RunSpec};

pub struct NodeState {
    pub engine: Engine,
    runtime: Runtime,
    kill_file: PathBuf,
    pub isolation: IsolationConfig,
    runs: Mutex<HashMap<String, LiveRun>>,
}

struct LiveRun {
    info: RunInfo,
    procs: HashMap<String, ProcInfo>,
}

impl NodeState {
    pub fn new(engine: Engine, kill_file: PathBuf) -> Self {
        Self::with_isolation(engine, kill_file, IsolationConfig::from_env())
    }

    pub fn with_isolation(engine: Engine, kill_file: PathBuf, isolation: IsolationConfig) -> Self {
        let data_dir = kill_file
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            engine,
            runtime: Runtime::with_data_dir(engine, data_dir),
            kill_file,
            isolation,
            runs: Mutex::new(HashMap::new()),
        }
    }

    pub fn killed(&self) -> bool {
        self.kill_file.exists()
    }

    pub fn spawn_reaper(self: &Arc<Self>, interval: Duration, mut rx: watch::Receiver<bool>) {
        let state = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {}
                    _ = rx.changed() => {
                        if *rx.borrow() {
                            break;
                        }
                    }
                }
                if let Err(e) = state.reap_once().await {
                    warn!(%e, "reaper");
                }
            }
        });
    }

    async fn reap_once(&self) -> anyhow::Result<()> {
        if self.killed() {
            return self.teardown_all().await;
        }
        let now = Utc::now();
        let expired: Vec<String> = {
            let runs = self.runs.lock().await;
            runs.values()
                .filter(|r| r.info.expires_at <= now || r.info.state == "expired")
                .map(|r| r.info.run_id.clone())
                .collect()
        };
        self.remove_runs(expired).await
    }

    pub async fn teardown_all(&self) -> anyhow::Result<()> {
        let ids = self.runs.lock().await.keys().cloned().collect();
        self.remove_runs(ids).await
    }

    async fn remove_runs(&self, ids: Vec<String>) -> anyhow::Result<()> {
        let mut result = Ok(());
        for id in ids {
            if let Err(e) = self.teardown(&id).await {
                warn!(%e, %id, "container removal failed");
                result = Err(e);
            }
        }
        result
    }

    async fn teardown(&self, run_id: &str) -> anyhow::Result<()> {
        // Keep the record until removal succeeds so cleanup can retry.
        let mut runs = self.runs.lock().await;
        if let Some(run) = runs.get(run_id) {
            self.runtime.remove_container(&run.info.container).await?;
            runs.remove(run_id);
        }
        Ok(())
    }

    pub async fn handle(&self, req: NodeRequest) -> NodeResponse {
        let rid = req.request_id().to_string();
        if self.killed() && !matches!(req, NodeRequest::Ping { .. }) {
            return NodeResponse::err(ErrorBody::new(
                ErrorCode::KILLED,
                "kill file present; node refusing work",
                rid,
            ));
        }
        if let Some(id) = req.run_id() {
            let runs = self.runs.lock().await;
            let Some(run) = runs
                .get(id)
                .filter(|r| Some(r.info.session.as_str()) == req.session())
            else {
                return NodeResponse::err(ErrorBody::new(
                    ErrorCode::NOT_FOUND,
                    "run not found",
                    rid,
                ));
            };
            if run.info.expires_at <= Utc::now()
                && !matches!(
                    req,
                    NodeRequest::RunTeardown { .. } | NodeRequest::RunStatus { .. }
                )
            {
                return NodeResponse::err(ErrorBody::new(ErrorCode::EXPIRED, "run expired", rid));
            }
        }
        match self.dispatch(req).await {
            Ok(v) => NodeResponse::ok(rid, v),
            Err(e) => NodeResponse::err(e),
        }
    }

    async fn dispatch(&self, req: NodeRequest) -> Result<serde_json::Value, ErrorBody> {
        let rid = req.request_id().to_string();
        match req {
            NodeRequest::Ping { request_id } => Ok(json!({
                "pong": true,
                "engine": self.engine.to_string(),
                "request_id": request_id,
            })),
            NodeRequest::RunCreate {
                request_id,
                session,
                spec,
            } => self.run_create(&request_id, &session, spec).await,
            NodeRequest::RunStatus { run_id, .. } => self.run_status(&rid, &run_id).await,
            NodeRequest::RunList { session, .. } => self.run_list(&session).await,
            NodeRequest::RunExtend {
                run_id, ttl_secs, ..
            } => self.run_extend(&rid, &run_id, ttl_secs).await,
            NodeRequest::RunTeardown { run_id, .. } => {
                self.teardown(&run_id)
                    .await
                    .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), &rid))?;
                Ok(json!({ "run_id": run_id, "state": "torn_down" }))
            }
            NodeRequest::Cleanup { session, .. } => self.cleanup_session(&session, &rid).await,
            NodeRequest::Exec {
                run_id,
                argv,
                cwd,
                timeout_ms,
                ..
            } => self.exec(&rid, &run_id, argv, cwd, timeout_ms).await,
            NodeRequest::FsRead { run_id, path, .. } => self.fs_read(&rid, &run_id, &path).await,
            NodeRequest::FsWrite {
                run_id,
                path,
                content_b64,
                ..
            } => self.fs_write(&rid, &run_id, &path, &content_b64).await,
            NodeRequest::FsList { run_id, path, .. } => self.fs_list(&rid, &run_id, &path).await,
            NodeRequest::ProcStart {
                run_id, argv, cwd, ..
            } => self.proc_start(&rid, &run_id, argv, cwd).await,
            NodeRequest::ProcList { run_id, .. } => self.proc_list(&rid, &run_id).await,
            NodeRequest::ProcStop {
                run_id, proc_id, ..
            } => self.proc_stop(&rid, &run_id, &proc_id).await,
            NodeRequest::LogsRead {
                run_id,
                proc_id,
                tail,
                ..
            } => self.logs(&rid, &run_id, proc_id, tail).await,
            NodeRequest::Health { run_id, .. } => self.health(&rid, &run_id).await,
            NodeRequest::PortList { run_id, .. } => self.ports(&rid, &run_id).await,
        }
    }

    async fn run_create(
        &self,
        rid: &str,
        session: &str,
        spec: RunSpec,
    ) -> Result<serde_json::Value, ErrorBody> {
        let expires_at = deadline(Utc::now(), spec.ttl_secs, rid)?;
        if !image_allowed(&spec.image, &self.isolation.allowed_images) {
            return Err(ErrorBody::new(
                ErrorCode::FORBIDDEN,
                format!(
                    "image '{}' is not on the allow-list (fail-closed)",
                    spec.image
                ),
                rid,
            ));
        }
        if let Err(e) = self.runtime.check_disk_watermark(&self.isolation.limits) {
            return Err(ErrorBody::new(ErrorCode::RESOURCE, e.to_string(), rid));
        }
        let run_id = format!("r{}", Uuid::new_v4().simple());
        let container = format!("tb-{run_id}");
        self.runtime
            .create_container(&container, &spec, &self.isolation.limits)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        let artifact = self
            .runtime
            .ingest_artifacts(
                &container,
                spec.work_git.as_deref(),
                spec.work_url.as_deref(),
            )
            .await;
        let now = Utc::now();

        let info = RunInfo {
            run_id: run_id.clone(),
            session: session.into(),
            image: spec.image,
            container,
            state: "running".into(),
            created_at: now,
            expires_at,
            gpu_lease: GpuLease::stub(spec.gpu),
            artifact,
            network: spec.network,
        };
        let payload = serde_json::to_value(&info)
            .map_err(|e| ErrorBody::new(ErrorCode::INTERNAL, e.to_string(), rid))?;
        self.runs.lock().await.insert(
            run_id,
            LiveRun {
                info,
                procs: HashMap::new(),
            },
        );
        Ok(payload)
    }

    async fn run_status(&self, rid: &str, run_id: &str) -> Result<serde_json::Value, ErrorBody> {
        let mut runs = self.runs.lock().await;
        let live = runs
            .get_mut(run_id)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "run not found", rid))?;
        if Utc::now() >= live.info.expires_at {
            live.info.state = "expired".into();
        }
        serde_json::to_value(&live.info)
            .map_err(|e| ErrorBody::new(ErrorCode::INTERNAL, e.to_string(), rid))
    }

    async fn run_list(&self, session: &str) -> Result<serde_json::Value, ErrorBody> {
        let runs = self.runs.lock().await;
        let list: Vec<&RunInfo> = runs
            .values()
            .filter(|r| r.info.session == session)
            .map(|r| &r.info)
            .collect();
        Ok(json!({ "runs": list }))
    }

    async fn run_extend(
        &self,
        rid: &str,
        run_id: &str,
        ttl_secs: u64,
    ) -> Result<serde_json::Value, ErrorBody> {
        let mut runs = self.runs.lock().await;
        let live = runs
            .get_mut(run_id)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "run not found", rid))?;
        live.info.expires_at = deadline(live.info.expires_at, ttl_secs, rid)?;
        serde_json::to_value(&live.info)
            .map_err(|e| ErrorBody::new(ErrorCode::INTERNAL, e.to_string(), rid))
    }

    async fn exec(
        &self,
        rid: &str,
        run_id: &str,
        argv: Vec<String>,
        cwd: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let timeout = timeout_ms.map(Duration::from_millis);
        let result: ExecResult = self
            .runtime
            .exec(&container, &argv, cwd.as_deref(), timeout)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        serde_json::to_value(result)
            .map_err(|e| ErrorBody::new(ErrorCode::INTERNAL, e.to_string(), rid))
    }

    async fn fs_read(
        &self,
        rid: &str,
        run_id: &str,
        path: &str,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let bytes = self
            .runtime
            .fs_read(&container, path)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({
            "path": path,
            "content_b64": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes),
            "bytes": bytes.len(),
        }))
    }

    async fn fs_write(
        &self,
        rid: &str,
        run_id: &str,
        path: &str,
        content_b64: &str,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, content_b64)
            .map_err(|e| ErrorBody::new(ErrorCode::INVALID, e.to_string(), rid))?;
        self.runtime
            .fs_write(&container, path, &bytes)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({ "path": path, "bytes": bytes.len() }))
    }

    async fn fs_list(
        &self,
        rid: &str,
        run_id: &str,
        path: &str,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let entries = self
            .runtime
            .fs_list(&container, path)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({ "path": path, "entries": entries }))
    }

    async fn proc_start(
        &self,
        rid: &str,
        run_id: &str,
        argv: Vec<String>,
        cwd: Option<String>,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let proc_id = format!("p{}", Uuid::new_v4().simple());
        let info = self
            .runtime
            .proc_start(&container, &proc_id, &argv, cwd.as_deref())
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        {
            let mut runs = self.runs.lock().await;
            if let Some(live) = runs.get_mut(run_id) {
                live.procs.insert(proc_id.clone(), info.clone());
            }
        }
        serde_json::to_value(info)
            .map_err(|e| ErrorBody::new(ErrorCode::INTERNAL, e.to_string(), rid))
    }

    async fn proc_list(&self, rid: &str, run_id: &str) -> Result<serde_json::Value, ErrorBody> {
        let runs = self.runs.lock().await;
        let live = runs
            .get(run_id)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "run not found", rid))?;
        Ok(json!({ "procs": live.procs.values().collect::<Vec<_>>() }))
    }

    async fn proc_stop(
        &self,
        rid: &str,
        run_id: &str,
        proc_id: &str,
    ) -> Result<serde_json::Value, ErrorBody> {
        let (container, proc) = {
            let runs = self.runs.lock().await;
            let live = runs
                .get(run_id)
                .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "run not found", rid))?;
            let proc = live
                .procs
                .get(proc_id)
                .cloned()
                .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "proc not found", rid))?;
            (live.info.container.clone(), proc)
        };
        self.runtime
            .proc_stop(&container, &proc)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        let mut runs = self.runs.lock().await;
        if let Some(live) = runs.get_mut(run_id) {
            if let Some(p) = live.procs.get_mut(proc_id) {
                p.state = "stopped".into();
            }
        }
        Ok(json!({ "proc_id": proc_id, "state": "stopped" }))
    }

    async fn logs(
        &self,
        rid: &str,
        run_id: &str,
        proc_id: Option<String>,
        tail: Option<u32>,
    ) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let text = self
            .runtime
            .logs(&container, proc_id.as_deref(), tail)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({ "text": text }))
    }

    async fn health(&self, rid: &str, run_id: &str) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let running = self
            .runtime
            .inspect_running(&container)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({ "run_id": run_id, "running": running }))
    }

    async fn ports(&self, rid: &str, run_id: &str) -> Result<serde_json::Value, ErrorBody> {
        let container = self.container_of(rid, run_id).await?;
        let ports = self
            .runtime
            .ports(&container)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({ "ports": ports }))
    }

    async fn cleanup_session(
        &self,
        session: &str,
        rid: &str,
    ) -> Result<serde_json::Value, ErrorBody> {
        let ids: Vec<String> = self
            .runs
            .lock()
            .await
            .values()
            .filter(|r| r.info.session == session)
            .map(|r| r.info.run_id.clone())
            .collect();
        let n = ids.len() as u32;
        self.remove_runs(ids)
            .await
            .map_err(|e| ErrorBody::new(ErrorCode::RUNTIME, e.to_string(), rid))?;
        Ok(json!({
            "runs_removed": n,
            "leases_released": 0,
            "bytes_freed": 0,
            "note": "GPU leases are still stubs; byte accounting is not implemented",
        }))
    }

    async fn container_of(&self, rid: &str, run_id: &str) -> Result<String, ErrorBody> {
        let runs = self.runs.lock().await;
        let live = runs
            .get(run_id)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "run not found", rid))?;
        if Utc::now() >= live.info.expires_at {
            return Err(ErrorBody::new(ErrorCode::EXPIRED, "run expired", rid));
        }
        Ok(live.info.container.clone())
    }
}

fn deadline(
    start: chrono::DateTime<Utc>,
    seconds: u64,
    rid: &str,
) -> Result<chrono::DateTime<Utc>, ErrorBody> {
    i64::try_from(seconds)
        .ok()
        .and_then(TimeDelta::try_seconds)
        .and_then(|d| start.checked_add_signed(d))
        .ok_or_else(|| ErrorBody::new(ErrorCode::INVALID, "TTL out of range", rid))
}
