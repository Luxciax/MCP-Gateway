pub mod health;
use tokio_util::sync::CancellationToken;
use anyhow::Result;
use gateway_api::{ApiError, IpcRequest, IpcResponse, pipe};
use gateway_oauth::OAuth;
use gateway_proxy::Proxy;
use gateway_storage::{
    Store,
    config::{self, field},
    plans,
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    net::windows::named_pipe::NamedPipeServer,
    sync::{RwLock, Semaphore},
    time::timeout,
};
#[derive(Clone)]
pub struct Gateway {
    pub proxy: Proxy,
    pub ttl: gateway_storage::auth::Lifetimes,
    listen: String,
    pub monitor: health::Monitor,
    pub allow_sids: Arc<Vec<String>>,
    health: Arc<RwLock<HashMap<String, gateway_core::HealthDimensions>>>,
}
impl Gateway {
    pub fn new(db: Store, listen: String) -> Result<Self> {
        Ok(Self {
            proxy: Proxy::new(db)?,
            ttl: Default::default(),
            listen,
            monitor: health::Monitor::new(health::DEFAULT_URL.into(), health::DEFAULT_SERVICE.into())?,
            allow_sids: Default::default(),
            health: Default::default(),
        })
    }
    pub fn public(&self) -> axum::Router {
        let sessions = self.proxy.sessions.clone();
        gateway_oauth::router(OAuth {
            db: self.proxy.db.clone(),
            ttl: self.ttl,
            invalidate: Arc::new(move |g| sessions.grant(g)),
        })
        .merge(self.proxy.router())
    }
    async fn dispatch(&self, method: String, v: Value) -> Result<Value> {
        let db = &self.proxy.db;
        match method.as_str() {
            "dashboard.snapshot" => {
                let listen = self.listen.clone();
                let mut dashboard = db.tx(move |c| config::dashboard(c, &listen)).await?;
                dashboard.status.tunnel = self.monitor.latest.read().await.clone();
                let cache = self.health.read().await;
                for item in &mut dashboard.projects {
                    if let Some(live) = cache.get(&item.project.id) {
                        item.health = *live;
                    }
                }
                Ok(json!(dashboard))
            }
            "doctor" => Ok(json!(self.monitor.doctor(db).await?)),
            "backup.create" => Ok(json!(db.create_backup().await?)),
            "recovery.export" => {
                let owner = field(&v, "password")?.to_owned();
                let passphrase = field(&v, "recovery_password")?.to_owned();
                Ok(json!(db.export_recovery(owner, passphrase).await?))
            }
            "owner.init" => {
                db.init_owner(
                    v["username"].as_str().unwrap_or("owner").to_string(),
                    field(&v, "password")?.to_string(),
                )
                .await?;
                Ok(json!({"initialized":true}))
            }
            "project.plan" | "grant.revoke" | "secret.set" => {
                let store = db.clone();
                db.tx(move |c| plans::plan(&store, c, &method, v)).await
            }
            "plan.approve" | "project.apply" => {
                let approve = method == "plan.approve";
                let plan = field(&v, "plan_id")?.to_owned();
                if approve {
                    db.verify(field(&v, "password")?.to_owned()).await?;
                }
                let (pid, revoked) = db.tx(move |c| plans::finish(c, &plan, approve)).await?;
                if let Some(grant) = revoked {
                    self.proxy.sessions.grant(&grant);
                } else if !approve {
                    self.proxy.sessions.project(&pid);
                    self.health.write().await.remove(&pid);
                }
                Ok(json!({"project_id":pid,"approved":approve,"applied":!approve}))
            }
            "project.probe" => {
                let u = db
                    .tx(move |c| {
                        config::detail(c, field(&v, "project_ref")?)?
                            .upstream
                            .ok_or(anyhow::anyhow!("no upstream"))
                    })
                    .await?;
                let report = self.proxy.probe(u).await;
                self.health
                    .write()
                    .await
                    .insert(report.project_id.clone(), report.health.clone());
                Ok(json!(report))
            }
            "client.preregister" => {
                db.tx(move |c| gateway_oauth::register_client(c, field(&v, "issuer_id")?, &v, true))
                    .await
            }
            _ => {
                let listen = self.listen.clone();
                let m = method.clone();
                let mut result = db.tx(move |c| config::manage(c, &m, &v, &listen)).await?;
                if matches!(method.as_str(), "gateway.status" | "health.get") {
                    result["tunnel"] = json!(*self.monitor.latest.read().await);
                }
                if method == "health.get" {
                    result["projects"] = json!(*self.health.read().await);
                    result["process_alive"] = json!(true);
                }
                if method == "project.get" {
                    if let Some(health) = self
                        .health
                        .read()
                        .await
                        .get(result["project"]["id"].as_str().unwrap_or(""))
                    {
                        result["health"] = json!(health);
                    }
                }
                Ok(result)
            }
        }
    }
    pub async fn rpc(&self, r: IpcRequest) -> IpcResponse {
        let ret = if r.jsonrpc == "2.0"
            && !r.id.is_empty()
            && (r.params.is_null() || r.params.is_object())
        {
            self.dispatch(r.method, r.params).await
        } else {
            Err(anyhow::anyhow!("invalid_request"))
        };
        let (result, error) = match ret {
            Ok(data) => (Some(data), None),
            Err(e) => {
                let (code, msg) = match e.to_string().as_str() {
                    "approval_required" => ("APPROVAL_REQUIRED", "请先由所有者确认计划"),
                    "unknown method" => ("METHOD_NOT_FOUND", "管理方法不存在"),
                    "invalid password" => ("ACCESS_DENIED", "所有者验证失败"),
                    _ => ("REQUEST_REJECTED", "参数无效、记录冲突或计划已失效"),
                };
                (
                    None,
                    Some(ApiError {
                        code: code.into(),
                        message: msg.into(),
                        retryable: false,
                        plan_id: None,
                    }),
                )
            }
        };
        IpcResponse {
            jsonrpc: "2.0".into(),
            id: r.id,
            result,
            error,
        }
    }
    async fn serve_one(&self, mut io: NamedPipeServer) -> Result<()> {
        let req = timeout(Duration::from_secs(10), pipe::read(&mut io)).await??;
        pipe::check_client_with_sids(&io, &self.allow_sids)?;
        let result = self.rpc(req).await;
        timeout(Duration::from_secs(10), pipe::write(&mut io, &result)).await??;
        Ok(())
    }
    pub async fn serve_pipe(&self, name: String, next: NamedPipeServer) -> Result<()> {
        self.accept_pipe(name, next, CancellationToken::new()).await
    }

