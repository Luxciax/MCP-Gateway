use super::*;
use config::*;
use gateway_api::{ChangePlanResponse, FieldChange, PlanProjectChangeRequest};
use gateway_core::{RiskLevel, validate_display_name, validate_public_https_uri};
use serde_json::{Value, json};
fn digest(pid: &str, rev: i64, action: &str, risk: &str, payload: &str) -> String {
    hash(&json!([pid, rev, action, risk, payload]).to_string())
}
pub fn plan(store: &Store, c: &Connection, action: &str, v: Value) -> Result<Value> {
    let pid = if action == "grant.revoke" {
        c.query_row("SELECT project_id FROM routes JOIN oauth_grants g ON g.route_id=routes.id WHERE g.id=? AND g.status='active'",[field(&v,"grant_id")?],|r|r.get::<_,String>(0))?
    } else {
        project_id(c, field(&v, "project_ref")?)?
    };
    let d = detail(c, &pid)?;
    let rev = d.project.revision;
    let mut changes = vec![];
    let mut payload = json!({});
    let mut high = action != "project.plan";
    match action {
        "secret.set" => {
            payload["secret_id"] = json!(store.seal(c, field(&v, "secret")?)?);
        }
        "grant.revoke" => payload["grant_id"] = v["grant_id"].clone(),
        "project.plan" => {
            let _: PlanProjectChangeRequest = serde_json::from_value(v.clone())?;
            for (k, val) in v.as_object().unwrap() {
                match k.as_str() {
                    "project_ref" => continue,
                    "name" => {
                        validate_display_name(field(&v, k)?)?;
                    }
                    "description" => {
                        field(&v, k)?;
                    }
                    "migration_state" => {
                        field(&v, k)?;
                    }
                    "legacy_public_url" => {
                        if !val.is_null() {
                            validate_public_https_uri(field(&v, k)?)?;
                        }
                    }
                    "upstream_endpoint" => {
                        endpoint(field(&v, k)?)?;
                        high = true;
                        ensure!(
                            d.upstream.as_ref().unwrap().secret_id.is_none(),
                            "credential bound"
                        );
                    }
                    "enabled" | "published" | "allow_resources" | "allow_prompts" => {
                        ensure!(val.is_boolean());
                        high = true;
                        if k == "published" {
                            ensure!(!d.routes.is_empty());
                        }
                    }
                    "tool_mode" => {
                        field(&v, k)?;
                        high = true;
                    }
                    "allowed_tools" | "denied_tools" | "methods" => {
                        let names: Vec<String> = serde_json::from_value(val.clone())?;
                        ensure!(
                            names.len() <= 1024
                                && names.iter().all(|t| !t.trim().is_empty()
                                    && t.len() <= 256
                                    && !t.contains('*'))
                        );
                        high = true;
                    }
                    "sse_keepalive_secs" => ensure!(val.as_u64().is_some_and(|n| n <= 90)),
                    "timeout_ms" => {
                        ensure!(val.as_u64().is_some_and(|n| (1000..=600000).contains(&n)))
                    }
                    _ => anyhow::bail!("unknown field"),
                }
                payload[k] = val.clone();
            }
        }
        _ => anyhow::bail!("unknown action"),
    }
    let project = json!(d.project);
    let policy = json!(d.policy);
    let up = json!(d.upstream);
    for (k, val) in payload.as_object().unwrap() {
        let before = match k.as_str() {
            "published" => json!(
                d.routes
                    .iter()
                    .map(|r| (&r.resource_uri, r.published))
                    .collect::<Vec<_>>()
            ),
            "upstream_endpoint" => up["endpoint"].clone(),
            "methods" => serde_json::from_str::<Value>(&c.query_row(
                "SELECT capabilities_json FROM project_policies WHERE project_id=?",
                [&pid],
                |r| r.get::<_, String>(0),
            )?)?["methods"]
                .clone(),
            "grant_id" => json!("active"),
            _ => project
                .get(k)
                .or_else(|| policy.get(k))
                .or_else(|| up.get(k))
                .cloned()
                .unwrap_or_default(),
        };
        changes.push(FieldChange {
            field: k.clone(),
            before,
            after: val.clone(),
        });
    }
    ensure!(!changes.is_empty());
    let plan = id("plan");
    let risk = if high { "l2" } else { "l1" };
    let body = payload.to_string();
    c.execute("INSERT INTO change_plans(plan_id,project_id,actor,action,base_revision,risk_level,approval_required,payload_json,diff_json,digest,created_at,expires_at) VALUES(?,?,'local',?,?,?,?,?,?,?,strftime('%FT%TZ','now'),strftime('%FT%TZ','now','+5 minutes'))",params![plan,pid,action,rev,risk,high,body,json!(changes).to_string(),digest(&pid,rev,action,risk,&body)])?;
    audit(c, action, &pid)?;
    Ok(json!(ChangePlanResponse {
        plan_id: plan,
        project_id: Some(pid),
        base_revision: Some(rev),
        risk: if high { RiskLevel::L2 } else { RiskLevel::L1 },
        approval_required: high,
        changes,
        expires_in_secs: 300
    }))
}
pub fn finish(c: &Connection, plan: &str, approve: bool) -> Result<(String, Option<String>)> {
    let (pid,rev,action,risk,body,sum,approved):(String,i64,String,String,String,String,bool)=c.query_row("SELECT project_id,base_revision,action,risk_level,payload_json,digest,approved_at IS NOT NULL FROM change_plans JOIN projects ON projects.id=project_id AND projects.revision=base_revision WHERE plan_id=? AND applied_at IS NULL AND expires_at>strftime('%FT%TZ','now')",[plan],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?)))?;
    ensure!(digest(&pid, rev, &action, &risk, &body) == sum);
    if approve {
        ensure!(risk == "l2" && !approved);
        c.execute("UPDATE change_plans SET approved_by='owner',approved_at=strftime('%FT%TZ','now') WHERE plan_id=?",[plan])?;
        audit(c, "plan.approve", &pid)?;
        return Ok((pid, None));
    }
    ensure!(risk == "l1" || approved, "approval_required");
    let v: Value = serde_json::from_str(&body)?;
    ensure!(c.execute("UPDATE projects SET revision=revision+1,updated_at=strftime('%FT%TZ','now') WHERE id=? AND revision=?",params![pid,rev])?==1);
    for (k, val) in v.as_object().unwrap() {
        match k.as_str() {
            "grant_id" => {
                auth::revoke_grant(c, field(&v, k)?)?;
            }
            "secret_id" => {
                c.execute("UPDATE upstreams SET auth_type='static_bearer',secret_id=?,updated_at=strftime('%FT%TZ','now') WHERE project_id=?",params![field(&v,k)?,pid])?;
            }
            "published" => {
                c.execute("UPDATE routes SET published=?,updated_at=strftime('%FT%TZ','now') WHERE project_id=?",params![val.as_bool(),pid])?;
            }
            "allowed_tools" | "denied_tools" => {
                let effect = if k == "allowed_tools" {
                    "allow"
                } else {
                    "deny"
                };
                c.execute(
                    "DELETE FROM tool_rules WHERE project_id=? AND effect=?",
                    params![pid, effect],
                )?;
            }
            "methods" => {
                c.execute(
                    "UPDATE project_policies SET capabilities_json=? WHERE project_id=?",
                    params![json!({"methods":val}).to_string(), pid],
                )?;
            }
            _ => {
                let (table, column, key) = match k.as_str() {
                    "name" | "description" | "migration_state" | "legacy_public_url"
                    | "enabled" => ("projects", k.as_str(), "id"),
                    "upstream_endpoint" => ("upstreams", "endpoint", "project_id"),
                    "sse_keepalive_secs" | "timeout_ms" => ("upstreams", k.as_str(), "project_id"),
                    "tool_mode" | "allow_resources" | "allow_prompts" => {
                        ("project_policies", k.as_str(), "project_id")
                    }
                    _ => anyhow::bail!("invalid plan"),
                };
                let value = match val {
                    Value::String(s) => rusqlite::types::Value::Text(s.clone()),
                    Value::Bool(b) => (*b as i64).into(),
                    Value::Number(n) => n.as_i64().unwrap().into(),
                    _ => rusqlite::types::Value::Null,
                };
                c.execute(&format!("UPDATE {table} SET {column}=?,updated_at=strftime('%FT%TZ','now') WHERE {key}=?"),params![value,pid])?;
            }
        }
    }
    for (k, effect) in [("allowed_tools", "allow"), ("denied_tools", "deny")] {
        if let Some(names) = v[k].as_array() {
            for name in names {
                c.execute(
                    "INSERT INTO tool_rules VALUES(?,?,?,strftime('%FT%TZ','now'))",
                    params![pid, name.as_str(), effect],
                )?;
            }
        }
    }
    let revoked = v["grant_id"].as_str().map(str::to_owned);
    if revoked.is_none() {
        c.execute("UPDATE project_policies SET revision=revision+1,updated_at=strftime('%FT%TZ','now') WHERE project_id=?",[&pid])?;
    }
    c.execute(
        "UPDATE change_plans SET applied_at=strftime('%FT%TZ','now') WHERE plan_id=?",
        [plan],
    )?;
    audit(c, "project.apply", &pid)?;
    Ok((pid, revoked))
}

pub fn pending(c: &Connection) -> Result<Vec<gateway_api::PendingPlanSummary>> {
    let sql = "SELECT json_object(
        'plan_id',plan_id,'project_id',project_id,'action',action,'risk_level',risk_level,
        'approval_required',json(iif(approval_required,'true','false')),
        'approved_at',approved_at,'diff_json',json(diff_json),
        'created_at',created_at,'expires_at',expires_at)
        FROM change_plans WHERE applied_at IS NULL AND expires_at>strftime('%FT%TZ','now')
        ORDER BY created_at DESC, rowid DESC";
    list(c, sql, [], |r| r.get::<_, String>(0))?
        .into_iter().map(|row| Ok(serde_json::from_str(&row)?)).collect()
}
