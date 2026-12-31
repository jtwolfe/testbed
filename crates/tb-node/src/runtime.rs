use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use base64::Engine as _;
use tokio::process::Command;
use tracing::{info, warn};

use tb_proto::policy::{IsolationLimits, NetworkMode};
use tb_proto::{ArtifactStatus, ExecResult, ProcInfo, RunSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Podman,
    Docker,
    /// In-memory stand-in so unit tests do not need a daemon.
    Mock,
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Podman => write!(f, "podman"),
            Self::Docker => write!(f, "docker"),
            Self::Mock => write!(f, "mock"),
        }
    }
}

impl Engine {
    pub fn bin(self) -> &'static str {
        match self {
            Self::Podman => "podman",
            Self::Docker => "docker",
            Self::Mock => "mock",
        }
    }
}

pub fn detect_engine() -> Result<Engine> {
    if let Ok(v) = std::env::var("TB_RUNTIME") {
        return match v.as_str() {
            "podman" => Ok(Engine::Podman),
            "docker" => Ok(Engine::Docker),
            "mock" => Ok(Engine::Mock),
            other => bail!("unknown TB_RUNTIME={other}"),
        };
    }
    if which::which("podman").is_ok() {
        return Ok(Engine::Podman);
    }
    if which::which("docker").is_ok() {
        return Ok(Engine::Docker);
    }
    if std::env::var("TB_ALLOW_MOCK").ok().as_deref() == Some("1") {
        return Ok(Engine::Mock);
    }
    bail!("no container runtime (install rootless podman, or docker in CI)")
}

