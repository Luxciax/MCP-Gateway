use super::*;

fn input(method: &str) -> Value {
    let reference = json!({"type":"string","minLength":1,"description":"项目 ID 或 slug / Project ID or slug"});
    let upstream = json!({"type":"string","format":"uri","description":"Loopback HTTP(S) with explicit port, no credentials, query or fragment. 例如 http://127.0.0.1:8765/mcp"});
    let public = json!({"type":"string","format":"uri","pattern":"^https://","description":"HTTPS without credentials, query or fragment"});
    let names = json!({"type":"array","maxItems":1024,"items":{"type":"string","minLength":1,"maxLength":256,"pattern":"^[^*]+$","description":"Exact name, 1–256 UTF-8 bytes, no wildcards"}});
    let title = json!({"type":"string","minLength":1,"maxLength":80});
    let text = json!({"type":"string","minLength":1});
    let password = json!({"type":"string","writeOnly":true,"description":"stdin only, 12–512 UTF-8 bytes"});
    let (properties, required) = match method {
        "project.get" | "project.probe" => (json!({"project_ref":reference}), json!(["project_ref"])),
        "project.create" => (json!({
            "slug":{"type":"string","minLength":2,"maxLength":48,"pattern":"^[a-z0-9]+(-[a-z0-9]+)*$",
                "not":{"enum":gateway_core::RESERVED_SLUGS}},
            "name":title, "description":{"type":"string"}, "upstream_endpoint":upstream,
            "auth_type":{"type":"string","enum":["none"],"default":"none"},
            "hostname":{"type":"string","description":"Draft hostname without scheme, requires issuer_id"},
            "path":{"type":"string","enum":["/mcp"],"default":"/mcp"},
            "issuer_id":text, "legacy_public_url":public
        }), json!(["slug","name","upstream_endpoint"])),
        "project.plan" => (json!({
            "project_ref":reference,"name":title,"description":{"type":"string"},
            "enabled":{"type":"boolean"},"published":{"type":"boolean"},
            "migration_state":{"type":"string","enum":["legacy","parallel","gateway_only","rollback"]},
            "legacy_public_url":{"anyOf":[public,{"type":"null"}],"description":"null clears the legacy URL"},
            "upstream_endpoint":upstream, "tool_mode":{"type":"string","enum":["deny_all","allow_list","allow_all"]},
            "allowed_tools":names,"denied_tools":names,"methods":names,
            "allow_resources":{"type":"boolean"},"allow_prompts":{"type":"boolean"},
            "sse_keepalive_secs":{"type":"integer","minimum":0,"maximum":90},
            "timeout_ms":{"type":"integer","minimum":1000,"maximum":600000}
        }), json!(["project_ref"])),
        "route.list" | "grant.list" => (json!({"project_ref":reference}),json!([])),
        "logs.query" => (json!({"project_ref":reference,"limit":{"type":"integer","minimum":0,"maximum":500,"default":50}}),json!([])),
        "owner.init" => (json!({"username":text,"password":password}),json!(["password"])),
        "issuer.upsert" => (json!({"issuer_uri":public}),json!(["issuer_uri"])),
        "route.upsert" => (json!({"project_ref":reference,"hostname":text,"issuer_id":text}),json!(["project_ref","hostname","issuer_id"])),
        "secret.set" => (json!({"project_ref":reference,"secret":{"type":"string","writeOnly":true}}),json!(["project_ref","secret"])),
        "grant.revoke" => (json!({"grant_id":text}),json!(["grant_id"])),
        "plan.approve" => (json!({"plan_id":text,"password":password}),json!(["plan_id","password"])),
        "project.apply" => (json!({"plan_id":text}),json!(["plan_id"])),
        "recovery.export" => (json!({"password":password,"recovery_password":password}),json!(["password","recovery_password"])),
        _ => (json!({}),json!([])),
    };
    let mut schema = json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    if method == "project.plan" { schema["minProperties"] = json!(2); }
    if method == "project.create" {
        schema["dependentRequired"] = json!({"hostname":["issuer_id"],"issuer_id":["hostname"],"path":["hostname"]});
    }
    schema
}

// Fail closed on unknown fields and missing dependencies before forwarding to the
// typed storage validators. In particular, never silently widen a list filter.
pub fn valid_args(method: &str, v: &Value) -> bool {
    let Some(obj) = v.as_object() else { return false };
    let schema = input(method);
    let present = |k: &Value| k.as_str().is_some_and(|s| obj.contains_key(s));
    if obj.len() < schema["minProperties"].as_u64().unwrap_or(0) as usize
        || !schema["required"].as_array().unwrap().iter().all(present) {
        return false;
    }
    obj.iter().all(|(k, value)| {
        let spec = &schema["properties"][k];
        if let Some(keys) = schema["dependentRequired"][k].as_array() {
            if !keys.iter().all(present) { return false; }
        }
        match spec["type"].as_str() {
            Some("string") => value.is_string(),
            Some("integer") => value.as_u64().is_some_and(|n| {
                n >= spec["minimum"].as_u64().unwrap_or_default()
                    && n <= spec["maximum"].as_u64().unwrap_or(u64::MAX)
            }),
            Some("boolean") => value.is_boolean(),
            Some("array") => value.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            _ => spec["anyOf"].is_array() && (value.is_null() || value.is_string()),
        }
    })
}

