use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

use tb_proto::error::{ErrorBody, ErrorCode};
use tb_proto::SessionInfo;

pub struct SessionStore {
    ttl: Duration,
    inner: Mutex<HashMap<String, SessionInfo>>,
}

impl SessionStore {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub fn spawn_reaper(self: &Arc<Self>, interval: Duration, mut rx: watch::Receiver<bool>) {
        let store = self.clone();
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
                store.reap().await;
            }
        });
    }

    async fn reap(&self) {
        let now = Utc::now();
        self.inner
            .lock()
            .await
            .retain(|_, s| s.expires_at > now && s.state == "open");
    }

    pub async fn open(&self, label: Option<String>, ttl_secs: Option<u64>) -> SessionInfo {
        let now = Utc::now();
        let ttl = ttl_secs.unwrap_or(self.ttl.as_secs());
        let info = SessionInfo {
            session: format!("s{}", Uuid::new_v4().simple()),
            created_at: now,
            expires_at: now + TimeDelta::seconds(ttl as i64),
            state: "open".into(),
            label,
        };
        self.inner
            .lock()
            .await
            .insert(info.session.clone(), info.clone());
        info
    }

    pub async fn get(&self, session: &str, rid: &str) -> Result<SessionInfo, ErrorBody> {
        let mut inner = self.inner.lock().await;
        let info = inner
            .get_mut(session)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "session not found", rid))?;
        if info.state != "open" {
            return Err(ErrorBody::new(ErrorCode::EXPIRED, "session closed", rid));
        }
        if Utc::now() >= info.expires_at {
            info.state = "expired".into();
            return Err(ErrorBody::new(ErrorCode::EXPIRED, "session expired", rid));
        }
        Ok(info.clone())
    }

    pub async fn close(&self, session: &str, rid: &str) -> Result<SessionInfo, ErrorBody> {
        let mut inner = self.inner.lock().await;
        let info = inner
            .get_mut(session)
            .ok_or_else(|| ErrorBody::new(ErrorCode::NOT_FOUND, "session not found", rid))?;
        info.state = "closed".into();
        Ok(info.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn open_and_require() {
        let s = SessionStore::new(Duration::from_secs(60));
        let info = s.open(Some("t".into()), None).await;
        assert!(s.get(&info.session, "r").await.is_ok());
        s.close(&info.session, "r").await.unwrap();
        assert!(s.get(&info.session, "r").await.is_err());
    }
}
