use anyhow::{Result, ensure};
use gateway_api::{DoctorItem, DoctorResponse, TunnelStatusSummary};
use gateway_storage::{Store, config};
use std::{sync::Arc, time::Duration};
use tokio::sync::RwLock;
use windows_service::{
    service::ServiceAccess,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

pub const DEFAULT_URL: &str = "http://127.0.0.1:20241/ready";
pub const DEFAULT_SERVICE: &str = "Cloudflared";

#[derive(Clone)]
pub struct Monitor {
    client: reqwest::Client,
    pub latest: Arc<RwLock<TunnelStatusSummary>>,
}

impl Monitor {
    pub fn new(ready_url: String, observed_service: String) -> Result<Self> {
        let url = url::Url::parse(&ready_url)?;
        let local = match url.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        ensure!(local && url.scheme() == "http" && url.username().is_empty()
            && url.password().is_none() && url.query().is_none() && url.fragment().is_none(),
            "readiness URL must use a loopback address");
        ensure!(!observed_service.trim().is_empty() && !observed_service.contains('\0'));
        let client = reqwest::Client::builder()
            .no_proxy().redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(3)).build()?;
        Ok(Self {
            client,
            latest: Arc::new(RwLock::new(TunnelStatusSummary {
                ready_url, observed_service, reachable: false, ready_connections: None,
                service_state: None, status: None, observed_at: None,
                note: Some("等待首次观测".into()),
            })),
        })
    }

    async fn sample(&self) {
        let mut sample = self.latest.read().await.clone();
        let name = sample.observed_service.clone();
        let scm = tokio::task::spawn_blocking(move || -> Result<String> {
            let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
            let service = manager.open_service(name, ServiceAccess::QUERY_STATUS)?;
            Ok(format!("{:?}", service.query_status()?.current_state))
        });
        sample.status = None;
        sample.ready_connections = None;
        sample.reachable = false;
        let mut notes = vec![];
        match self.client.get(&sample.ready_url).send().await {
            Err(_) => notes.push("readiness 不可达"),
            Ok(mut response) => {
                sample.reachable = true;
                if !response.status().is_success() { notes.push("readiness HTTP 非成功状态"); }
                let mut body = Vec::new();
                let parsed = loop {
                    match response.chunk().await {
                        Ok(Some(chunk)) if body.len() + chunk.len() <= 16384 => body.extend_from_slice(&chunk),
                        Ok(None) => break serde_json::from_slice::<serde_json::Value>(&body).ok(),
                        _ => break None,
                    }
                };
                if let Some(v) = parsed {
                    sample.status = v["status"].as_str().filter(|s| s.len() <= 64).map(str::to_owned);
                    sample.ready_connections = v["readyConnections"].as_u64().and_then(|n| n.try_into().ok());
                }
                if sample.status.is_none() || sample.ready_connections.is_none() {
                    notes.push("readiness 响应无效");
                }
            }
        }
        sample.service_state = scm.await.ok().and_then(Result::ok);
        if sample.service_state.is_none() { notes.push("无法读取服务状态"); }
        sample.note = (!notes.is_empty()).then(|| notes.join("，"));
        sample.observed_at = Some(chrono::Utc::now());
        *self.latest.write().await = sample;
    }

    pub async fn run(&self) {
        loop {
            self.sample().await;
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    }

    pub async fn doctor(&self, db: &Store) -> Result<DoctorResponse> {
        let tunnel = self.latest.read().await.clone();
        let store = db.clone();
        db.tx(move |c| {
            let mut items = vec![];
            let mut add = |code: &str, ok: bool, message: String, project_id| {
                items.push(DoctorItem {
                    code: code.into(), level: if ok { "ok" } else { "warning" }.into(),
                    message, project_id,
                });
            };
            let owner = config::owner_ready(c)?;
            add("owner", owner, if owner { "所有者已初始化" } else { "尚未初始化所有者" }.into(), None);
            let mode: String = c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            add("database_wal", mode.eq_ignore_ascii_case("wal"), mode, None);
            add("key_protection", store.protection == "dpapi-current-user", store.protection.into(), None);
            if store.has_plaintext_key() {
                add("legacy_key", false, "请核对并妥善处置旧明文 master.key".into(), None);
            }
            let ready = tunnel.note.is_none() && tunnel.service_state.as_deref() == Some("Running")
                && tunnel.ready_connections.unwrap_or(0) > 0
                && tunnel.status.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("ready") || v.eq_ignore_ascii_case("ok"));
            add("tunnel", ready, format!("{} / {} / {} / 连接数 {:?} {}",
                tunnel.observed_service, tunnel.service_state.as_deref().unwrap_or("unknown"),
                tunnel.status.as_deref().unwrap_or("unknown"), tunnel.ready_connections,
                tunnel.note.as_deref().unwrap_or("")), None);
            let routes = config::routes(c, None)?;
            let published: Vec<_> = routes.iter().filter(|r| r.published).collect();
            add("published_routes", true, format!("已发布 {} 条路由", published.len()), None);
            for route in published {
                add("published_route", true, route.resource_uri.clone(), Some(route.project_id.clone()));
            }
            for pid in config::list(c, "SELECT id FROM projects WHERE legacy_public_url IS NOT NULL ORDER BY slug",
                [], |r| r.get::<_, String>(0))? {
                add("legacy_entry", false, "项目仍配置旧直连入口，请核对暴露范围".into(), Some(pid));
            }
            Ok(DoctorResponse { items })
        }).await
    }
}