pub fn tools_list() -> Vec<Value> {
    tools().map(|t| json!({
        "name":t.name,"description":t.summary,"inputSchema":input(t.ipc_method)
    })).collect()
}

pub fn contracts() -> Value {
    let commands = [
        ("owner init [--username NAME]", "owner.init", "initialized", "password"),
        ("status","gateway.status","GatewayStatusResponse",""),
        ("issuer add <issuer_uri>","issuer.upsert","IssuerConfig",""),
        ("issuer list","issuer.list","IssuerConfig[]",""),
        ("project create <slug> <name> <upstream_endpoint>","project.create","ProjectDetailResponse",""),
        ("project list","project.list","Project[]",""),
        ("project get <project_ref>","project.get","ProjectDetailResponse",""),
        ("project plan <project_ref> --changes <JSON>","project.plan","ChangePlanResponse",""),
        ("project approve <plan_id>","plan.approve","project_id, approved, applied","password"),
        ("project apply <plan_id>","project.apply","project_id, approved, applied",""),
        ("project probe <project_ref>","project.probe","ProbeProjectResponse",""),
        ("route add <project_ref> <hostname> <issuer_id>","route.upsert","id, published",""),
        ("route list [project_ref]","route.list","RouteConfig[]",""),
        ("secret set <project_ref>","secret.set","ChangePlanResponse","secret"),
        ("grant list [project_ref]","grant.list","ListGrantsResponse",""),
        ("grant revoke <grant_id>","grant.revoke","ChangePlanResponse",""),
        ("health","health.get","GatewayStatusResponse + projects, process_alive",""),
        ("logs [--project-ref REF] [--limit N]","logs.query","QueryLogsResponse",""),
        ("plan list","plan.list","PendingPlanSummary[]",""),
        ("backup create","backup.create","BackupCreateResponse",""),
        ("recovery export","recovery.export","RecoveryExportResponse","password,recovery_password"),
        ("doctor","doctor","DoctorResponse",""),
        ("schema","","commands, tools",""),
        ("service hint","","preview_only, commands",""),
        ("mcp-admin","","MCP JSON-RPC over stdio",""),
    ].into_iter().map(|(usage, method, output, stdin)| json!({
        "usage":usage,"ipc_method":(!method.is_empty()).then_some(method),
        "paramsSchema":input(method),"result":output,
        "stdin_lines":stdin.split(',').filter(|s| !s.is_empty()).collect::<Vec<_>>()
    })).collect::<Vec<_>>();
    json!({"api_version":API_VERSION,"global_options":["--json","--pipe <LOCAL_PIPE>"],
        "commands":commands,"tools":tools_list()})
}

pub fn service_hint() -> Result<Value> {
    let sid = pipe::current_sid()?;
    let exe = std::env::current_exe()?.with_file_name("gatewayd.exe");
    let exe = exe.to_string_lossy().replace('\'', "''");
    Ok(json!({
        "preview_only":true,"shell":"PowerShell 7","allowed_sid":sid,
        "notes":["仅预览，需核对受保护的程序路径、安装用户 SID 和全新数据目录。",
            "仅授予服务身份数据目录修改权。交互用户通过 Named Pipe 管理。",
            "SCM 重启延时为 5、30、120 秒，之后停止自动恢复。"],
        "commands":[
            format!(r#"$bin = '"{exe}" --service --data-dir "C:\ProgramData\MCP Gateway\data" --allow-sid {sid}'"#),
            r#"sc.exe create McpGateway binPath= $bin start= auto obj= 'NT SERVICE\McpGateway'"#,
            r#"sc.exe sidtype McpGateway unrestricted"#,
            r#"$data = 'C:\ProgramData\MCP Gateway\data'"#,
            r#"New-Item -ItemType Directory -Path $data -ErrorAction Stop"#,
            r#"icacls.exe $data /inheritance:r /grant:r 'NT SERVICE\McpGateway:(OI)(CI)M' '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F'"#,
            r#"sc.exe failure McpGateway reset= 86400 actions= restart/5000/restart/30000/restart/120000//0"#,
            r#"sc.exe failureflag McpGateway 1"#
        ]
    }))
}
