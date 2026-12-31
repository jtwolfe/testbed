use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

use tb_proto::error::{ErrorBody, ErrorCode};
use tb_proto::policy::{evaluate_requested_scopes, idle_ttl_from_env};
use tb_proto::SessionInfo;

#[derive(Default)]
pub struct SessionOpen {
    pub label: Option<String>,
    pub bot_name: Option<String>,
    pub project: Option<String>,
    pub purpose: Option<String>,
    pub requested_scopes: Vec<String>,
    pub ttl_secs: Option<u64>,
}

pub struct SessionStore {
    ttl: Duration,
    idle: Duration,
    inner: Mutex<HashMap<String, SessionInfo>>,
}

impl SessionStore {
    pub fn new(ttl: Duration) -> Self {
        Self::with_idle(ttl, Duration::from_secs(idle_ttl_from_env()))
    }

    pub fn with_idle(ttl: Duration, idle: Duration) -> Self {
        Self {
            ttl,
            idle,
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub fn idle_ttl(&self) -> Duration {
        self.idle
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
            .retain(|_, s| s.state == "open" && s.expires_at > now && s.idle_deadline() > now);
    }

    pub async fn open(&self, args: SessionOpen) -> SessionInfo {
        let now = Utc::now();
        let ttl = args
            .ttl_secs
            .unwrap_or(self.ttl.as_secs())
            .min(self.ttl.as_secs());
        let bot = args.bot_name.clone().or_else(|| args.label.clone());
        let verdict = evaluate_requested_scopes(&args.requested_scopes);
        let info = SessionInfo {
            session: format!("s{}", Uuid::new_v4().simple()),
            created_at: now,
            expires_at: i64::try_from(ttl)
                .ok()
                .and_then(TimeDelta::try_seconds)
                .and_then(|d| now.checked_add_signed(d))
                .unwrap_or(now),
            state: "open".into(),
            label: args.label.or_else(|| bot.clone()),
            bot_name: bot,
            project: args.project,
            purpose: args.purpose,
            requested_scopes: args.requested_scopes.clone(),
            granted_scopes: verdict.granted,
            pending_scopes: verdict.pending,
            denied_scopes: verdict.denied.into_iter().map(|(s, _)| s).collect(),
            last_used_at: now,
            idle_ttl_secs: self.idle.as_secs(),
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
        let now = Utc::now();
        if now >= info.expires_at {
            info.state = "expired".into();
            return Err(ErrorBody::new(ErrorCode::EXPIRED, "session expired", rid));
        }
        if now >= info.idle_deadline() {
            info.state = "expired".into();
            return Err(ErrorBody::new(
                ErrorCode::EXPIRED,
                "session idle timeout",
                rid,
            ));
        }
        info.last_used_at = now;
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
        let info = s
            .open(SessionOpen {
                label: Some("t".into()),
                ..Default::default()
            })
            .await;
        assert!(s.get(&info.session, "r").await.is_ok());
        s.close(&info.session, "r").await.unwrap();
        assert!(s.get(&info.session, "r").await.is_err());
    }

    #[tokio::test]
    async fn grants_only_auto_scopes_and_records_denials() {
        let s = SessionStore::new(Duration::from_secs(60));
        let info = s
            .open(SessionOpen {
                requested_scopes: vec![
                    "run".into(),
                    "net:egress".into(),
                    "admin".into(),
                    "mystery".into(),
                ],
                ..Default::default()
            })
            .await;
        assert_eq!(info.granted_scopes, vec!["run"]);
        assert_eq!(info.pending_scopes, vec!["net:egress"]);
        assert!(info.denied_scopes.contains(&"admin".into()));
        assert!(info.denied_scopes.contains(&"mystery".into()));
    }

    #[tokio::test]
    async fn idle_timeout_expires_session() {
        let s = SessionStore::with_idle(Duration::from_secs(60), Duration::from_millis(40));
        let info = s.open(SessionOpen::default()).await;
        tokio::time::sleep(Duration::from_millis(80)).await;
        let err = s.get(&info.session, "r").await.unwrap_err();
        assert_eq!(err.code, ErrorCode::EXPIRED);
        assert!(err.message.contains("idle"));
    }
}
