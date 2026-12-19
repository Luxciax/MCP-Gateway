use axum::{
    Json, Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use gateway_api::{IpcRequest, IpcResponse, pipe};
use gateway_storage::{Store, opaque};
use gatewayd::Gateway;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, task::JoinHandle};
const AUTH: &str = "auth.example";
const RESOURCE: &str = "https://one.example/mcp";
const CALLBACK: &str = "https://client.example/callback";
const PASSWORD: &str = "test-only-owner-passphrase";
const VERIFIER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
fn temp() -> tempfile::TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    tempfile::tempdir_in(root).unwrap()
}
struct Running {
    database: std::path::PathBuf,
    url: String,
    name: String,
    client: Client,
    tasks: Vec<JoinHandle<()>>,
    gateway: Gateway,
}
impl Drop for Running {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort()
        }
    }
}
impl Running {
    async fn start(dir: &tempfile::TempDir) -> Self {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let g = Gateway::new(Store::open(dir.path()).await.unwrap(), addr.clone()).unwrap();
        let name = format!(r"\\.\pipe\gw-test-{}", opaque());
        let server = pipe::server(&name, true).unwrap();
        let other = g.clone();
        let path = name.clone();
        let http = g.public();
        let tasks = vec![
            tokio::spawn(async move { other.serve_pipe(path, server).await.unwrap() }),
            tokio::spawn(async move { axum::serve(l, http).await.unwrap() }),
        ];
        Self {
            database: dir.path().join("gateway.db"),
            url: format!("http://{addr}"),
            name,
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()
                .unwrap(),
            tasks,
            gateway: g,
        }
    }
    fn post(&self, path: &str) -> RequestBuilder {
        self.client
            .post(format!("{}{path}", self.url))
            .header("host", AUTH)
    }
    fn get(&self, path: &str, host: &str) -> RequestBuilder {
        self.client
            .get(format!("{}{path}", self.url))
            .header("host", host)
    }
    async fn rpc(&self, m: &str, v: Value) -> IpcResponse {
        pipe::call(
            &self.name,
            &IpcRequest {
                jsonrpc: "2.0".into(),
                id: opaque(),
                method: m.into(),
                params: v,
            },
        )
        .await
        .unwrap()
    }
    async fn ok(&self, m: &str, v: Value) -> Value {
        let r = self.rpc(m, v).await;
        assert!(r.error.is_none(), "{m} {:?}", r.error);
        r.result.unwrap()
    }
    async fn apply(&self, p: &Value) {
        let id = &p["plan_id"];
        self.ok("plan.approve", json!({"plan_id":id,"password":PASSWORD}))
            .await;
        self.ok("project.apply", json!({"plan_id":id})).await;
    }
    async fn setup(&self, endpoint: &str) {
        self.ok("owner.init", json!({"password":PASSWORD})).await;
        let iss = self
            .ok(
                "issuer.upsert",
                json!({"issuer_uri":"https://auth.example"}),
            )
            .await;
        for slug in ["one", "two"] {
            self.ok(
                "project.create",
                json!({"slug":slug,"name":slug,"upstream_endpoint":endpoint}),
            )
            .await;
            self.ok("route.upsert",json!({"project_ref":slug,"hostname":format!("{slug}.example"),"issuer_id":iss["id"]})).await;
            let p=self.ok("project.plan",json!({"project_ref":slug,"published":true,"tool_mode":"allow_list","allowed_tools":["read"]})).await;
            assert_eq!(p["risk"], "l2");
            assert_eq!(
                self.rpc(
                    "project.apply",
                    json!({"plan_id":p["plan_id"],"approved":true,"yes":true})
                )
                .await
                .error
                .unwrap()
                .code,
                "APPROVAL_REQUIRED"
            );
            self.apply(&p).await;
        }
    }
    async fn dcr(&self, method: &str) -> Value {
        let r=self.post("/oauth/register").json(&json!({"redirect_uris":[CALLBACK],"client_name":"<client>","token_endpoint_auth_method":method})).send().await.unwrap();
        assert_eq!(r.status(), 201);
        let data: Value = r.json().await.unwrap();
        let id = data["client_id"].as_str().unwrap().to_owned();
        // Read from a separate connection before proceeding, so an uncommitted insert cannot pass.
        let path = self.database.clone();
        tokio::task::spawn_blocking(move||{
 let c=gateway_storage::Connection::open(path).unwrap();
 let count=c.query_row("SELECT count(*) FROM oauth_redirect_uris r JOIN oauth_clients b ON b.id=r.client_id WHERE r.client_id=? AND b.expires_at IS NOT NULL",[id],|r|r.get::<_,i32>(0)).unwrap();
 assert_eq!(count,1);
 }).await.unwrap();
        data
    }
    async fn authorize(&self, cid: &str) -> String {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(VERIFIER));
        let r = self
            .get("/oauth/authorize", AUTH)
            .query(&[
                ("client_id", cid),
                ("redirect_uri", CALLBACK),
                ("resource", RESOURCE),
                ("response_type", "code"),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", "abc"),
            ])
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let cookie = r.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let page = r.text().await.unwrap();
        assert!(page.contains("&lt;client&gt;") && page.contains("client.example"));
        let csrf = page
            .split("name=\"csrf\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let send = |csrf: &str| {
            self.post("/oauth/authorize")
                .header("cookie", &cookie)
                .form(&[
                    ("csrf", csrf),
                    ("decision", "allow"),
                    ("password", PASSWORD),
                ])
        };
        assert_eq!(send("invalid").send().await.unwrap().status(), 400);
        let r = send(csrf).send().await.unwrap();
        assert_eq!(r.status(), 303);
        assert!(
            r.headers()["set-cookie"]
                .to_str()
                .unwrap()
                .contains("Secure; HttpOnly; SameSite=Lax")
        );
        assert_eq!(send(csrf).send().await.unwrap().status(), 400);
        let url = url::Url::parse(r.headers()["location"].to_str().unwrap()).unwrap();
        assert!(url.query_pairs().any(|(k, v)| k == "state" && v == "abc"));
        url.query_pairs()
            .find(|(k, _)| k == "code")
            .unwrap()
            .1
            .into_owned()
    }
    async fn tokens(&self, client: &Value) -> Value {
        let cid = client["client_id"].as_str().unwrap();
        let code = self.authorize(cid).await;
        let exchange = |v: &str, uri: &str, resource: &str| {
            let mut form = vec![
                ("grant_type", "authorization_code"),
                ("redirect_uri", uri),
                ("resource", resource),
                ("code_verifier", v),
                ("code", &code),
            ];
            let mut req = self.post("/oauth/token");
            if client["token_endpoint_auth_method"] == "client_secret_basic" {
                req = req.basic_auth(cid, client["client_secret"].as_str())
            } else {
                form.push(("client_id", cid));
                if let Some(secret) = client["client_secret"].as_str() {
                    form.push(("client_secret", secret))
                }
            }
            req.form(&form)
        };
        assert_eq!(
            exchange(&"a".repeat(48), CALLBACK, RESOURCE)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
        assert_eq!(
            exchange(VERIFIER, "https://client.example/other", RESOURCE)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
        assert_eq!(
            exchange(VERIFIER, CALLBACK, "https://two.example/mcp")
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
        let r = exchange(VERIFIER, CALLBACK, RESOURCE).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["cache-control"], "no-store");
        assert_eq!(
            exchange(VERIFIER, CALLBACK, RESOURCE)
                .send()
                .await
                .unwrap()
                .status(),
            400
        );
        r.json().await.unwrap()
    }
    fn mcp(
        &self,
        host: &str,
        token: &Value,
        sid: Option<&str>,
        method: &str,
        params: Value,
    ) -> RequestBuilder {
        let mut msg = json!({"jsonrpc":"2.0","method":method,"params":params});
        if !method.starts_with("notifications/") {
            msg["id"] = json!(7);
        }
        let mut req = self
            .client
            .post(format!("{}/mcp", self.url))
            .header("host", host)
            .header("cookie", "untrusted")
            .header("x-forwarded-for", "untrusted")
            .bearer_auth(token["access_token"].as_str().unwrap())
            .json(&msg);
        if let Some(s) = sid {
            req = req.header("mcp-session-id", s)
        }
        req
    }
}
#[tokio::test]
async fn pipe_l2_stale_expired_backup_and_secrets() {
    let dir = temp();
    let g = Running::start(&dir).await;
    assert!(
        !g.ok("gateway.status", json!({})).await["owner_initialized"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        g.get("/gateway.status", AUTH)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    g.setup("http://127.0.0.1:1/mcp").await;
    let p = g
        .ok(
            "project.plan",
            json!({"project_ref":"one","tool_mode":"allow_all"}),
        )
        .await;
    let invalid_input = ["wr", "ong"].concat();
    assert!(
        g.rpc(
            "plan.approve",
            json!({"plan_id":p["plan_id"],"password":invalid_input})
        )
        .await
        .error
        .is_some()
    );
    let secret = opaque();
    let sec = g
        .ok("secret.set", json!({"project_ref":"one","secret":secret}))
        .await;
    assert!(!sec.to_string().contains(&secret));
    g.apply(&sec).await;
    assert!(
        g.rpc(
            "plan.approve",
            json!({"plan_id":p["plan_id"],"password":PASSWORD})
        )
        .await
        .error
        .is_some()
    );
    assert!(
        g.rpc("project.apply", json!({"plan_id":sec["plan_id"]}))
            .await
            .error
            .is_some()
    );
    let data = g.ok("project.get", json!({"project_ref":"one"})).await;
    let key = data["upstream"]["secret_id"].as_str().unwrap().to_owned();
    assert!(
        !g.ok("logs.query", json!({}))
            .await
            .to_string()
            .contains(&secret)
    );
    let db = &g.gateway.proxy.db;
    db.tx(|c| {
        assert_eq!(
            c.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))?,
            "wal"
        );
        assert_eq!(
            c.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?,
            1
        );
        Ok(())
    })
    .await
    .unwrap();
    let exp = g
        .ok(
            "project.plan",
            json!({"project_ref":"one","name":"expired"}),
        )
        .await;
    db.tx(|c| {
        c.execute(
            "UPDATE change_plans SET expires_at='2000-01-01' WHERE applied_at IS NULL",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(
        g.rpc("project.apply", json!({"plan_id":exp["plan_id"]}))
            .await
            .error
            .is_some()
    );
    let backup = dir.path().join("snapshot.db");
    db.backup(backup.clone()).await.unwrap();
    assert!(
        !std::fs::read(backup)
            .unwrap()
            .windows(secret.len())
            .any(|s| s == secret.as_bytes())
    );
    drop(g);
    let db = Store::open(dir.path()).await.unwrap();
    assert!(db.bearer(key).await.unwrap() == secret);
}
#[tokio::test]
async fn dcr_restart_pkce_refresh_race_replay_and_audience() {
    let dir = temp();
    let g = Running::start(&dir).await;
    g.setup("http://127.0.0.1:1/mcp").await;
    let metadata: Value = g
        .get("/.well-known/oauth-protected-resource/mcp", "one.example")
        .header("x-forwarded-host", "attacker.test")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(metadata["resource"], RESOURCE);
    assert_eq!(metadata["authorization_servers"][0], "https://auth.example");
    assert_eq!(
        g.get("/.well-known/oauth-authorization-server", "unknown.example")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let client = g.dcr("none").await;
    drop(g);
    let g = Running::start(&dir).await;
    let original = g.tokens(&client).await;
    let refresh = |t: &Value| {
        g.post("/oauth/token").form(&[
            ("client_id", client["client_id"].as_str().unwrap()),
            ("grant_type", "refresh_token"),
            ("refresh_token", t["refresh_token"].as_str().unwrap()),
            ("resource", RESOURCE),
        ])
    };
    let ping = |host: &str, t: &Value| g.mcp(host, t, None, "ping", json!({}));
    assert_eq!(
        ping("two.example", &original)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        ping("one.example", &original)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let rotated = refresh(&original).send().await.unwrap();
    assert_eq!(rotated.status(), 200);
    let rotated: Value = rotated.json().await.unwrap();
    assert!(rotated["refresh_token"] != original["refresh_token"]);
    let (a, b) = tokio::join!(refresh(&rotated).send(), refresh(&rotated).send());
    let (a, b) = (a.unwrap(), b.unwrap());
    let (ok, bad) = if a.status() == 200 { (a, b) } else { (b, a) };
    assert_eq!(bad.status(), 400);
    assert_eq!(ok.status(), 200);
    let latest: Value = ok.json().await.unwrap();
    for t in [&original, &rotated, &latest] {
        assert_eq!(ping("one.example", t).send().await.unwrap().status(), 401);
    }
    assert_eq!(refresh(&latest).send().await.unwrap().status(), 400);
    let extra = g.tokens(&client).await;
    let grant = g
        .gateway
        .proxy
        .db
        .tx({
            let digest = gateway_storage::hash(extra["access_token"].as_str().unwrap());
            move |c| {
                Ok(c.query_row(
                    "SELECT grant_id FROM oauth_access_tokens WHERE token_hash=?",
                    [digest],
                    |r| r.get::<_, String>(0),
                )?)
            }
        })
        .await
        .unwrap();
    let grants = g.ok("grant.list", json!({"project_ref":"one"})).await;
    assert!(
        grants["grants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["id"] == grant)
    );
    let p = g.ok("grant.revoke", json!({"grant_id":grant})).await;
    assert_eq!(p["risk"], "l2");
    assert_eq!(
        g.rpc(
            "project.apply",
            json!({"plan_id":p["plan_id"],"approved":true})
        )
        .await
        .error
        .unwrap()
        .code,
        "APPROVAL_REQUIRED"
    );
    g.apply(&p).await;
    assert_eq!(refresh(&extra).send().await.unwrap().status(), 400);
    for method in ["client_secret_basic", "client_secret_post"] {
        let c = g.dcr(method).await;
        let _ = g.tokens(&c).await;
    }
}
type Calls = Arc<Mutex<Vec<String>>>;
async fn mock(calls: Calls, method: Method, h: HeaderMap, body: Bytes) -> Response {
    assert!(!h.contains_key("cookie") && !h.contains_key("x-forwarded-for"));
    assert!(h["authorization"] == "Bearer mock-upstream");
    if method == Method::GET {
        assert_eq!(h["mcp-session-id"], "internal");
        let events = futures_util::stream::pending::<
            Result<axum::response::sse::Event, std::convert::Infallible>,
        >();
        return axum::response::Sse::new(events).into_response();
    }
    if method == Method::DELETE {
        calls.lock().unwrap().push("delete".into());
        return StatusCode::NO_CONTENT.into_response();
    }
    assert_eq!(
        h["content-length"]
            .to_str()
            .unwrap()
            .parse::<usize>()
            .unwrap(),
        body.len()
    );
    let v: Value = serde_json::from_slice(&body).unwrap();
    let m = v["method"].as_str().unwrap();
    calls.lock().unwrap().push(m.into());
    let id = &v["id"];
    let reply = |r: Value| json!({"jsonrpc":"2.0","id":id,"result":r});
    if m == "initialize" {
        assert_eq!(v["params"]["capabilities"], json!({}));
        return ([("mcp-session-id","internal")],Json(reply(json!({"protocolVersion":"2025-11-25","capabilities":{"resources":{},"prompts":{}},"serverInfo":{"name":"mock","version":"1"}})))).into_response();
    }
    assert_eq!(h["mcp-session-id"], "internal");
    match m {
        "notifications/initialized" => StatusCode::ACCEPTED.into_response(),
        "tools/list" if v["params"]["cursor"].is_null() => Json(reply(
            json!({"tools":[{"name":"write"}],"nextCursor":"next"}),
        ))
        .into_response(),
        "tools/list" => {
            let msg = reply(json!({"tools":[{"name":"read"}]}));
            (
                [("content-type", "text/event-stream")],
                format!("data: {msg}\r\n\r\n"),
            )
                .into_response()
        }
        "tools/call" => {
            let msg = reply(json!({"content":[{"type":"text","text":"ok"}]}));
            (
                [("content-type", "text/event-stream")],
                format!("data: {msg}\n\n"),
            )
                .into_response()
        }
        "ping" => Json(reply(json!({}))).into_response(),
        _ => panic!("unexpected method"),
    }
}
#[tokio::test]
async fn proxy_whitelist_length_sse_forbidden_methods_and_revocation() {
    let dir = temp();
    let mut g = Running::start(&dir).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
    let calls = Calls::default();
    let seen = calls.clone();
    let app = Router::new().route("/mcp", any(move |m, h, b| mock(seen.clone(), m, h, b)));
    g.tasks.push(tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap()
    }));
    g.setup(&endpoint).await;
    let sec = g
        .ok(
            "secret.set",
            json!({"project_ref":"one","secret":"mock-upstream"}),
        )
        .await;
    g.apply(&sec).await;
    let cid = g.dcr("none").await;
    let tokens = g.tokens(&cid).await;
    let missing = g.get("/mcp", "one.example").send().await.unwrap();
    assert_eq!(missing.status(), 401);
    assert_eq!(
        missing.headers()["www-authenticate"],
        r#"Bearer realm="mcp-gateway", resource_metadata="https://one.example/.well-known/oauth-protected-resource/mcp""#
    );
    let init = || {
        g.mcp(
            "one.example",
            &tokens,
            None,
            "initialize",
            json!({"protocolVersion":"2025-11-25","capabilities":{"sampling":{}}}),
        )
    };
    let res = init().send().await.unwrap();
    assert_eq!(res.status(), 200);
    let sid = res.headers()["mcp-session-id"].to_str().unwrap().to_owned();
    assert_ne!(sid, "internal");
    let data: Value = res.json().await.unwrap();
    assert_eq!(data["result"]["capabilities"], json!({"tools":{}}));
    let call = |m: &str, p: Value| g.mcp("one.example", &tokens, Some(&sid), m, p);
    assert_eq!(
        call("notifications/initialized", json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        202
    );
    let list: Value = call("tools/list", json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list["result"]["tools"], json!([{"name":"read"}]));
    let before = calls.lock().unwrap().len();
    for m in [
        "tools/call",
        "resources/list",
        "prompts/get",
        "sampling/createMessage",
        "elicitation/create",
        "roots/list",
        "vendor/unknown",
    ] {
        assert_eq!(
            call(m, json!({"name":"write"}))
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }
    assert_eq!(calls.lock().unwrap().len(), before);
    let r = call(
        "tools/call",
        json!({"name":"read","arguments":{"text":"中文"}}),
    )
    .send()
    .await
    .unwrap();
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    assert!(r.text().await.unwrap().contains("ok"));
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|x| x.as_str() == "tools/call")
            .count(),
        1
    );
    let other = init().send().await.unwrap();
    let delete = g
        .client
        .delete(format!("{}/mcp", g.url))
        .header("host", "one.example")
        .bearer_auth(tokens["access_token"].as_str().unwrap())
        .header("mcp-session-id", &other.headers()["mcp-session-id"])
        .send()
        .await
        .unwrap();
    assert_eq!(delete.status(), 204);
    assert_eq!(call("ping", json!({})).send().await.unwrap().status(), 200);
    let p = g
        .ok(
            "project.plan",
            json!({"project_ref":"one","tool_mode":"deny_all","sse_keepalive_secs":1}),
        )
        .await;
    g.apply(&p).await;
    assert_eq!(call("ping", json!({})).send().await.unwrap().status(), 404);
    let fresh = init().send().await.unwrap();
    assert_eq!(fresh.status(), 200);
    let mut stream = g
        .get("/mcp", "one.example")
        .bearer_auth(tokens["access_token"].as_str().unwrap())
        .header("mcp-session-id", &fresh.headers()["mcp-session-id"])
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);
    assert_eq!(stream.chunk().await.unwrap().unwrap(), ": keepalive\n\n");
    let r = g
        .post("/oauth/revoke")
        .form(&[
            ("client_id", cid["client_id"].as_str().unwrap()),
            ("token", tokens["refresh_token"].as_str().unwrap()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(stream.chunk().await.unwrap().is_none());
    assert_eq!(call("ping", json!({})).send().await.unwrap().status(), 401);
}
