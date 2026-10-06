use std::collections::HashMap;
use std::path::{Component, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use base64::Engine as _;
use tokio::process::Command;
use tracing::{info, warn};

use tb_proto::{ArtifactStatus, ExecResult, ProcInfo};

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

pub struct Runtime {
    pub engine: Engine,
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
}

impl Runtime {
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            mock: Mutex::new(MockWorld::default()),
        }
    }

    pub async fn create_container(&self, name: &str, image: &str) -> Result<()> {
        if self.engine == Engine::Mock {
            let mut w = self.mock.lock().unwrap();
            w.containers.insert(
                name.into(),
                MockContainer {
                    files: HashMap::from([(PathBuf::from("/work/.keep"), b"".to_vec())]),
                    running: true,
                    procs: HashMap::new(),
                },
            );
            return Ok(());
        }
        // No host mounts. No docker.sock. Throwaway, labeled, memory-capped.
        let status = Command::new(self.engine.bin())
            .args([
                "run",
                "-d",
                "--name",
                name,
                "--label",
                "tb.managed=1",
                "--label",
                "tb=1",
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
                "--pids-limit",
                "256",
                "--memory",
                "512m",
                "--cpus",
                "1",
                image,
                "sleep",
                "infinity",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .status()
            .await
            .with_context(|| format!("spawn {} run", self.engine))?;
        if !status.success() {
            bail!("{} run {name} failed: {status}", self.engine);
        }
        let _ = self
            .exec_raw(
                name,
                &["mkdir", "-p", "/work"],
                Some(Duration::from_secs(15)),
            )
            .await;
        info!(%name, %image, engine = %self.engine, "container created");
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
}
