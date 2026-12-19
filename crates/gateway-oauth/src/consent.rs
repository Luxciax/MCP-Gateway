use super::*;
use gateway_core::new_prefixed_id;
#[derive(Deserialize)]
pub(super) struct Start {
    client_id: String,
    redirect_uri: String,
    resource: String,
    response_type: String,
    code_challenge: String,
    code_challenge_method: String,
    state: Option<String>,
    scope: Option<String>,
}
#[derive(Deserialize)]
pub(super) struct Approval {
    csrf: String,
    password: Option<String>,
    decision: String,
}
fn cookie(h: &HeaderMap, name: &str) -> String {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
        .unwrap_or_default()
}
fn logged(c: &Connection, h: &HeaderMap) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM owner_sessions WHERE session_hash=? AND revoked_at IS NULL AND expires_at>strftime('%FT%TZ','now'))",[hash(&cookie(h,"__Host-owner"))],|r|r.get(0))?)
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn check(
    c: &Connection,
    iss: &str,
    client: &str,
    uri: &str,
    res: &str,
) -> Result<(String, bool, Target)> {
    ensure!(owner_ready(c)?, "uninitialized");
    let (name,manual)=c.query_row("SELECT coalesce(client_name,'未命名客户端'),registration_source='preregistered' FROM oauth_clients b JOIN oauth_redirect_uris d ON b.id=d.client_id WHERE b.id=? AND b.issuer_id=? AND d.redirect_uri=? AND b.status='registered' AND (b.expires_at IS NULL OR b.expires_at>strftime('%FT%TZ','now'))",params![client,iss,uri],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let u = Url::parse(res)?;
    let t = target(c, u.host_str().ok_or(anyhow!("host"))?, u.path())?;
    ensure!(t.route.resource_uri == res && t.issuer.id == iss);
    Ok((name, manual, t))
}
pub(super) async fn start(
    State(s): State<OAuth>,
    h: HeaderMap,
    Query(q): Query<Start>,
) -> Response {
    let result=s.db.tx(move|c|{
 let iss=issuer(c,&host(&h))?.id;
 let (name,manual,t)=check(c,&iss,&q.client_id,&q.redirect_uri,&q.resource)?;
 ensure!(q.response_type=="code"&&q.code_challenge_method=="S256"&&URL_SAFE_NO_PAD.decode(&q.code_challenge)?.len()==32);
 let scope=q.scope.unwrap_or_else(||"mcp offline_access".into());
 ensure!(scope.split(' ').all(|s|matches!(s,"mcp"|"offline_access"))&&scope.split(' ').any(|s|s=="mcp"));
 let nonce=opaque();let csrf=opaque();
 c.execute("DELETE FROM consent_requests WHERE expires_at<=strftime('%FT%TZ','now')",[])?;
 ensure!(c.query_row("SELECT count(*) FROM consent_requests",[],|r|r.get::<_,usize>(0))?<1024);
 c.execute("INSERT INTO consent_requests VALUES(?,?,?,?,?,?,?,?,?,?,strftime('%FT%TZ','now','+5 minutes'))",params![hash(&nonce),hash(&csrf),iss,q.client_id,q.redirect_uri,q.resource,q.code_challenge,q.state,scope,t.revision])?;
 let login=if logged(c,&h)?{""}else{r#"<label>所有者口令 <input name="password" type="password" autocomplete="current-password" required></label>"#};
 let source=if manual{"手工预注册"}else{"动态注册，未经预先信任"};
 let callback=Url::parse(&q.redirect_uri)?.origin().ascii_serialization();
 let offline=if scope.contains("offline_access"){"允许离线访问，可刷新令牌"}else{"仅限本次访问"};
 let policy=&t.policy;
 let tools=match policy.tool_mode{gateway_core::ToolMode::AllowAll=>"全部工具".into(),gateway_core::ToolMode::DenyAll=>"禁用工具".into(),_=>format!("仅允许 {}",policy.allowed_tools.join("、"))};
 let page=format!(r#"<!doctype html><html lang="zh-CN"><meta charset="utf-8"><title>授权访问 MCP</title>
 <main><h1>授权访问 MCP</h1><p>客户端 <bdi>{}</bdi>（{}）</p><p>回调地址 <bdi>{}</bdi></p>
 <p>项目 <bdi>{}</bdi> · {}</p><p>{}，拒绝列表 {}，资源 {}，提示词 {}，扩展 {}。</p><p>{}</p>
 <form method="post" action="/oauth/authorize"><input type="hidden" name="csrf" value="{}">{}
 <button name="decision" value="allow">同意授权</button><button name="decision" value="deny" formnovalidate>拒绝</button></form></main></html>"#,
 esc(&name),source,esc(&callback),esc(&t.name),esc(&q.resource),esc(&tools),esc(&policy.denied_tools.join("、")),policy.allow_resources,policy.allow_prompts,esc(&t.extensions.join("、")),offline,csrf,login);
 Ok((nonce,page))
 }).await;
    match result {
        Ok((nonce, page)) => (
            [(
                header::SET_COOKIE,
                format!(
                    "__Host-consent={nonce}; Path=/; Max-Age=300; Secure; HttpOnly; SameSite=Lax"
                ),
            )],
            Html(page),
        )
            .into_response(),
        Err(e) if e.to_string() == "uninitialized" => StatusCode::FORBIDDEN.into_response(),
        _ => error(StatusCode::BAD_REQUEST, "invalid_request"),
    }
}
pub(super) async fn consent(
    State(s): State<OAuth>,
    h: HeaderMap,
    Form(a): Form<Approval>,
) -> Response {
    let nonce = hash(&cookie(&h, "__Host-consent"));
    let csrf = hash(&a.csrf);
    let login=s.db.tx(move|c|{
 let iss=issuer(c,&host(&h))?;
 ensure!(h.get(header::ORIGIN).is_none_or(|o|o==iss.issuer_uri.as_str()));
 let row=c.query_row("DELETE FROM consent_requests WHERE nonce_hash=? AND csrf_hash=? AND issuer_id=? AND expires_at>strftime('%FT%TZ','now') RETURNING client_id,redirect,resource,challenge,state,scope,revision",params![nonce,csrf,iss.id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,Option<String>>(4)?,r.get::<_,String>(5)?,r.get::<_,i64>(6)?)))?;
 Ok((iss,row,logged(c,&h)?))
 }).await;
    let Ok((iss, (client, redir, res, challenge, state, scope, rev), logged)) = login else {
        return error(StatusCode::BAD_REQUEST, "invalid_request");
    };
    let mut url = Url::parse(&redir).unwrap();
    if let Some(state) = state {
        url.query_pairs_mut().append_pair("state", &state);
    }
    url.query_pairs_mut().append_pair("iss", &iss.issuer_uri);
    if a.decision != "allow" {
        url.query_pairs_mut().append_pair("error", "access_denied");
        return Redirect::to(url.as_str()).into_response();
    }
    if !logged && s.db.verify(a.password.unwrap_or_default()).await.is_err() {
        return error(StatusCode::FORBIDDEN, "access_denied");
    }
    let result=s.db.tx(move|c|{
 let (_,_,t)=check(c,&iss.id,&client,&redir,&res)?;ensure!(t.revision==rev);
 s.ttl.validate()?;let code=opaque();let grant=new_prefixed_id("grant");let session=opaque();
 c.execute("DELETE FROM owner_sessions WHERE expires_at<=strftime('%FT%TZ','now')",[])?;
 c.execute("INSERT INTO owner_sessions VALUES(?,'owner',?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now','+10 minutes'),NULL)",params![hash(&session),opaque()])?;
 c.execute("UPDATE oauth_clients SET expires_at=NULL,last_used_at=strftime('%FT%TZ','now') WHERE id=?",[&client])?;
 c.execute("INSERT INTO oauth_grants(id,client_id,owner_id,route_id,scope,offline_access,created_at) VALUES(?,?,'owner',?,?,?,strftime('%FT%TZ','now'))",params![grant,client,t.route.id,scope,scope.contains("offline_access")])?;
 c.execute("INSERT INTO oauth_codes VALUES(?,?,?,?,?,?,'S256',?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now',?||' seconds'),NULL)",params![hash(&code),grant,client,t.route.id,redir,challenge,res,scope,s.ttl.code])?;
 gateway_storage::audit(c,"oauth.authorize",&t.route.project_id)?;
 Ok((code,session))
 }).await;
    match result {
        Ok((code, session)) => {
            url.query_pairs_mut().append_pair("code", &code);
            ([(header::SET_COOKIE,format!("__Host-owner={session}; Path=/; Max-Age=600; Secure; HttpOnly; SameSite=Lax"))],Redirect::to(url.as_str())).into_response()
        }
        _ => error(StatusCode::BAD_REQUEST, "invalid_request"),
    }
}
