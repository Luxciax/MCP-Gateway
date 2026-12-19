use anyhow::{Result, anyhow, ensure};
use axum::{
    Form, Json, Router,
    extract::{OriginalUri, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
pub use gateway_storage::auth::{Principal, validate};
use gateway_storage::{
    Connection, Store,
    auth::{self, Exchange, Proof},
    config::*,
    hash, opaque, params,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use subtle::ConstantTimeEq;
use url::Url;
mod consent;
use consent::*;
#[derive(Clone)]
pub struct OAuth {
    pub db: Store,
    pub ttl: auth::Lifetimes,
    pub invalidate: Arc<dyn Fn(&str) + Send + Sync>,
}
pub fn router(state: OAuth) -> Router {
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(discover))
        .route("/.well-known/oauth-protected-resource", get(discover))
        .route("/.well-known/oauth-protected-resource/mcp", get(discover))
        .route("/.well-known/mcp.json", get(discover))
        .route("/.well-known/mcp/server-card.json", get(discover))
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(start).post(consent))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .layer(axum::extract::DefaultBodyLimit::max(32768))
        .layer(axum::middleware::map_response(
            |mut r: Response| async move {
                let h = r.headers_mut();
                h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
                h.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
                h.insert(
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; frame-ancestors 'none'; base-uri 'none'"
                        .parse()
                        .unwrap(),
                );
                r
            },
        ))
        .with_state(state)
}
pub fn host(h: &HeaderMap) -> String {
    if h.get_all("host").iter().count() != 1 {
        return String::new();
    }
    h["host"].to_str().unwrap_or("").to_ascii_lowercase()
}
fn error(status: StatusCode, e: &str) -> Response {
    (status, Json(json!({"error":e}))).into_response()
}
async fn discover(State(s): State<OAuth>, h: HeaderMap, OriginalUri(uri): OriginalUri) -> Response {
    let host = host(&h);
    let result=s.db.tx(move|c|{
 if uri.path().ends_with("authorization-server"){
 let u=issuer(c,&host)?.issuer_uri;
 return Ok(json!({"issuer":u,"authorization_endpoint":format!("{u}/oauth/authorize"),"registration_endpoint":format!("{u}/oauth/register"),"token_endpoint":format!("{u}/oauth/token"),"revocation_endpoint":format!("{u}/oauth/revoke"),"response_types_supported":["code"],"grant_types_supported":["authorization_code","refresh_token"],"code_challenge_methods_supported":["S256"],"token_endpoint_auth_methods_supported":["none","client_secret_post","client_secret_basic"],"revocation_endpoint_auth_methods_supported":["none","client_secret_post","client_secret_basic"],"scopes_supported":["mcp","offline_access"]}))
 }
 let t=target(c,&host,"/mcp")?;
 if uri.path().ends_with(".json"){Ok(json!({"name":t.name,"version":"2","transport":{"type":"streamable-http","url":t.route.resource_uri},"authorization_servers":[t.issuer.issuer_uri]}))}
 else{Ok(json!({"resource":t.route.resource_uri,"authorization_servers":[t.issuer.issuer_uri],"bearer_methods_supported":["header"],"scopes_supported":["mcp","offline_access"]}))}
 }).await;
    match result {
        Ok(v) => Json(v).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
fn redirect_ok(s: &str) -> bool {
    if !(s.starts_with("https://") || s.starts_with("http://"))
        || s.contains(['*', '\\'])
        || s.to_ascii_lowercase().contains("%2a")
        || s.chars().any(|x| x.is_control() || x.is_whitespace())
    {
        return false;
    }
    let Ok(u) = Url::parse(s) else { return false };
    u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none()
        && u.host().is_some()
        && !u
            .query_pairs()
            .any(|(k, _)| matches!(k.as_ref(), "code" | "state" | "iss" | "error"))
        && (u.scheme() == "https"
            || u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "[::1]" | "localhost")))
}
pub fn register_client(c: &Connection, iss: &str, v: &Value, manual: bool) -> Result<Value> {
    let uris: Vec<String> = serde_json::from_value(v["redirect_uris"].clone())?;
    ensure!(
        (1..=10).contains(&uris.len()) && uris.iter().all(|u| u.len() <= 2048 && redirect_ok(u))
    );
    let method = v
        .get("token_endpoint_auth_method")
        .map(|_| field(v, "token_endpoint_auth_method"))
        .transpose()?
        .unwrap_or("none");
    ensure!(matches!(
        method,
        "none" | "client_secret_post" | "client_secret_basic"
    ));
    if let Some(grants) = v.get("grant_types") {
        let a: Vec<String> = serde_json::from_value(grants.clone())?;
        ensure!(
            a.iter().any(|s| s == "authorization_code")
                && a.iter()
                    .all(|s| matches!(s.as_str(), "authorization_code" | "refresh_token"))
        );
    }
    ensure!(
        v.get("response_types")
            .is_none_or(|a| a == &json!(["code"]))
    );
    let name =
        gateway_core::validate_display_name(v["client_name"].as_str().unwrap_or("未命名客户端"))?;
    auth::register(c, iss, &name, method, &uris, manual)
}
async fn register(State(s): State<OAuth>, h: HeaderMap, Json(v): Json<Value>) -> Response {
    match s
        .db
        .tx(move |c| register_client(c, &issuer(c, &host(&h))?.id, &v, false))
        .await
    {
        Ok(v) => (StatusCode::CREATED, Json(v)).into_response(),
        Err(e) if e.to_string() == "rate_limit" => {
            error(StatusCode::TOO_MANY_REQUESTS, "temporarily_unavailable")
        }
        _ => error(StatusCode::BAD_REQUEST, "invalid_client_metadata"),
    }
}
#[derive(Deserialize)]
struct Request {
    client_id: Option<String>,
    client_secret: Option<String>,
    grant_type: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    resource: Option<String>,
    refresh_token: Option<String>,
    token: Option<String>,
    scope: Option<String>,
}
fn required(a: &Option<String>) -> Result<&str> {
    a.as_deref()
        .filter(|x| !x.is_empty())
        .ok_or(anyhow!("missing"))
}
fn authenticate(c: &Connection, h: &HeaderMap, r: &Request) -> Result<(String, String)> {
    let iss = issuer(c, &host(h))?.id;
    let (id, secret, method) = if let Some(a) = h.get(header::AUTHORIZATION) {
        ensure!(h.get_all(header::AUTHORIZATION).iter().count() == 1 && r.client_secret.is_none());
        let (scheme, encoded) = a.to_str()?.split_once(' ').ok_or(anyhow!("basic"))?;
        ensure!(scheme.eq_ignore_ascii_case("basic"));
        let pair = String::from_utf8(STANDARD.decode(encoded)?)?;
        let (id, pwd) = pair.split_once(':').ok_or(anyhow!("basic"))?;
        ensure!(r.client_id.as_deref().is_none_or(|v| v == id));
        (id.to_owned(), Some(pwd.to_owned()), "client_secret_basic")
    } else {
        (
            required(&r.client_id)?.to_owned(),
            r.client_secret.clone(),
            if r.client_secret.is_some() {
                "client_secret_post"
            } else {
                "none"
            },
        )
    };
    let stored:Option<String>=c.query_row("SELECT secret_hash FROM oauth_clients WHERE id=? AND issuer_id=? AND auth_method=? AND status='registered' AND (expires_at IS NULL OR expires_at>strftime('%FT%TZ','now'))",params![id,iss,method],|r|r.get(0))?;
    if let Some(secret) = secret {
        ensure!(bool::from(
            hash(&secret)
                .as_bytes()
                .ct_eq(stored.ok_or(anyhow!("secret"))?.as_bytes())
        ))
    }
    Ok((iss, id))
}
async fn token(State(s): State<OAuth>, h: HeaderMap, Form(r): Form<Request>) -> Response {
    let result =
        s.db.tx(move |c| {
            let (iss, id) = authenticate(c, &h, &r).map_err(|_| anyhow!("invalid_client"))?;
            let proof = match required(&r.grant_type)? {
                "authorization_code" => {
                    let verifier = required(&r.code_verifier)?;
                    ensure!(
                        (43..=128).contains(&verifier.len())
                            && verifier
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
                    );
                    Proof::Code {
                        code: required(&r.code)?,
                        redirect: required(&r.redirect_uri)?,
                        challenge: &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)),
                    }
                }
                "refresh_token" => Proof::Refresh(required(&r.refresh_token)?),
                _ => anyhow::bail!("unsupported_grant_type"),
            };
            let result = auth::exchange(c, &iss, &id, required(&r.resource)?, proof, s.ttl)?;
            if let Exchange::Issued(ref v) = result {
                ensure!(
                    r.scope.as_ref().is_none_or(|x| v["scope"] == *x),
                    "invalid_scope"
                );
            }
            Ok(result)
        })
        .await;
    match result {
        Ok(Exchange::Issued(v)) => Json(v).into_response(),
        Ok(Exchange::Replay(g)) => {
            (s.invalidate)(&g);
            error(StatusCode::BAD_REQUEST, "invalid_grant")
        }
        Err(e) => match e.to_string().as_str() {
            "invalid_client" => (
                [(header::WWW_AUTHENTICATE, "Basic realm=\"mcp-gateway\"")],
                error(StatusCode::UNAUTHORIZED, "invalid_client"),
            )
                .into_response(),
            "unsupported_grant_type" => error(StatusCode::BAD_REQUEST, "unsupported_grant_type"),
            "invalid_scope" => error(StatusCode::BAD_REQUEST, "invalid_scope"),
            _ => error(StatusCode::BAD_REQUEST, "invalid_grant"),
        },
    }
}
async fn revoke(State(s): State<OAuth>, h: HeaderMap, Form(r): Form<Request>) -> Response {
    let result =
        s.db.tx(move |c| {
            let (_, id) = authenticate(c, &h, &r)?;
            auth::revoke(c, &id, required(&r.token)?)
        })
        .await;
    match result {
        Ok(g) => {
            if let Some(g) = g {
                (s.invalidate)(&g)
            }
            StatusCode::OK.into_response()
        }
        _ => error(StatusCode::UNAUTHORIZED, "invalid_client"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirect_constraints() {
        for x in [
            "http://remote.test/cb",
            "https://*.example/",
            "https://example/*",
            "https://u:p@example/cb",
            "file:///cb",
            "https://example/cb#fragment",
        ] {
            assert!(!redirect_ok(x))
        }
        assert!(redirect_ok("http://127.0.0.1:9123/cb"));
    }
}
