//! Temporary 24h bearer (M3 shortcut). Fail-closed: missing/expired token rejects MCP requests.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Result};
use http::HeaderValue;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

const TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Clone, Serialize, Deserialize)]
pub struct Bearer {
    pub token: String,
    pub issued_at: u64,
}

impl Bearer {
    pub fn load_or_create(state_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(state_dir)?;
        let path = state_dir.join("bearer.json");
        if let Ok(raw) = std::env::var("TB_BEARER_TOKEN") {
            if raw.is_empty() {
                bail!("TB_BEARER_TOKEN is empty (fail-closed)");
            }
            let issued_at = now_secs();
            let b = Self {
                token: raw,
                issued_at,
            };
            b.save(&path)?;
            return Ok(b);
        }
        if path.exists() {
            let file = std::fs::File::open(path)?;
            restrict(&file)?;
            let b: Self = serde_json::from_reader(file)?;
            return Ok(b);
        }
        let token = random_token()?;
        let b = Self {
            token,
            issued_at: now_secs(),
        };
        b.save(&path)?;
        Ok(b)
    }

    fn save(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        restrict(&file)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn expired(&self) -> bool {
        now_secs().saturating_sub(self.issued_at) > TTL_SECS
    }

    pub fn check(&self, header: Option<&HeaderValue>) -> Result<()> {
        if self.expired() {
            bail!("bearer expired (24h M3 shortcut)");
        }
        if self.token.is_empty() {
            bail!("no bearer configured (fail-closed)");
        }
        let Some(h) = header.and_then(|v| v.to_str().ok()) else {
            bail!("missing Authorization bearer");
        };
        let Some(got) = h.strip_prefix("Bearer ") else {
            bail!("Authorization must be Bearer");
        };
        let a = got.as_bytes();
        let b = self.token.as_bytes();
        if a.len() != b.len() || !bool::from(a.ct_eq(b)) {
            bail!("bearer mismatch");
        }
        Ok(())
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn restrict(_file: &std::fs::File) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        _file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn random_token() -> Result<String> {
    let mut buf = [0; 32];
    getrandom::fill(&mut buf).map_err(|e| anyhow::anyhow!("bearer entropy unavailable: {e}"))?;
    Ok(hex::encode(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_closed_missing_header() {
        let b = Bearer {
            token: "abc".into(),
            issued_at: now_secs(),
        };
        assert!(b.check(None).is_err());
        let h = HeaderValue::from_static("Bearer abc");
        assert!(b.check(Some(&h)).is_ok());
    }

    #[test]
    fn expired_fails() {
        let b = Bearer {
            token: "abc".into(),
            issued_at: 1,
        };
        let h = HeaderValue::from_static("Bearer abc");
        assert!(b.check(Some(&h)).is_err());
    }
}
