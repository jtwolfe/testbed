use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use chrono::Utc;
use serde_json::json;

pub struct AuditLog {
    file: Mutex<File>,
    pub path: PathBuf,
}

impl AuditLog {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            file: Mutex::new(file),
            path,
        })
    }

    pub fn record(
        &self,
        request_id: &str,
        tool: &str,
        session: Option<&str>,
        detail: serde_json::Value,
    ) {
        let line = json!({
            "ts": Utc::now().to_rfc3339(),
            "request_id": request_id,
            "tool": tool,
            "session": session,
            "detail": detail,
        });
        if let Ok(mut f) = self.file.lock() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}
