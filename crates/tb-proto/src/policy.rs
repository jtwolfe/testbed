//! Isolation defaults and the fail-closed policy table used by gateway + node.
//!
//! This is the thin in-protocol check (granted scopes only). Per-bot project
//! tables, OAuth token-family bind, and push approvals are absent.

use serde::{Deserialize, Serialize};

/// Absolute session TTL (design / MCP plugin: default 2 h).
pub const DEFAULT_SESSION_TTL_SECS: u64 = 2 * 60 * 60;
/// Idle TTL (design: 30 min). Touched on every successful session lookup.
pub const DEFAULT_IDLE_TTL_SECS: u64 = 30 * 60;

pub const DEFAULT_PIDS_LIMIT: u32 = 256;
pub const DEFAULT_MEMORY: &str = "512m";
pub const DEFAULT_CPUS: &str = "1";
pub const DEFAULT_WORK_TMPFS: &str = "1g";
pub const DEFAULT_TMP_TMPFS: &str = "64m";
pub const DEFAULT_RUN_TMPFS: &str = "16m";
pub const DEFAULT_DISK_WATERMARK_PCT: u8 = 85;
/// Refuse new runs when the runtime volume has less than this much free space.
pub const DEFAULT_DISK_MIN_FREE_BYTES: u64 = 512 * 1024 * 1024;
pub const DEFAULT_IMAGE: &str = "alpine:3.20";

pub const SCOPE_RUN: &str = "run";
pub const SCOPE_GPU: &str = "gpu";
pub const SCOPE_NET_EGRESS: &str = "net:egress";
pub const SCOPE_NET_FULL: &str = "net:full";
pub const SCOPE_NET_LAN: &str = "net:lan";
pub const SCOPE_EXPOSE_PUBLIC: &str = "expose:public";
pub const SCOPE_HOST: &str = "host";
pub const SCOPE_ADMIN: &str = "admin";
pub const SCOPE_VM: &str = "vm";

/// Network namespace for a run. Default is isolated (`none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    #[default]
    None,
    Egress,
    Full,
}

impl NetworkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Egress => "egress",
            Self::Full => "full",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "egress" => Ok(Self::Egress),
            "full" => Ok(Self::Full),
            other => Err(format!(
                "unknown network {other:?}; expected none|egress|full"
            )),
        }
    }

    /// Scope that must already be granted (egress also accepts `net:full`).
    pub fn required_scope(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Egress => Some(SCOPE_NET_EGRESS),
            Self::Full => Some(SCOPE_NET_FULL),
        }
    }

    pub fn allowed_by(self, granted: &[String]) -> bool {
        match self {
            Self::None => true,
            Self::Egress => {
                has_scope(granted, SCOPE_NET_EGRESS) || has_scope(granted, SCOPE_NET_FULL)
            }
            Self::Full => has_scope(granted, SCOPE_NET_FULL),
        }
    }
}

impl std::fmt::Display for NetworkMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeDecision {
    /// Auto-granted at session open (currently only `run`).
    Grant,
    /// Recorded as pending; `tb_session_await_approval` refuses by default.
    Pending,
    /// Never granted. Logged as a denial.
    Deny,
}

pub fn known_scope(scope: &str) -> bool {
    matches!(
        scope,
        SCOPE_RUN
            | SCOPE_GPU
            | SCOPE_NET_EGRESS
            | SCOPE_NET_FULL
            | SCOPE_NET_LAN
            | SCOPE_EXPOSE_PUBLIC
            | SCOPE_HOST
            | SCOPE_ADMIN
            | SCOPE_VM
    )
}

pub fn decide_scope(scope: &str) -> ScopeDecision {
    match scope {
        SCOPE_RUN => ScopeDecision::Grant,
        // No approval/admin path in this slice — hard deny.
        SCOPE_HOST | SCOPE_ADMIN => ScopeDecision::Deny,
        s if known_scope(s) => ScopeDecision::Pending,
        _ => ScopeDecision::Deny,
    }
}

