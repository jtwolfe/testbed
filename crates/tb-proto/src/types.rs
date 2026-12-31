use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::ErrorBody;
use crate::policy::{idle_ttl_from_env, NetworkMode, DEFAULT_IMAGE};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NodeRequest {
    Ping {
        request_id: String,
    },
    RunCreate {
        request_id: String,
        session: String,
        spec: RunSpec,
    },
    RunStatus {
        request_id: String,
        session: String,
        run_id: String,
    },
    RunList {
        request_id: String,
        session: String,
    },
    RunExtend {
        request_id: String,
        session: String,
        run_id: String,
        ttl_secs: u64,
    },
    RunTeardown {
        request_id: String,
        session: String,
        run_id: String,
    },
    Cleanup {
        request_id: String,
        session: String,
    },
    Exec {
        request_id: String,
        session: String,
        run_id: String,
        argv: Vec<String>,
        cwd: Option<String>,
        timeout_ms: Option<u64>,
    },
    FsRead {
        request_id: String,
        session: String,
        run_id: String,
        path: String,
    },
    FsWrite {
        request_id: String,
        session: String,
        run_id: String,
        path: String,
        content_b64: String,
    },
    FsList {
        request_id: String,
        session: String,
        run_id: String,
        path: String,
    },
    ProcStart {
        request_id: String,
        session: String,
        run_id: String,
        argv: Vec<String>,
        cwd: Option<String>,
    },
    ProcList {
        request_id: String,
        session: String,
        run_id: String,
    },
    ProcStop {
        request_id: String,
        session: String,
        run_id: String,
        proc_id: String,
    },
    LogsRead {
        request_id: String,
        session: String,
        run_id: String,
        proc_id: Option<String>,
        tail: Option<u32>,
    },
    Health {
        request_id: String,
        session: String,
        run_id: String,
    },
    PortList {
        request_id: String,
        session: String,
        run_id: String,
    },
}

