//! Persist iroh `SecretKey` at mode 0600. Copied from harmonics `dialtone-core`
//! identity so CI does not need a private git dependency.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use iroh::SecretKey;

pub struct Identity {
    pub secret: SecretKey,
    pub path: PathBuf,
}

impl Identity {
    pub fn load_or_create(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        fs::create_dir_all(dir).with_context(|| format!("mkdir {}", dir.display()))?;
        let path = dir.join("secret.key");
        let secret = if path.exists() {
            read_secret(&path)?
        } else {
            match create_secret(&path) {
                Ok(secret) => secret,
                Err(e) if path.exists() => {
                    read_secret(&path).with_context(|| format!("after race: {e}"))?
                }
                Err(e) => return Err(e),
            }
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
                .with_context(|| format!("chmod 0600 {}", path.display()))?;
        }
        Ok(Self { secret, path })
    }

    pub fn generate_ephemeral() -> Self {
        Self {
            secret: random_secret(),
            path: PathBuf::from("/dev/null"),
        }
    }

    pub fn endpoint_id(&self) -> iroh::EndpointId {
        self.secret.public()
    }
}

fn read_secret(path: &Path) -> Result<SecretKey> {
    let mut f = OpenOptions::new()
        .read(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    let mut buf = [0u8; 32];
    f.read_exact(&mut buf).context("read secret")?;
    Ok(SecretKey::from_bytes(&buf))
}

fn create_secret(path: &Path) -> Result<SecretKey> {
    let secret = random_secret();
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    f.write_all(&secret.to_bytes()).context("write secret")?;
    f.sync_all().ok();
    Ok(secret)
}

fn random_secret() -> SecretKey {
    SecretKey::from_bytes(&random_32())
}

fn random_32() -> [u8; 32] {
    let mut buf = [0u8; 32];
    #[cfg(unix)]
    {
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            if f.read_exact(&mut buf).is_ok() {
                return buf;
            }
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1);
    for (i, b) in buf.iter_mut().enumerate() {
        *b = ((nanos >> ((i % 16) * 8)) as u8)
            .wrapping_add(i as u8)
            .wrapping_mul(17);
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persist_roundtrip() {
        let dir = tempfile_dir();
        let a = Identity::load_or_create(&dir).unwrap();
        let b = Identity::load_or_create(&dir).unwrap();
        assert_eq!(a.endpoint_id(), b.endpoint_id());
    }

    fn tempfile_dir() -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("tb-ident-{}", uuid::Uuid::new_v4()));
        p
    }
}