pub fn has_scope(granted: &[String], need: &str) -> bool {
    granted.iter().any(|s| s == need)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyVerdict {
    pub granted: Vec<String>,
    pub pending: Vec<String>,
    pub denied: Vec<(String, String)>,
}

/// Evaluate requested scopes. `run` is always granted so basic tools work.
/// A session never receives a scope that this table did not grant.
pub fn evaluate_requested_scopes(requested: &[String]) -> PolicyVerdict {
    let mut v = PolicyVerdict {
        granted: vec![SCOPE_RUN.into()],
        pending: Vec::new(),
        denied: Vec::new(),
    };
    let mut seen = vec![SCOPE_RUN.to_string()];
    for raw in requested {
        let scope = raw.trim();
        if scope.is_empty() || seen.iter().any(|s| s == scope) {
            continue;
        }
        seen.push(scope.to_string());
        match decide_scope(scope) {
            ScopeDecision::Grant => v.granted.push(scope.to_string()),
            ScopeDecision::Pending => v.pending.push(scope.to_string()),
            ScopeDecision::Deny => {
                let reason = if known_scope(scope) {
                    "scope is denied until a human approval path exists"
                } else {
                    "unknown scope (fail-closed)"
                };
                v.denied.push((scope.to_string(), reason.into()));
            }
        }
    }
    v
}

/// `tb_session_await_approval` has no auto-approve path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalState {
    Denied,
    Pending,
    Approved,
}

