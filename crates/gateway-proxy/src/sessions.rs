use gateway_oauth::Principal;
use gateway_storage::{config::Target, opaque};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
#[derive(Clone)]
pub struct Session {
    project: String,
    route: String,
    who: Principal,
    policy: i64,
    pub upstream: Option<String>,
    pub protocol: String,
    pub cancel: CancellationToken,
    last: Instant,
}
impl Session {
    pub fn new(t: &Target, who: Principal, upstream: Option<String>, protocol: String) -> Self {
        Self {
            project: t.route.project_id.clone(),
            route: t.route.id.clone(),
            policy: t.policy.revision,
            who,
            upstream,
            protocol,
            cancel: CancellationToken::new(),
            last: Instant::now(),
        }
    }
}
#[derive(Clone)]
pub struct Sessions {
    inner: Arc<Mutex<HashMap<String, Session>>>,
    high: usize,
    ttl: Duration,
}
impl Default for Sessions {
    fn default() -> Self {
        Self {
            inner: Default::default(),
            high: 1024,
            ttl: Duration::from_secs(1800),
        }
    }
}
impl Sessions {
    pub fn cleanup(&self) {
        self.remove_if(|s| s.last.elapsed() >= self.ttl)
    }
    fn remove_if(&self, f: impl Fn(&Session) -> bool) {
        self.inner.lock().unwrap().retain(|_, s| {
            if f(s) {
                s.cancel.cancel();
                false
            } else {
                true
            }
        })
    }
    pub fn project(&self, id: &str) {
        self.remove_if(|s| s.project == id)
    }
    pub fn grant(&self, id: &str) {
        self.remove_if(|s| s.who.grant == id)
    }
    pub fn insert(&self, s: Session) -> String {
        self.cleanup();
        let mut map = self.inner.lock().unwrap();
        if map.len() >= self.high {
            let mut times: Vec<_> = map.iter().map(|(k, s)| (s.last, k.clone())).collect();
            times.sort_unstable();
            for (_, k) in times.into_iter().take(self.high / 4 + 1) {
                map.remove(&k).unwrap().cancel.cancel()
            }
        }
        let key = opaque();
        map.insert(key.clone(), s);
        key
    }
    pub fn get(
        &self,
        key: &str,
        t: &Target,
        who: &Principal,
        version: Option<&str>,
    ) -> Option<Session> {
        self.cleanup();
        let mut map = self.inner.lock().unwrap();
        let s = map.get_mut(key)?;
        if s.project != t.route.project_id
            || s.route != t.route.id
            || s.policy != t.policy.revision
            || &s.who != who
            || version.is_some_and(|v| v != s.protocol)
        {
            return None;
        }
        s.last = Instant::now();
        Some(s.clone())
    }
    pub fn delete(&self, key: &str) {
        if let Some(s) = self.inner.lock().unwrap().remove(key) {
            s.cancel.cancel()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn item(grant: &str, age: u64) -> Session {
        Session {
            project: "p".into(),
            route: "r".into(),
            who: Principal {
                grant: grant.into(),
                client: "c".into(),
            },
            policy: 1,
            upstream: None,
            protocol: "v".into(),
            last: Instant::now() - Duration::from_secs(age),
            cancel: CancellationToken::new(),
        }
    }
    #[test]
    fn bounded_sessions_cancel_on_eviction_expiry_and_revoke() {
        let cache = Sessions {
            high: 3,
            ttl: Duration::from_secs(60),
            ..Default::default()
        };
        let oldest = item("a", 12);
        let recent = item("b", 1);
        cache.insert(oldest.clone());
        cache.insert(recent.clone());
        cache.insert(item("b", 5));
        cache.insert(item("c", 0));
        assert!(oldest.cancel.is_cancelled());
        assert!(!recent.cancel.is_cancelled());
        let expired = item("d", 120);
        cache.insert(expired.clone());
        cache.cleanup();
        assert!(expired.cancel.is_cancelled());
        cache.grant("b");
        assert!(recent.cancel.is_cancelled());
    }
}