impl NodeRequest {
    pub fn request_id(&self) -> &str {
        match self {
            Self::Ping { request_id }
            | Self::RunCreate { request_id, .. }
            | Self::RunStatus { request_id, .. }
            | Self::RunList { request_id, .. }
            | Self::RunExtend { request_id, .. }
            | Self::RunTeardown { request_id, .. }
            | Self::Cleanup { request_id, .. }
            | Self::Exec { request_id, .. }
            | Self::FsRead { request_id, .. }
            | Self::FsWrite { request_id, .. }
            | Self::FsList { request_id, .. }
            | Self::ProcStart { request_id, .. }
            | Self::ProcList { request_id, .. }
            | Self::ProcStop { request_id, .. }
            | Self::LogsRead { request_id, .. }
            | Self::Health { request_id, .. }
            | Self::PortList { request_id, .. } => request_id,
        }
    }

    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::Ping { .. }
            | Self::RunList { .. }
            | Self::RunCreate { .. }
            | Self::Cleanup { .. } => None,
            Self::RunStatus { run_id, .. }
            | Self::RunExtend { run_id, .. }
            | Self::RunTeardown { run_id, .. }
            | Self::Exec { run_id, .. }
            | Self::FsRead { run_id, .. }
            | Self::FsWrite { run_id, .. }
            | Self::FsList { run_id, .. }
            | Self::ProcStart { run_id, .. }
            | Self::ProcList { run_id, .. }
            | Self::ProcStop { run_id, .. }
            | Self::LogsRead { run_id, .. }
            | Self::Health { run_id, .. }
            | Self::PortList { run_id, .. } => Some(run_id),
        }
    }

    pub fn session(&self) -> Option<&str> {
        match self {
            Self::Ping { .. } => None,
            Self::RunCreate { session, .. }
            | Self::RunStatus { session, .. }
            | Self::RunList { session, .. }
            | Self::RunExtend { session, .. }
            | Self::RunTeardown { session, .. }
            | Self::Cleanup { session, .. }
            | Self::Exec { session, .. }
            | Self::FsRead { session, .. }
            | Self::FsWrite { session, .. }
            | Self::FsList { session, .. }
            | Self::ProcStart { session, .. }
            | Self::ProcList { session, .. }
            | Self::ProcStop { session, .. }
            | Self::LogsRead { session, .. }
            | Self::Health { session, .. }
            | Self::PortList { session, .. } => Some(session),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum NodeResponse {
    Ok {
        request_id: String,
        payload: serde_json::Value,
    },
    Err(ErrorBody),
}

impl NodeResponse {
    pub fn ok(request_id: impl Into<String>, payload: serde_json::Value) -> Self {
        Self::Ok {
            request_id: request_id.into(),
            payload,
        }
    }

    pub fn err(body: ErrorBody) -> Self {
        Self::Err(body)
    }

    pub fn request_id(&self) -> &str {
        match self {
            Self::Ok { request_id, .. } => request_id,
            Self::Err(e) => &e.request_id,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSpec {
    #[serde(default = "default_image")]
    pub image: String,
    #[serde(default = "default_ttl")]
    pub ttl_secs: u64,
    #[serde(default)]
    pub work_git: Option<String>,
    #[serde(default)]
    pub work_url: Option<String>,
    #[serde(default)]
    pub gpu: bool,
    /// Default `none`. Egress/full require a granted `net:*` scope.
    #[serde(default)]
    pub network: NetworkMode,
}

impl Default for RunSpec {
    fn default() -> Self {
        Self {
            image: default_image(),
            ttl_secs: default_ttl(),
            work_git: None,
            work_url: None,
            gpu: false,
            network: NetworkMode::None,
        }
    }
}

pub fn default_image() -> String {
    DEFAULT_IMAGE.into()
}

pub fn default_ttl() -> u64 {
    60 * 60
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunInfo {
    pub run_id: String,
    pub session: String,
    pub image: String,
    pub container: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub gpu_lease: GpuLease,
    pub artifact: ArtifactStatus,
    #[serde(default)]
    pub network: NetworkMode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuLease {
    pub requested: bool,
    pub status: String,
    pub note: String,
}

impl GpuLease {
    pub fn stub(requested: bool) -> Self {
        Self {
            requested,
            status: if requested {
                "stub".into()
            } else {
                "none".into()
            },
            note: "GPU leases are not implemented".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactStatus {
    pub kind: String,
    pub status: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcInfo {
    pub proc_id: String,
    pub pid: Option<i32>,
    pub argv: Vec<String>,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub state: String,
    pub label: Option<String>,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub requested_scopes: Vec<String>,
    #[serde(default)]
    pub granted_scopes: Vec<String>,
    #[serde(default)]
    pub pending_scopes: Vec<String>,
    #[serde(default)]
    pub denied_scopes: Vec<String>,
    #[serde(default = "Utc::now")]
    pub last_used_at: DateTime<Utc>,
    #[serde(default = "default_idle_ttl_secs")]
    pub idle_ttl_secs: u64,
}

fn default_idle_ttl_secs() -> u64 {
    idle_ttl_from_env()
}

impl SessionInfo {
    pub fn idle_deadline(&self) -> DateTime<Utc> {
        i64::try_from(self.idle_ttl_secs)
            .ok()
            .and_then(chrono::TimeDelta::try_seconds)
            .and_then(|d| self.last_used_at.checked_add_signed(d))
            .unwrap_or(self.last_used_at)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeTicket {
    pub endpoint_id: String,
    pub addr_json: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_roundtrip() {
        let req = NodeRequest::Ping {
            request_id: "r1".into(),
        };
        let s = serde_json::to_string(&req).unwrap();
        let back: NodeRequest = serde_json::from_str(&s).unwrap();
        assert_eq!(back.request_id(), "r1");
    }
}
