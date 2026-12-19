use super::*;
use gateway_api::*;
use gateway_core::*;
use rusqlite::{Params, Row};
use serde_json::{Value, json};
pub fn list<T>(
    c: &Connection,
    sql: &str,
    args: impl Params,
    f: impl FnMut(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(c.prepare(sql)?
        .query_map(args, f)?
        .collect::<rusqlite::Result<_>>()?)
}
pub fn endpoint(s: &str) -> Result<String> {
    let url = validate_loopback_upstream(s)?;
    ensure!(
        matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && url.query().is_none()
    );
    Ok(url.into())
}
pub fn issuer(c: &Connection, host: &str) -> Result<IssuerConfig> {
    c.query_row(
        "SELECT id,issuer_uri,enabled FROM issuers WHERE enabled AND issuer_uri='https://'||?",
        [host],
        issuer_row,
    )
    .map_err(Into::into)
}
fn issuer_row(r: &Row) -> rusqlite::Result<IssuerConfig> {
    Ok(IssuerConfig {
        id: r.get(0)?,
        issuer_uri: r.get(1)?,
        enabled: r.get(2)?,
    })
}
pub fn routes(c: &Connection, project: Option<&str>) -> Result<Vec<RouteConfig>> {
    list(
        c,
        "SELECT id,project_id,hostname,path,resource_uri,issuer_id,published FROM routes WHERE ?1 IS NULL OR project_id=?1",
        [project],
        |r| {
            Ok(RouteConfig {
                id: r.get(0)?,
                project_id: r.get(1)?,
                hostname: r.get(2)?,
                path: r.get(3)?,
                resource_uri: r.get(4)?,
                issuer_id: r.get(5)?,
                published: r.get(6)?,
            })
        },
    )
}
pub fn project_id(c: &Connection, s: &str) -> Result<String> {
    Ok(
        c.query_row("SELECT id FROM projects WHERE id=?1 OR slug=?1", [s], |r| {
            r.get(0)
        })?,
    )
}
pub fn detail(c: &Connection, s: &str) -> Result<ProjectDetailResponse> {
    let pid = project_id(c, s)?;
    let data:String=c.query_row("SELECT json_object('id',id,'slug',slug,'name',name,'description',description,'enabled',json(iif(enabled,'true','false')),'migration_state',migration_state,'legacy_public_url',legacy_public_url,'revision',revision,'created_at',created_at,'updated_at',updated_at) FROM projects WHERE id=?",[&pid],|r|r.get(0))?;
    let project: Project = serde_json::from_str(&data)?;
    let upstream=c.query_row("SELECT id,endpoint,auth_type,secret_id,timeout_ms,sse_keepalive_secs,enabled FROM upstreams WHERE project_id=?",[&pid],|r|Ok(UpstreamConfig{id:r.get(0)?,project_id:pid.clone(),endpoint:r.get(1)?,auth_type:if r.get::<_,String>(2)?=="none"{UpstreamAuthType::None}else{UpstreamAuthType::StaticBearer},secret_id:r.get(3)?,timeout_ms:r.get(4)?,sse_keepalive_secs:r.get(5)?,enabled:r.get(6)?})).optional()?;
    let mut policy=c.query_row("SELECT revision,tool_mode,allow_resources,allow_prompts FROM project_policies WHERE project_id=?",[&pid],|r|Ok(ProjectPolicy{project_id:pid.clone(),revision:r.get(0)?,tool_mode:match r.get::<_,String>(1)?.as_str(){"allow_all"=>ToolMode::AllowAll,"allow_list"=>ToolMode::AllowList,_=>ToolMode::DenyAll},allow_resources:r.get(2)?,allow_prompts:r.get(3)?,allowed_tools:vec![],denied_tools:vec![]}))?;
    for (name, effect) in list(
        c,
        "SELECT tool_name,effect FROM tool_rules WHERE project_id=? ORDER BY tool_name",
        [&pid],
        |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
    )? {
        if effect == "deny" {
            policy.denied_tools.push(name)
        } else {
            policy.allowed_tools.push(name)
        }
    }
    Ok(ProjectDetailResponse {
        has_legacy_entry: project.legacy_public_url.is_some(),
        project,
        upstream,
        routes: routes(c, Some(&pid))?,
        policy,
        health: HealthDimensions::default(),
    })
}
#[derive(Clone)]
pub struct Target {
    pub route: RouteConfig,
    pub issuer: IssuerConfig,
    pub upstream: UpstreamConfig,
    pub policy: ProjectPolicy,
    pub name: String,
    pub extensions: Vec<String>,
    pub revision: i64,
}
pub fn target(c: &Connection, host: &str, path: &str) -> Result<Target> {
    let (pid,uri,ext):(String,String,String)=c.query_row("SELECT r.project_id,i.issuer_uri,p.capabilities_json FROM routes r JOIN issuers i ON i.id=r.issuer_id JOIN project_policies p ON p.project_id=r.project_id WHERE r.hostname=? AND r.path=? AND r.published AND i.enabled",params![host,path],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let d = detail(c, &pid)?;
    let route = d
        .routes
        .into_iter()
        .find(|r| r.hostname == host && r.path == path)
        .ok_or(anyhow!("no route"))?;
    let upstream = d.upstream.ok_or(anyhow!("no upstream"))?;
    ensure!(d.project.enabled && upstream.enabled);
    let extensions = serde_json::from_value(
        serde_json::from_str::<Value>(&ext)?
            .get("methods")
            .cloned()
            .unwrap_or(json!([])),
    )?;
    Ok(Target {
        issuer: IssuerConfig {
            id: route.issuer_id.clone(),
            issuer_uri: uri,
            enabled: true,
        },
        route,
        policy: d.policy,
        upstream,
        name: d.project.name,
        revision: d.project.revision,
        extensions,
    })
}
pub fn field<'a>(v: &'a Value, name: &str) -> Result<&'a str> {
    v[name].as_str().ok_or(anyhow!("required field"))
}
pub fn draft_route(c: &Connection, pid: &str, v: &Value) -> Result<String> {
    let host = field(v, "hostname")?.to_ascii_lowercase();
    let path = validate_route_path(v["path"].as_str().unwrap_or("/mcp"))?;
    ensure!(path == "/mcp" && v.get("published").is_none_or(|x| x == false));
    let uri = format!("https://{host}{path}");
    let url = validate_public_https_uri(&uri)?;
    ensure!(url.host_str() == Some(host.as_str()) && url.as_str() == uri && !host.contains('*'));
    let rid = id("rt");
    let actual=c.query_row("INSERT INTO routes(id,project_id,hostname,path,resource_uri,issuer_id,created_at,updated_at) VALUES(?,?,?,?,?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now')) ON CONFLICT(hostname,path) DO UPDATE SET issuer_id=excluded.issuer_id,updated_at=excluded.updated_at WHERE NOT published AND project_id=excluded.project_id AND NOT EXISTS(SELECT 1 FROM oauth_grants WHERE route_id=routes.id) RETURNING id",params![rid,pid,host,path,uri,field(v,"issuer_id")?],|r|r.get(0))?;
    Ok(actual)
}
pub fn owner_ready(c: &Connection) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM owners WHERE id='owner' AND disabled_at IS NULL)",
        [],
        |r| r.get(0),
    )?)
}
pub fn manage(c: &Connection, method: &str, v: &Value, listen: &str) -> Result<Value> {
    let reference = v["project_ref"].as_str();
    let pid = reference.map(|s| project_id(c, s)).transpose()?;
    let filter = pid.as_deref();
    Ok(match method {
        "gateway.status" | "health.get" => {
            let (projects,published,grants):(usize,usize,usize)=c.query_row("SELECT (SELECT count(*) FROM projects),(SELECT count(*) FROM routes WHERE published),(SELECT count(*) FROM oauth_grants WHERE status='active')",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            json!(GatewayStatusResponse {
                version: env!("CARGO_PKG_VERSION").into(),
                service_state: ServiceHealthState::Healthy,
                owner_initialized: owner_ready(c)?,
                listen_addr: listen.into(),
                project_count: projects,
                published_route_count: published,
                active_grant_count: grants,
                tunnel: TunnelStatusSummary {
                    observed_service: "Cloudflared".into(),
                    ready_url: String::new(),
                    reachable: false,
                    ready_connections: None,
                    note: Some("等待首次观测".into()),
                    service_state: None,
                    status: None,
                    observed_at: None,
                },
                updated_at: chrono::Utc::now()
            })
        }
        "plan.list" => json!(plans::pending(c)?),
        "issuer.upsert" => {
            let url = validate_public_https_uri(field(v, "issuer_uri")?)?;
            ensure!(url.path() == "/" && url.port().is_none() && !url.as_str().contains('*'));
            let uri = url.origin().ascii_serialization();
            c.execute("INSERT OR IGNORE INTO issuers(id,issuer_uri,created_at,updated_at) VALUES(?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now'))",params![id("iss"),uri])?;
            let item = issuer(c, url.host_str().unwrap())?;
            audit(c, method, &item.id)?;
            json!(item)
        }
        "issuer.list" => json!(list(
            c,
            "SELECT id,issuer_uri,enabled FROM issuers",
            [],
            issuer_row
        )?),
        "project.create" => {
            let p: CreateProjectRequest = serde_json::from_value(v.clone())?;
            ensure!(
                p.auth_type == UpstreamAuthType::None
                    && v.get("published").is_none_or(|x| x == false)
            );
            if let Some(ref u) = p.legacy_public_url {
                validate_public_https_uri(u)?;
            }
            let project = id("prj");
            c.execute("INSERT INTO projects(id,slug,name,description,legacy_public_url,created_at,updated_at) VALUES(?,?,?,?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now'))",params![project,Slug::parse(&p.slug)?.as_str(),validate_display_name(&p.name)?,p.description,p.legacy_public_url])?;
            c.execute("INSERT INTO upstreams(id,project_id,endpoint,created_at,updated_at) VALUES(?,?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now'))",params![id("up"),project,endpoint(&p.upstream_endpoint)?])?;
            c.execute("INSERT INTO project_policies(project_id,updated_at) VALUES(?,strftime('%FT%TZ','now'))",[&project])?;
            if p.hostname.is_some() {
                draft_route(c, &project, v)?;
            }
            audit(c, method, &project)?;
            json!(detail(c, &project)?)
        }
        "project.get" => json!(detail(c, field(v, "project_ref")?)?),
        "project.list" => json!(
            list(c, "SELECT id FROM projects ORDER BY slug", [], |r| r
                .get::<_, String>(0))?
            .iter()
            .map(|s| detail(c, s).map(|d| d.project))
            .collect::<Result<Vec<_>>>()?
        ),
        "route.upsert" => {
            let project = filter.ok_or(anyhow!("missing project"))?;
            let rid = draft_route(c, project, v)?;
            c.execute("UPDATE projects SET revision=revision+1,updated_at=strftime('%FT%TZ','now') WHERE id=?",[project])?;
            audit(c, method, project)?;
            json!({"id":rid,"published":false})
        }
        "route.list" => json!(routes(c, filter)?),
        "grant.list" => {
            json!({"grants":list(c,"SELECT g.id,g.client_id,o.client_name,g.route_id,r.project_id,r.resource_uri,g.scope,g.offline_access,g.status,g.created_at,g.last_used_at,g.revoked_at FROM oauth_grants g JOIN routes r ON r.id=g.route_id JOIN oauth_clients o ON o.id=g.client_id WHERE ?1 IS NULL OR r.project_id=?1",[filter],|r|Ok(json!({"id":r.get::<_,String>(0)?,"client_id":r.get::<_,String>(1)?,"client_name":r.get::<_,Option<String>>(2)?,"route_id":r.get::<_,String>(3)?,"project_id":r.get::<_,String>(4)?,"resource_uri":r.get::<_,String>(5)?,"scope":r.get::<_,String>(6)?,"offline_access":r.get::<_,bool>(7)?,"status":r.get::<_,String>(8)?,"created_at":r.get::<_,String>(9)?,"last_used_at":r.get::<_,Option<String>>(10)?,"revoked_at":r.get::<_,Option<String>>(11)?})))?})
        }
        "logs.query" => {
            json!({"events":list(c,"SELECT id,actor,action,target,outcome,created_at,details_json,diagnostic_code,request_id FROM audit_events WHERE ?1 IS NULL OR target=?1 ORDER BY rowid DESC LIMIT ?2",params![filter,v["limit"].as_u64().unwrap_or(50).min(500)],|r|Ok(json!({"id":r.get::<_,String>(0)?,"actor":r.get::<_,String>(1)?,"action":r.get::<_,String>(2)?,"target":r.get::<_,String>(3)?,"outcome":r.get::<_,String>(4)?,"created_at":r.get::<_,String>(5)?,"details":serde_json::from_str::<Value>(&r.get::<_,String>(6)?).unwrap_or_default(),"diagnostic_code":r.get::<_,Option<String>>(7)?,"request_id":r.get::<_,Option<String>>(8)?})))?})
        }
        _ => anyhow::bail!("unknown method"),
    })
}

pub fn dashboard(c: &Connection, listen: &str) -> Result<DashboardSnapshotResponse> {
    let query = |method| manage(c, method, &Value::Null, listen);
    let ids = list(c, "SELECT id FROM projects ORDER BY slug", [], |r| r.get::<_, String>(0))?;
    Ok(DashboardSnapshotResponse {
        status: serde_json::from_value(query("gateway.status")?)?,
        projects: ids.iter().map(|id| detail(c, id)).collect::<Result<_>>()?,
        issuers: serde_json::from_value(query("issuer.list")?)?,
        grants: serde_json::from_value::<ListGrantsResponse>(query("grant.list")?)?.grants,
        pending_plans: plans::pending(c)?,
        recent_events: serde_json::from_value::<QueryLogsResponse>(query("logs.query")?)?.events,
    })
}