/// Real Podman/Docker, or `None` to skip. Panics when `TB_REQUIRE_CONTAINERS=1`.
pub fn require_real_runtime() -> Option<Engine> {
    match detect_engine() {
        Ok(engine) if engine != Engine::Mock && which::which(engine.bin()).is_ok() => Some(engine),
        _ => {
            if std::env::var("TB_REQUIRE_CONTAINERS").ok().as_deref() == Some("1") {
                panic!("TB_REQUIRE_CONTAINERS=1 but no podman/docker runtime is available");
            }
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DfStats {
    pub used_pct: u8,
    pub available_kib: u64,
}

/// Disk used percent + available KiB via POSIX `df -P` on a specific path.
pub fn disk_stats(path: impl AsRef<Path>) -> Result<DfStats> {
    let out = std::process::Command::new("df")
        .args(["-P"])
        .arg(path.as_ref())
        .output()
        .context("df -P")?;
    if !out.status.success() {
        bail!(
            "df -P failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    parse_df_stats(&String::from_utf8_lossy(&out.stdout))
}

pub fn parse_df_stats(stdout: &str) -> Result<DfStats> {
    let line = stdout
        .lines()
        .filter(|l| !l.to_ascii_lowercase().contains("filesystem"))
        .find(|l| !l.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("df produced no data rows"))?;
    let mut cols = line.split_whitespace();
    let _fs = cols
        .next()
        .ok_or_else(|| anyhow::anyhow!("df row missing filesystem: {line}"))?;
    let _blocks = cols
        .next()
        .ok_or_else(|| anyhow::anyhow!("df row missing blocks: {line}"))?;
    let _used = cols
        .next()
        .ok_or_else(|| anyhow::anyhow!("df row missing used: {line}"))?;
    let avail = cols
        .next()
        .ok_or_else(|| anyhow::anyhow!("df row missing Available column: {line}"))?;
    let cap = cols
        .next()
        .ok_or_else(|| anyhow::anyhow!("df row missing Capacity column: {line}"))?;
    let available_kib = avail
        .parse::<u64>()
        .with_context(|| format!("parse df available {avail:?}"))?;
    let used_pct = cap
        .trim()
        .trim_end_matches('%')
        .parse::<u8>()
        .with_context(|| format!("parse df capacity {cap:?}"))?;
    Ok(DfStats {
        used_pct,
        available_kib,
    })
}

pub fn parse_df_pcent(stdout: &str) -> Result<u8> {
    Ok(parse_df_stats(stdout)?.used_pct)
}

/// Docker/Podman graph root (where container layers and volumes live).
pub fn container_graph_root(engine: Engine) -> Option<PathBuf> {
    let (bin, args): (&str, &[&str]) = match engine {
        Engine::Docker => ("docker", &["info", "--format", "{{.DockerRootDir}}"]),
        Engine::Podman => ("podman", &["info", "--format", "{{.Store.GraphRoot}}"]),
        Engine::Mock => return None,
    };
    let out = std::process::Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        return None;
    }
    Some(PathBuf::from(p))
}

/// Volume to watermark: `TB_DISK_WATERMARK_PATH`, else the runtime graph root,
/// else `fallback` (typically the node state/data dir). Never assume `/`.
pub fn disk_watermark_path(engine: Engine, fallback: impl AsRef<Path>) -> PathBuf {
    if let Ok(p) = std::env::var("TB_DISK_WATERMARK_PATH") {
        let p = p.trim();
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    container_graph_root(engine).unwrap_or_else(|| fallback.as_ref().to_path_buf())
}

pub fn check_disk_watermark_at(limits: &IsolationLimits, path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    match disk_stats(path) {
        Ok(stats) => {
            let available_bytes = stats.available_kib.saturating_mul(1024);
            if let Some(msg) = limits.disk_refuse_reason(
                stats.used_pct,
                available_bytes,
                &path.display().to_string(),
            ) {
                bail!("{msg}");
            }
            Ok(())
        }
        Err(e) => {
            warn!(%e, path = %path.display(), "could not measure runtime disk; continuing");
            Ok(())
        }
    }
}

pub struct Runtime {
    pub engine: Engine,
    data_dir: PathBuf,
    mock: Mutex<MockWorld>,
}

#[derive(Default)]
struct MockWorld {
    containers: HashMap<String, MockContainer>,
}

struct MockContainer {
    files: HashMap<PathBuf, Vec<u8>>,
    running: bool,
    procs: HashMap<String, ProcInfo>,
    network: NetworkMode,
}

impl Runtime {
    pub fn new(engine: Engine) -> Self {
        Self::with_data_dir(engine, PathBuf::from("."))
    }

    pub fn with_data_dir(engine: Engine, data_dir: PathBuf) -> Self {
        Self {
            engine,
            data_dir,
            mock: Mutex::new(MockWorld::default()),
        }
    }

    pub fn check_disk_watermark(&self, limits: &IsolationLimits) -> Result<()> {
        if self.engine == Engine::Mock {
            return Ok(());
        }
        let path = disk_watermark_path(self.engine, &self.data_dir);
        check_disk_watermark_at(limits, path)
    }

    pub async fn create_container(
        &self,
        name: &str,
        spec: &RunSpec,
        limits: &IsolationLimits,
    ) -> Result<()> {
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            w.containers.insert(
                name.into(),
                MockContainer {
                    files: HashMap::from([(PathBuf::from("/work/.keep"), b"".to_vec())]),
                    running: true,
                    procs: HashMap::new(),
                    network: spec.network,
                },
            );
            return Ok(());
        }
        self.check_disk_watermark(limits)?;
        // No host mounts. No docker.sock. Read-only rootfs + tmpfs /work.
        let tmp_mnt = format!("/tmp:rw,noexec,nosuid,size={}", limits.tmp_tmpfs);
        let run_mnt = format!("/run:rw,nosuid,size={}", limits.run_tmpfs);
        let work_mnt = format!("/work:rw,exec,nosuid,size={}", limits.work_tmpfs);
        let pids = limits.pids.to_string();
        let mut args = vec![
            "run".into(),
            "-d".into(),
            "--name".into(),
            name.into(),
            "--label".into(),
            "tb.managed=1".into(),
            "--label".into(),
            "tb=1".into(),
            "--read-only".into(),
            "--tmpfs".into(),
            tmp_mnt,
            "--tmpfs".into(),
            run_mnt,
            "--tmpfs".into(),
            work_mnt,
            "-w".into(),
            "/work".into(),
            "--cap-drop".into(),
            "ALL".into(),
            "--security-opt".into(),
            "no-new-privileges".into(),
            "--pids-limit".into(),
            pids,
            "--memory".into(),
            limits.memory.clone(),
            "--cpus".into(),
            limits.cpus.clone(),
        ];
        if spec.network == NetworkMode::None {
            args.push("--network".into());
            args.push("none".into());
        }
        args.push(spec.image.clone());
        args.push("sleep".into());
        args.push("infinity".into());
        let output = Command::new(self.engine.bin())
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .with_context(|| format!("spawn {} run", self.engine))?;
        if !output.status.success() {
            bail!(
                "{} run {name} failed: {} {}",
                self.engine,
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        info!(
            %name,
            image = %spec.image,
            network = %spec.network,
            engine = %self.engine,
            "container created"
        );
        Ok(())
    }

    pub async fn remove_container(&self, name: &str) -> Result<()> {
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            w.containers.remove(name);
            return Ok(());
        }
        let _ = Command::new(self.engine.bin())
            .args(["rm", "-f", name])
            .status()
            .await;
        Ok(())
    }

    pub async fn inspect_running(&self, name: &str) -> Result<bool> {
        if self.engine == Engine::Mock {
            let w = self.mock.lock().unwrap();
            return Ok(w.containers.get(name).map(|c| c.running).unwrap_or(false));
        }
        let out = Command::new(self.engine.bin())
            .args(["inspect", "-f", "{{.State.Running}}", name])
            .output()
            .await?;
        if !out.status.success() {
            return Ok(false);
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim() == "true")
    }

    pub async fn exec(
        &self,
        name: &str,
        argv: &[String],
        cwd: Option<&str>,
        timeout: Option<Duration>,
    ) -> Result<ExecResult> {
        if argv.is_empty() {
            bail!("argv required");
        }
        if self.engine == Engine::Mock {
            return self.mock_exec(name, argv, cwd);
        }
        let mut cmdv: Vec<String> = vec!["exec".into()];
        if let Some(cwd) = cwd {
            cmdv.push("-w".into());
            cmdv.push(sanitize_path(cwd)?.display().to_string());
        }
        cmdv.push(name.into());
        cmdv.extend(argv.iter().cloned());
        self.exec_raw_vec(name, &cmdv, timeout).await
    }

    async fn exec_raw(
        &self,
        name: &str,
        argv: &[&str],
        timeout: Option<Duration>,
    ) -> Result<ExecResult> {
        let mut cmdv = vec!["exec".into(), name.into()];
        cmdv.extend(argv.iter().map(|s| (*s).to_string()));
        self.exec_raw_vec(name, &cmdv, timeout).await
    }

    async fn exec_raw_vec(
        &self,
        _name: &str,
        cmdv: &[String],
        timeout: Option<Duration>,
    ) -> Result<ExecResult> {
        let mut cmd = Command::new(self.engine.bin());
        cmd.args(cmdv).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = cmd.spawn().context("spawn exec")?;
        let output = if let Some(t) = timeout {
            match tokio::time::timeout(t, child.wait_with_output()).await {
                Ok(o) => o?,
                Err(_) => bail!("exec timed out"),
            }
        } else {
            child.wait_with_output().await?
        };
        Ok(ExecResult {
            exit_code: output.status.code().unwrap_or(1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn mock_exec(&self, name: &str, argv: &[String], _cwd: Option<&str>) -> Result<ExecResult> {
        let mut w = self.mock.lock().unwrap();
        let c = w
            .containers
            .get_mut(name)
            .ok_or_else(|| anyhow::anyhow!("no container {name}"))?;
        if mock_is_network_probe(argv) && c.network == NetworkMode::None {
            return Ok(ExecResult {
                exit_code: 1,
                stdout: String::new(),
                stderr: "Network unreachable\n".into(),
            });
        }
        if mock_is_rootfs_write(argv) {
            return Ok(ExecResult {
                exit_code: 1,
                stdout: String::new(),
                stderr: "Read-only file system\n".into(),
            });
        }
        if argv.first().map(String::as_str) == Some("echo") {
            let mut s = argv.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
            s.push('\n');
            return Ok(ExecResult {
                exit_code: 0,
                stdout: s,
                stderr: String::new(),
            });
        }
        if argv == ["true"] || argv.first().map(String::as_str) == Some("mkdir") {
            return Ok(ExecResult {
                exit_code: 0,
                stdout: String::new(),
                stderr: String::new(),
            });
        }
        if argv.first().map(String::as_str) == Some("ls") {
            let path = argv.get(1).map(String::as_str).unwrap_or("/work");
            let prefix = PathBuf::from(path);
            let mut names: Vec<String> = c
                .files
                .keys()
                .filter(|p| p.starts_with(&prefix) || p.parent() == Some(prefix.as_path()))
                .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .collect();
            names.sort();
            names.dedup();
            return Ok(ExecResult {
                exit_code: 0,
                stdout: names.join("\n"),
                stderr: String::new(),
            });
        }
        let _ = c;
        Ok(ExecResult {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
        })
    }

    pub async fn fs_read(&self, name: &str, path: &str) -> Result<Vec<u8>> {
        let path = sanitize_path(path)?;
        if self.engine == Engine::Mock {
            let w = self.mock.lock().unwrap();
            let c = w
                .containers
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("no container"))?;
            return c
                .files
                .get(&path)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("not found"));
        }
        let out = self
            .exec_raw(
                name,
                &["cat", &path.display().to_string()],
                Some(Duration::from_secs(30)),
            )
            .await?;
        if out.exit_code != 0 {
            bail!("fs_read: {}", out.stderr);
        }
        Ok(out.stdout.into_bytes())
    }

    pub async fn fs_write(&self, name: &str, path: &str, content: &[u8]) -> Result<()> {
        let path = sanitize_path(path)?;
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            let c = w
                .containers
                .get_mut(name)
                .ok_or_else(|| anyhow::anyhow!("no container"))?;
            c.files.insert(path, content.to_vec());
            return Ok(());
        }
        let b64 = base64::engine::general_purpose::STANDARD.encode(content);
        let parent = path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "/work".into());
        let dest = path.display().to_string();
        let script = format!("mkdir -p {parent} && echo {b64} | base64 -d > {dest}");
        let out = self
            .exec_raw(name, &["sh", "-c", &script], Some(Duration::from_secs(30)))
            .await?;
        if out.exit_code != 0 {
            bail!("fs_write: {}", out.stderr);
        }
        Ok(())
    }

    pub async fn fs_list(&self, name: &str, path: &str) -> Result<Vec<String>> {
        let path = sanitize_path(path)?;
        if self.engine == Engine::Mock {
            let w = self.mock.lock().unwrap();
            let c = w
                .containers
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("no container"))?;
            let mut names: Vec<String> = c
                .files
                .keys()
                .filter(|p| p.parent() == Some(path.as_path()) || *p == &path)
                .map(|p| p.display().to_string())
                .collect();
            names.sort();
            return Ok(names);
        }
        let out = self
            .exec_raw(
                name,
                &["ls", "-1", &path.display().to_string()],
                Some(Duration::from_secs(15)),
            )
            .await?;
        if out.exit_code != 0 {
            bail!("fs_list: {}", out.stderr);
        }
        Ok(out
            .stdout
            .lines()
            .filter(|l| !l.is_empty())
            .map(|s| s.to_string())
            .collect())
    }

    pub async fn proc_start(
        &self,
        name: &str,
        proc_id: &str,
        argv: &[String],
        cwd: Option<&str>,
    ) -> Result<ProcInfo> {
        if argv.is_empty() {
            bail!("argv required");
        }
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            let c = w
                .containers
                .get_mut(name)
                .ok_or_else(|| anyhow::anyhow!("no container"))?;
            let info = ProcInfo {
                proc_id: proc_id.into(),
                pid: Some(1000),
                argv: argv.to_vec(),
                state: "running".into(),
            };
            c.procs.insert(proc_id.into(), info.clone());
            return Ok(info);
        }
        let joined = shell_join(argv);
        let cwd = cwd
            .map(sanitize_path)
            .transpose()?
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "/work".into());
        let log = format!("/tmp/tb-proc-{proc_id}.log");
        let script = format!("mkdir -p /tmp && cd {cwd} && nohup {joined} > {log} 2>&1 & echo $!");
        let out = self
            .exec_raw(name, &["sh", "-c", &script], Some(Duration::from_secs(15)))
            .await?;
        if out.exit_code != 0 {
            bail!("proc_start: {}", out.stderr);
        }
        let pid = out.stdout.trim().parse::<i32>().ok();
        Ok(ProcInfo {
            proc_id: proc_id.into(),
            pid,
            argv: argv.to_vec(),
            state: "running".into(),
        })
    }

    pub async fn proc_stop(&self, name: &str, proc: &ProcInfo) -> Result<()> {
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            if let Some(c) = w.containers.get_mut(name) {
                if let Some(p) = c.procs.get_mut(&proc.proc_id) {
                    p.state = "stopped".into();
                }
            }
            return Ok(());
        }
        if let Some(pid) = proc.pid {
            let _ = self
                .exec_raw(
                    name,
                    &["kill", &pid.to_string()],
                    Some(Duration::from_secs(10)),
                )
                .await;
        }
        Ok(())
    }

    pub async fn logs(
        &self,
        name: &str,
        proc_id: Option<&str>,
        tail: Option<u32>,
    ) -> Result<String> {
        if self.engine == Engine::Mock {
            return Ok(String::new());
        }
        if let Some(proc_id) = proc_id {
            let log = format!("/tmp/tb-proc-{proc_id}.log");
            let out = self
                .exec_raw(name, &["cat", &log], Some(Duration::from_secs(15)))
                .await?;
            return Ok(out.stdout);
        }
        let tail_s = tail.unwrap_or(200).to_string();
        let out = Command::new(self.engine.bin())
            .args(["logs", "--tail", &tail_s, name])
            .output()
            .await?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub async fn ingest_artifacts(
        &self,
        name: &str,
        git: Option<&str>,
        url: Option<&str>,
    ) -> ArtifactStatus {
        if let Some(git) = git {
            if self.engine == Engine::Mock {
                return ArtifactStatus {
                    kind: "git".into(),
                    status: "stub".into(),
                    detail: Some(git.into()),
                };
            }
            let script = format!(
                "apk add --no-cache git >/dev/null 2>&1 || true; git clone --depth 1 {git} /work 2>&1"
            );
            match self
                .exec_raw(name, &["sh", "-c", &script], Some(Duration::from_secs(120)))
                .await
            {
                Ok(o) if o.exit_code == 0 => {
                    return ArtifactStatus {
                        kind: "git".into(),
                        status: "ok".into(),
                        detail: Some(git.into()),
                    };
                }
                Ok(o) => {
                    warn!(stderr = %o.stderr, "git clone failed");
                    return ArtifactStatus {
                        kind: "git".into(),
                        status: "stub".into(),
                        detail: Some(o.stderr.chars().take(200).collect()),
                    };
                }
                Err(e) => {
                    return ArtifactStatus {
                        kind: "git".into(),
                        status: "stub".into(),
                        detail: Some(e.to_string()),
                    };
                }
            }
        }
        if let Some(url) = url {
            return ArtifactStatus {
                kind: "url".into(),
                status: "stub".into(),
                detail: Some(url.into()),
            };
        }
        ArtifactStatus {
            kind: "none".into(),
            status: "ok".into(),
            detail: None,
        }
    }

    pub async fn ports(&self, name: &str) -> Result<Vec<String>> {
        if self.engine == Engine::Mock {
            return Ok(vec![]);
        }
        let out = Command::new(self.engine.bin())
            .args(["port", name])
            .output()
            .await?;
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .map(|s| s.to_string())
            .collect())
    }
}

fn mock_is_network_probe(argv: &[String]) -> bool {
    match argv.first().map(String::as_str) {
        Some("wget" | "nc" | "curl" | "ping") => true,
        Some("sh") if argv.get(1).map(String::as_str) == Some("-c") => argv
            .get(2)
            .is_some_and(|s| s.contains("wget") || s.contains("nc ") || s.contains("curl")),
        _ => false,
    }
}

fn mock_is_rootfs_write(argv: &[String]) -> bool {
    if argv.first().map(String::as_str) == Some("touch") {
        return argv.get(1).is_some_and(|p| !writable_sandbox_path(p));
    }
    if argv.first().map(String::as_str) == Some("sh")
        && argv.get(1).map(String::as_str) == Some("-c")
    {
        if let Some(script) = argv.get(2) {
            for token in script.split_whitespace() {
                let path = token.trim_start_matches('>');
                if (token.contains('>') || token.starts_with('/'))
                    && path.starts_with('/')
                    && !writable_sandbox_path(path)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn writable_sandbox_path(p: &str) -> bool {
    p == "/work" || p.starts_with("/work/") || p == "/tmp" || p.starts_with("/tmp/")
}

pub fn sanitize_path(p: &str) -> Result<PathBuf> {
    if p.is_empty() {
        return Ok(PathBuf::from("/work"));
    }
    let path = if p.starts_with('/') {
        PathBuf::from(p)
    } else {
        PathBuf::from("/work").join(p)
    };
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        bail!("path must not contain ..");
    }
    if !(path.starts_with("/work") || path.starts_with("/tmp")) {
        bail!("path must be under /work or /tmp");
    }
    Ok(path)
}

fn shell_join(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            if a.chars().all(|c| {
                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '=' | ':')
            }) {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_parent_dir() {
        assert!(sanitize_path("/work/../etc/passwd").is_err());
        assert!(sanitize_path("../../etc").is_err());
        assert!(sanitize_path("/etc/passwd").is_err());
        assert!(sanitize_path("ok.txt").unwrap().starts_with("/work"));
    }

    #[test]
    fn parses_df_capacity() {
        let out = "Filesystem     1024-blocks     Used Available Capacity Mounted on\n\
                   /dev/sda1         1000000   850000    150000      85% /\n";
        assert_eq!(parse_df_pcent(out).unwrap(), 85);
        let s = parse_df_stats(out).unwrap();
        assert_eq!(s.used_pct, 85);
        assert_eq!(s.available_kib, 150_000);
    }

    #[test]
    fn watermark_path_uses_fallback_when_no_runtime() {
        if std::env::var("TB_DISK_WATERMARK_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .is_some()
        {
            return;
        }
        let p = disk_watermark_path(Engine::Mock, Path::new("/tmp/tb-state"));
        assert_eq!(p, PathBuf::from("/tmp/tb-state"));
    }
}
