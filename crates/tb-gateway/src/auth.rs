//! Temporary 24h bearer (M3 shortcut). Fail-closed: missing/expired token rejects writes.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Result};
use http::HeaderValue;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

const TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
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
            std::fs::write(&path, serde_json::to_vec_pretty(&b)?)?;
            return Ok(b);
        }
        if path.exists() {
            let b: Self = serde_json::from_slice(&std::fs::read(&path)?)?;
            return Ok(b);
        }
        let token = random_token();
        let b = Self {
            token,
            issued_at: now_secs(),
        };
        std::fs::write(&path, serde_json::to_vec_pretty(&b)?)?;
        Ok(b)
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

fn random_token() -> String {
    let mut buf = [0u8; 32];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut buf);
    } else {
        let n = now_secs();
        buf[..8].copy_from_slice(&n.to_le_bytes());
    }
    hex::encode(buf)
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
