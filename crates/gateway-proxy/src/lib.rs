use anyhow::{Result, anyhow, ensure};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::any,
};
use gateway_api::{ProbeProjectResponse, ProbeToolInfo};
use gateway_core::{HealthDimensions, ProjectPolicy, ToolMode, UpstreamAuthType, UpstreamConfig};
use gateway_oauth::{host, validate};
use gateway_storage::{
    Store,
    config::{self, Target},
};
use reqwest::Client;
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};
use tokio::time::timeout;
mod sessions;
mod stream;
use sessions::Session;
pub use sessions::Sessions;
const SID: &str = "mcp-session-id";
const VERSION: &str = "mcp-protocol-version";
const PROTOCOLS: [&str; 2] = ["2025-11-25", "2025-06-18"];
#[derive(Clone)]
pub struct Proxy {
    pub db: Store,
    pub sessions: Sessions,
    client: Client,
    stop_streams: tokio_util::sync::CancellationToken,
}
impl Proxy {
    pub fn new(db: Store) -> Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .resolve("localhost", "127.0.0.1:0".parse()?)
            .build()?;
        Ok(Self {
            db,
            sessions: Sessions::default(),
            stop_streams: Default::default(),
            client,
        })
    }
    pub fn shutdown_streams(&self) {
        self.stop_streams.cancel();
    }
    pub fn router(&self) -> Router {
        Router::new()
            .route("/mcp", any(handle))
            .with_state(self.clone())
    }
    async fn upstream(
        &self,
        u: &UpstreamConfig,
        method: Method,
        msg: Option<&Value>,
        session: Option<&str>,
        protocol: Option<&str>,
    ) -> Result<reqwest::Response> {
        ensure!(u.enabled);
        let mut req = self
            .client
            .request(method.clone(), config::endpoint(&u.endpoint)?)
            .header(
                header::ACCEPT,
                if method == Method::GET {
                    "text/event-stream"
                } else {
                    "application/json, text/event-stream"
                },
            );
        if u.auth_type == UpstreamAuthType::StaticBearer {
            req = req.bearer_auth(
                self.db
                    .bearer(u.secret_id.clone().ok_or(anyhow!("secret"))?)
                    .await?,
            )
        }
        if let Some(s) = session {
            req = req.header(SID, s)
        }
        if let Some(p) = protocol {
            req = req.header(VERSION, p)
        }
        if let Some(v) = msg {
            let bytes = serde_json::to_vec(v)?;
            req = req
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CONTENT_LENGTH, bytes.len())
                .body(bytes);
        }
        let res = timeout(Duration::from_millis(u.timeout_ms), req.send()).await??;
        ensure!(res.status().is_success(), "upstream rejected");
        Ok(res)
    }
    async fn init(
        &self,
        u: &UpstreamConfig,
        msg: &mut Value,
    ) -> Result<(Value, Option<String>, String)> {
        msg["params"]["capabilities"] = json!({});
        let r = self
            .upstream(u, Method::POST, Some(msg), None, None)
            .await?;
        let sid = r
            .headers()
            .get(SID)
            .map(|v| v.to_str().map(str::to_owned))
            .transpose()?;
        let mut reply = stream::message(r, &msg["id"]).await?;
        let version = reply["result"]["protocolVersion"]
            .as_str()
            .ok_or(anyhow!("protocol"))?
            .to_owned();
        ensure!(PROTOCOLS.contains(&version.as_str()));
        reply["result"]["capabilities"] = json!({"tools":{}});
        reply["result"]
            .as_object_mut()
            .unwrap()
            .remove("instructions");
        Ok((reply, sid, version))
    }
    async fn tools(
        &self,
        u: &UpstreamConfig,
        sid: Option<&str>,
        version: &str,
        id: &Value,
    ) -> Result<Vec<Value>> {
        let mut seen = HashSet::new();
        let mut all = vec![];
        let mut total = 0usize;
        let mut msg = json!({"jsonrpc":"2.0","id":id,"method":"tools/list","params":{}});
        for _ in 0..16 {
            let r = self
                .upstream(u, Method::POST, Some(&msg), sid, Some(version))
                .await?;
            let result = stream::message(r, id).await?;
            total += result.to_string().len();
            ensure!(total <= 8 * 1024 * 1024);
            let tools = result["result"]["tools"]
                .as_array()
                .ok_or(anyhow!("invalid tools"))?;
            ensure!(all.len() + tools.len() <= 2048);
            all.extend_from_slice(tools);
            let next = &result["result"]["nextCursor"];
            if next.is_null() {
                return Ok(all);
            }
            let cursor = next.as_str().ok_or(anyhow!("cursor"))?;
            ensure!(!cursor.is_empty() && seen.insert(cursor.to_owned()));
            msg["params"]["cursor"] = next.clone();
        }
        anyhow::bail!("too many pages")
    }
    pub async fn probe(&self, u: UpstreamConfig) -> ProbeProjectResponse {
        let mut report = ProbeProjectResponse {
            project_id: u.project_id.clone(),
            health: HealthDimensions::default(),
            protocol_version: None,
            server_name: None,
            discovered_tools: vec![],
            diagnostic: None,
        };
        let result:Result<Result<()>,_>=timeout(Duration::from_millis(u.timeout_ms),async{
 let mut init=json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":PROTOCOLS[0],"clientInfo":{"name":"gateway-probe","version":"1"}}});
 let (reply,sid,version)=self.init(&u,&mut init).await?;
 report.health.http_reachable=true;report.health.auth_ready=true;
 report.protocol_version=Some(version.clone());report.server_name=reply["result"]["serverInfo"]["name"].as_str().map(str::to_owned);
 let notify=json!({"jsonrpc":"2.0","method":"notifications/initialized"});
 self.upstream(&u,Method::POST,Some(&notify),sid.as_deref(),Some(&version)).await?;
 let tools=self.tools(&u,sid.as_deref(),&version,&json!(2)).await;
 if sid.is_some(){let _=self.upstream(&u,Method::DELETE,None,sid.as_deref(),Some(&version)).await;}
 report.discovered_tools=tools?.iter().filter_map(|t|Some(ProbeToolInfo{name:t["name"].as_str()?.to_owned(),description:t["description"].as_str().map(str::to_owned)})).collect();
 report.health.protocol_ready=true;Ok(())
 }).await;
        if !matches!(result, Ok(Ok(()))) {
            report.diagnostic = Some("UPSTREAM_PROBE_FAILED".into())
        }
        report
    }
}
fn allowed(p: &ProjectPolicy, name: &str) -> bool {
    !name.is_empty()
        && !p.denied_tools.iter().any(|x| x == name)
        && match p.tool_mode {
            ToolMode::DenyAll => false,
            ToolMode::AllowAll => true,
            ToolMode::AllowList => p.allowed_tools.iter().any(|x| x == name),
        }
}
fn extension(t: &Target, m: &str) -> bool {
    if m.starts_with("tools/") || m == "initialize" {
        return false;
    }
    (t.policy.allow_resources && m.starts_with("resources/"))
        || (t.policy.allow_prompts && m.starts_with("prompts/"))
        || t.extensions.iter().any(|s| s == m)
}
fn server_method(t: &Target, m: &str) -> bool {
    matches!(m, "notifications/progress" | "notifications/cancelled") || extension(t, m)
}
fn denied(id: &Value, reason: &str) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":reason}})),
    )
        .into_response()
}
fn unauthorized(t: &Target) -> Response {
    let origin = t.route.resource_uri.strip_suffix(&t.route.path).unwrap();
    (StatusCode::UNAUTHORIZED,[(header::WWW_AUTHENTICATE,format!("Bearer realm=\"mcp-gateway\", resource_metadata=\"{origin}/.well-known/oauth-protected-resource{}\"",t.route.path))]).into_response()
}
async fn handle(
    State(p): State<Proxy>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    h: HeaderMap,
    bytes: Bytes,
) -> Response {
    let hostname = host(&h);
    let path = uri.path().to_string();
    let raw = h
        .get(header::AUTHORIZATION)
        .and_then(|x| x.to_str().ok())
        .and_then(|x| x.split_once(' '))
        .filter(|(k, _)| {
            k.eq_ignore_ascii_case("bearer") && h.get_all(header::AUTHORIZATION).iter().count() == 1
        })
        .map(|(_, s)| s)
        .unwrap_or("")
        .to_owned();
    let token = raw.clone();
    let Ok((t, who)) =
        p.db.tx(move |c| {
            let t = config::target(c, &hostname, &path)?;
            let who = validate(c, &t, &token).ok();
            Ok((t, who))
        })
        .await
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(who) = who else {
        return unauthorized(&t);
    };
    if h.get(header::ORIGIN).is_some_and(|v| {
        Some(v.as_bytes())
            != t.route
                .resource_uri
                .strip_suffix(&t.route.path)
                .map(str::as_bytes)
    }) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if h.get_all(SID).iter().count() > 1
        || h.get_all(VERSION).iter().count() > 1
        || h.get(VERSION).is_some_and(|v| v.to_str().is_err())
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut msg = if method == Method::POST {
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if v["jsonrpc"] != "2.0"
            || !v["method"].is_string()
            || v.get("params").is_some_and(|x| !x.is_object())
            || v.get("id")
                .is_some_and(|x| !x.is_number() && !x.is_string())
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        v
    } else if method == Method::GET || method == Method::DELETE {
        Value::Null
    } else {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    };
    let limit = Duration::from_millis(t.upstream.timeout_ms);
    if msg["method"] == "initialize" {
        if h.contains_key(SID)
            || msg.get("id").is_none()
            || !msg["params"]["protocolVersion"].is_string()
        {
            return StatusCode::BAD_REQUEST.into_response();
        }
        let Ok(Ok((mut reply, up, version))) = timeout(limit, p.init(&t.upstream, &mut msg)).await
        else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        if t.policy.allow_resources {
            reply["result"]["capabilities"]["resources"] = json!({})
        }
        if t.policy.allow_prompts {
            reply["result"]["capabilities"]["prompts"] = json!({})
        }
        let key = p.sessions.insert(Session::new(&t, who, up, version));
        let current = t.clone();
        if p.db.tx(move |c| validate(c, &current, &raw)).await.is_err() {
            p.sessions.delete(&key);
            return unauthorized(&t);
        }
        return ([(SID, key)], Json(reply)).into_response();
    }
    let key = h.get(SID).and_then(|v| v.to_str().ok()).unwrap_or("");
    let Some(s) = p
        .sessions
        .get(key, &t, &who, h.get(VERSION).and_then(|v| v.to_str().ok()))
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if method == Method::DELETE {
        p.sessions.delete(key);
        if s.upstream.is_some()
            && p.upstream(
                &t.upstream,
                method,
                None,
                s.upstream.as_deref(),
                Some(&s.protocol),
            )
            .await
            .is_err()
        {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    tokio::select! {
    _=s.cancel.cancelled()=>StatusCode::NOT_FOUND.into_response(),
    r=timeout(limit,forward(&p,t,s.clone(),method,msg))=>match r{Ok(Ok(reply))=>reply,_=>StatusCode::BAD_GATEWAY.into_response()}
    }
}
async fn forward(p: &Proxy, t: Target, s: Session, method: Method, msg: Value) -> Result<Response> {
    let id = &msg["id"];
    let u = &t.upstream;
    let up = s.upstream.as_deref();
    if method == Method::POST {
        let m = msg["method"].as_str().unwrap();
        if (m.starts_with("notifications/")) != msg.get("id").is_none() {
            return Ok(StatusCode::BAD_REQUEST.into_response());
        }
        match m {
            "notifications/initialized" | "ping" => (),
            "tools/list" => {
                let tools = p
                    .tools(u, up, &s.protocol, id)
                    .await?
                    .into_iter()
                    .filter(|x| x["name"].as_str().is_some_and(|n| allowed(&t.policy, n)))
                    .collect::<Vec<_>>();
                return Ok(
                    Json(json!({"jsonrpc":"2.0","id":id,"result":{"tools":tools}})).into_response(),
                );
            }
            "tools/call" => {
                if !msg["params"]["name"]
                    .as_str()
                    .is_some_and(|n| allowed(&t.policy, n))
                {
                    return Ok(denied(id, "TOOL_FORBIDDEN"));
                }
            }
            _ if extension(&t, m) => (),
            _ => return Ok(denied(id, "METHOD_DISABLED")),
        }
    }
    let r = p
        .upstream(
            u,
            method.clone(),
            (method == Method::POST).then_some(&msg),
            up,
            Some(&s.protocol),
        )
        .await?;
    if r.status() == StatusCode::ACCEPTED || r.status() == StatusCode::NO_CONTENT {
        return Ok(r.status().into_response());
    }
    if stream::sse(&r) {
        return Ok(stream::relay(r, t, s, msg.get("id").cloned(), p.stop_streams.clone()));
    }
    ensure!(method == Method::POST && msg.get("id").is_some());
    Ok(Json(stream::message(r, id).await?).into_response())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deny_precedes_allow() {
        let mut p = ProjectPolicy {
            project_id: "p".into(),
            revision: 1,
            tool_mode: ToolMode::AllowAll,
            allow_resources: false,
            allow_prompts: false,
            allowed_tools: vec![],
            denied_tools: vec!["private".into()],
        };
        assert!(!allowed(&p, "private"));
        assert!(allowed(&p, "read"));
        p.tool_mode = ToolMode::DenyAll;
        assert!(!allowed(&p, "read"));
    }
}