    async fn accept_pipe(&self, name: String, mut next: NamedPipeServer, stop: CancellationToken) -> Result<()> {
        let slots = Arc::new(Semaphore::new(32));
        let mut requests = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                Some(_) = requests.join_next(), if !requests.is_empty() => continue,
                incoming = async {
                    let permit = slots.clone().acquire_owned().await?;
                    next.connect().await?;
                    Ok::<_, anyhow::Error>(permit)
                } => {
                    let permit = incoming?;
                    let io = next;
                    next = pipe::server_with_sids(&name, false, &self.allow_sids)?;
                    let gateway = self.clone();
                    requests.spawn(async move {
                        let _permit = permit;
                        let _ = gateway.serve_one(io).await;
                    });
                }
            }
        }
        drop(next);
        while requests.join_next().await.is_some() {}
        Ok(())
    }

    pub async fn run(self, listener: tokio::net::TcpListener, name: String) -> Result<()> {
        let stop = CancellationToken::new();
        let signal = stop.clone();
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            signal.cancel();
        });
        self.run_until(listener, name, stop, |_| Ok(())).await
    }

    pub async fn run_until(
        self, listener: tokio::net::TcpListener, name: String, stop: CancellationToken,
        state: impl Fn(bool) -> Result<()>,
    ) -> Result<()> {
        let pipe = pipe::server_with_sids(&name, true, &self.allow_sids)?;
        let drain = CancellationToken::new();
        let mut servers = tokio::task::JoinSet::new();
        let http = axum::serve(listener, self.public())
            .with_graceful_shutdown(drain.clone().cancelled_owned());
        servers.spawn(async move { Ok::<_, anyhow::Error>(http.await?) });
        let ipc = self.clone();
        let shutdown = drain.clone();
        servers.spawn(async move { ipc.accept_pipe(name, pipe, shutdown).await });
        state(true)?;
        let maintenance = async {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                self.proxy.sessions.cleanup();
            }
        };
        let outcome = tokio::select! {
            _ = stop.cancelled() => Ok(()),
            _ = self.monitor.run() => Ok(()),
            _ = maintenance => Ok(()),
            Some(done) = servers.join_next() => done.map_err(anyhow::Error::from).and_then(|r| r),
        };
        let stopping = state(false);
        drain.cancel();
        self.proxy.shutdown_streams();
        let drained = timeout(Duration::from_secs(25), async {
            while let Some(done) = servers.join_next().await { done??; }
            Ok::<_, anyhow::Error>(())
        }).await;
        outcome?;
        stopping?;
        drained?
    }
}