pub fn await_approval_decision() -> ApprovalState {
    ApprovalState::Denied
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationLimits {
    pub pids: u32,
    pub memory: String,
    pub cpus: String,
    pub work_tmpfs: String,
    pub tmp_tmpfs: String,
    pub run_tmpfs: String,
    pub disk_watermark_pct: u8,
    pub disk_min_free_bytes: u64,
}

impl Default for IsolationLimits {
    fn default() -> Self {
        Self {
            pids: DEFAULT_PIDS_LIMIT,
            memory: DEFAULT_MEMORY.into(),
            cpus: DEFAULT_CPUS.into(),
            work_tmpfs: DEFAULT_WORK_TMPFS.into(),
            tmp_tmpfs: DEFAULT_TMP_TMPFS.into(),
            run_tmpfs: DEFAULT_RUN_TMPFS.into(),
            disk_watermark_pct: DEFAULT_DISK_WATERMARK_PCT,
            disk_min_free_bytes: DEFAULT_DISK_MIN_FREE_BYTES,
        }
    }
}

impl IsolationLimits {
    pub fn from_env() -> Self {
        let mut lim = Self::default();
        if let Ok(v) = std::env::var("TB_PIDS_LIMIT") {
            if let Ok(n) = v.parse() {
                lim.pids = n;
            }
        }
        if let Ok(v) = std::env::var("TB_MEMORY") {
            if !v.is_empty() {
                lim.memory = v;
            }
        }
        if let Ok(v) = std::env::var("TB_CPUS") {
            if !v.is_empty() {
                lim.cpus = v;
            }
        }
        if let Ok(v) = std::env::var("TB_WORK_TMPFS") {
            if !v.is_empty() {
                lim.work_tmpfs = v;
            }
        }
        if let Ok(v) = std::env::var("TB_TMP_TMPFS") {
            if !v.is_empty() {
                lim.tmp_tmpfs = v;
            }
        }
        if let Ok(v) = std::env::var("TB_DISK_WATERMARK_PCT") {
            if let Ok(n) = v.parse() {
                lim.disk_watermark_pct = n;
            }
        }
        if let Ok(v) = std::env::var("TB_DISK_MIN_FREE_MB") {
            if let Ok(n) = v.parse::<u64>() {
                lim.disk_min_free_bytes = n.saturating_mul(1024 * 1024);
            }
        }
        lim
    }

    pub fn disk_over_watermark(&self, used_pct: u8) -> bool {
        used_pct >= self.disk_watermark_pct
    }

    /// Refuse when the runtime volume is over the % watermark **or** below the
    /// free-space floor (the floor is what makes the check meaningful on a
    /// pre-filled CI disk that already sits above 85%).
    pub fn disk_refuse_reason(
        &self,
        used_pct: u8,
        available_bytes: u64,
        path: &str,
    ) -> Option<String> {
        if available_bytes < self.disk_min_free_bytes {
            return Some(format!(
                "disk watermark: {path} has {} MiB free < {} MiB minimum (refuse new runs)",
                available_bytes / (1024 * 1024),
                self.disk_min_free_bytes / (1024 * 1024)
            ));
        }
        if self.disk_over_watermark(used_pct) {
            return Some(format!(
                "disk watermark: {path} {used_pct}% used >= {}% (refuse new runs)",
                self.disk_watermark_pct
            ));
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationConfig {
    pub allowed_images: Vec<String>,
    pub limits: IsolationLimits,
}

impl Default for IsolationConfig {
    fn default() -> Self {
        Self::from_env()
    }
}

impl IsolationConfig {
    pub fn from_env() -> Self {
        Self {
            allowed_images: allowed_images_from_env(),
            limits: IsolationLimits::from_env(),
        }
    }
}

pub fn normalize_image(image: &str) -> String {
    let s = image.trim();
    let s = s.strip_prefix("docker.io/").unwrap_or(s);
    let s = s.strip_prefix("library/").unwrap_or(s);
    s.to_string()
}

/// Fail-closed allow-list. Unset/empty `TB_ALLOWED_IMAGES` → `{DEFAULT_IMAGE}`.
pub fn allowed_images_from_env() -> Vec<String> {
    match std::env::var("TB_ALLOWED_IMAGES") {
        Ok(v) if !v.trim().is_empty() => v
            .split(',')
            .map(normalize_image)
            .filter(|s| !s.is_empty())
            .collect(),
        _ => vec![DEFAULT_IMAGE.into()],
    }
}

pub fn image_allowed(image: &str, allow: &[String]) -> bool {
    if allow.is_empty() || image.trim() != image || image.starts_with('-') || image.is_empty() {
        return false;
    }
    let n = normalize_image(image);
    allow.iter().any(|a| normalize_image(a) == n)
}

pub fn idle_ttl_from_env() -> u64 {
    std::env::var("TB_IDLE_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_IDLE_TTL_SECS)
}

pub fn session_ttl_from_env() -> u64 {
    std::env::var("TB_SESSION_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_SESSION_TTL_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_gets_only_granted_scopes() {
        let v = evaluate_requested_scopes(&[
            "run".into(),
            "net:egress".into(),
            "admin".into(),
            "not-a-scope".into(),
            "net:egress".into(),
        ]);
        assert_eq!(v.granted, vec!["run"]);
        assert_eq!(v.pending, vec!["net:egress"]);
        assert!(v.denied.iter().any(|(s, _)| s == "admin"));
        assert!(v.denied.iter().any(|(s, _)| s == "not-a-scope"));
    }

    #[test]
    fn empty_request_still_gets_run() {
        let v = evaluate_requested_scopes(&[]);
        assert_eq!(v.granted, vec!["run"]);
        assert!(v.pending.is_empty());
        assert!(v.denied.is_empty());
    }

    #[test]
    fn network_none_needs_no_scope() {
        assert!(NetworkMode::None.allowed_by(&[]));
        assert!(!NetworkMode::Egress.allowed_by(&["run".into()]));
        assert!(NetworkMode::Egress.allowed_by(&["net:egress".into()]));
        assert!(NetworkMode::Egress.allowed_by(&["net:full".into()]));
        assert!(!NetworkMode::Full.allowed_by(&["net:egress".into()]));
    }

    #[test]
    fn image_allow_list_fail_closed() {
        let allow = ["alpine:3.20".into()];
        assert!(image_allowed("alpine:3.20", &allow));
        assert!(image_allowed("docker.io/library/alpine:3.20", &allow));
        assert!(image_allowed("library/alpine:3.20", &allow));
        assert!(!image_allowed("evil:latest", &allow));
        assert!(!image_allowed("alpine:3.19", &allow));
        assert!(!image_allowed("alpine:3.20", &[]));
    }

    #[test]
    fn await_approval_refuses() {
        assert_eq!(await_approval_decision(), ApprovalState::Denied);
    }

    #[test]
    fn watermark_compare() {
        let lim = IsolationLimits::default();
        assert!(!lim.disk_over_watermark(84));
        assert!(lim.disk_over_watermark(85));
        assert!(lim.disk_over_watermark(99));
        // Plenty of free space but over the production 85% default → refuse.
        assert!(lim
            .disk_refuse_reason(87, 3 * 1024 * 1024 * 1024, "/var/lib/docker")
            .is_some());
        // Same usage with a CI-style 98% watermark still has a free-space floor.
        let ci = IsolationLimits {
            disk_watermark_pct: 98,
            ..IsolationLimits::default()
        };
        assert!(ci
            .disk_refuse_reason(87, 3 * 1024 * 1024 * 1024, "/var/lib/docker")
            .is_none());
        assert!(ci
            .disk_refuse_reason(50, 200 * 1024 * 1024, "/var/lib/docker")
            .unwrap()
            .contains("minimum"));
        assert!(ci
            .disk_refuse_reason(99, 3 * 1024 * 1024 * 1024, "/var/lib/docker")
            .is_some());
    }
}
