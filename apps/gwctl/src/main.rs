mod schema;
use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use gateway_api::*;
use gateway_core::new_prefixed_id;
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};
#[derive(Parser)]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long,global=true,default_value=NAMED_PIPE_PATH)]
    pipe: String,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    #[command(subcommand)]
    Owner(Owner),
    Status,
    #[command(subcommand)]
    Issuer(Issuer),
    #[command(subcommand)]
    Project(Project),
    #[command(subcommand)]
    Route(Route),
    #[command(subcommand)]
    Secret(Secret),
    #[command(subcommand)]
    Grant(Grant),
    Health,
    Logs {
        #[arg(long)]
        project_ref: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    #[command(subcommand)]
    Plan(Plan),
    #[command(subcommand)]
    Backup(Backup),
    #[command(subcommand)]
    Recovery(Recovery),
    #[command(subcommand)]
    Service(Service),
    Doctor,
    Schema,
    McpAdmin,
}
#[derive(Subcommand)]
enum Plan { List }
#[derive(Subcommand)]
enum Backup { Create }
#[derive(Subcommand)]
enum Recovery { Export }
#[derive(Subcommand)]
enum Service { Hint }
#[derive(Subcommand)]
enum Owner {
    Init {
        #[arg(long, default_value = "owner")]
        username: String,
    },
}
#[derive(Subcommand)]
enum Issuer {
    Add { issuer_uri: String },
    List,
}
#[derive(Subcommand)]
enum Project {
    Create {
        slug: String,
        name: String,
        upstream_endpoint: String,
    },
    List,
    Get {
        project_ref: String,
    },
    Plan {
        project_ref: String,
        #[arg(long)]
        changes: String,
    },
    Approve {
        plan_id: String,
    },
    Apply {
        plan_id: String,
    },
    Probe {
        project_ref: String,
    },
}
#[derive(Subcommand)]
enum Route {
    Add {
        project_ref: String,
        hostname: String,
        issuer_id: String,
    },
    List {
        project_ref: Option<String>,
    },
}
#[derive(Subcommand)]
enum Secret {
    Set { project_ref: String },
}
#[derive(Subcommand)]
enum Grant {
    List { project_ref: Option<String> },
    Revoke { grant_id: String },
}
fn sensitive(prompt: &str) -> Result<String> {
    use windows_sys::Win32::System::Console::*;
    let mut s = String::new();
    if io::stdin().is_terminal() {
        eprint!("{prompt} ");
        unsafe {
            let h = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0;
            ensure!(
                GetConsoleMode(h, &mut mode) != 0
                    && SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT) != 0
            );
            let read = io::stdin().read_line(&mut s);
            let restored = SetConsoleMode(h, mode);
            eprintln!();
            ensure!(restored != 0);
            read?;
        }
    } else {
        io::stdin().read_line(&mut s)?;
    }
    let s = s.trim_end_matches(['\n', '\r']);
    ensure!(!s.is_empty());
    Ok(s.into())
}
fn args(cmd: Command) -> Result<(&'static str, Value)> {
    Ok(match cmd {
        Command::Owner(Owner::Init { username }) => (
            "owner.init",
            json!({"username":username,"password":sensitive("初始化所有者口令（至少 12 字节）")?}),
        ),
        Command::Status => ("gateway.status", json!({})),
        Command::Issuer(Issuer::Add { issuer_uri }) => {
            ("issuer.upsert", json!({"issuer_uri":issuer_uri}))
        }
        Command::Issuer(Issuer::List) => ("issuer.list", json!({})),
        Command::Project(p) => match p {
            Project::Create {
                slug,
                name,
                upstream_endpoint,
            } => (
                "project.create",
                json!({"slug":slug,"name":name,"upstream_endpoint":upstream_endpoint}),
            ),
            Project::List => ("project.list", json!({})),
            Project::Get { project_ref } => ("project.get", json!({"project_ref":project_ref})),
            Project::Probe { project_ref } => ("project.probe", json!({"project_ref":project_ref})),
            Project::Plan {
                project_ref,
                changes,
            } => {
                let mut v: Value = serde_json::from_str(&changes)?;
                ensure!(v.is_object());
                v["project_ref"] = json!(project_ref);
                ("project.plan", v)
            }
            Project::Approve { plan_id } => (
                "plan.approve",
                json!({"plan_id":plan_id,"password":sensitive("核对计划后输入所有者口令")?}),
            ),
            Project::Apply { plan_id } => ("project.apply", json!({"plan_id":plan_id})),
        },
        Command::Route(Route::Add {
            project_ref,
            hostname,
            issuer_id,
        }) => (
            "route.upsert",
            json!({"project_ref":project_ref,"hostname":hostname,"issuer_id":issuer_id}),
        ),
        Command::Route(Route::List { project_ref }) => {
            ("route.list", json!({"project_ref":project_ref}))
        }
        Command::Secret(Secret::Set { project_ref }) => (
            "secret.set",
            json!({"project_ref":project_ref,"secret":sensitive("上游 Bearer")?}),
        ),
        Command::Grant(Grant::Revoke { grant_id }) => {
            ("grant.revoke", json!({"grant_id":grant_id}))
        }
        Command::Grant(Grant::List { project_ref }) => {
            ("grant.list", json!({"project_ref":project_ref}))
        }
        Command::Health => ("health.get", json!({})),
        Command::Logs { project_ref, limit } => (
            "logs.query",
            json!({"project_ref":project_ref,"limit":limit}),
        ),
        Command::Plan(Plan::List) => ("plan.list", json!({})),
        Command::Backup(Backup::Create) => ("backup.create", json!({})),
        Command::Recovery(Recovery::Export) => {
            let password = sensitive("所有者口令")?;
            let recovery = sensitive("恢复口令（12–512 字节）")?;
            ("recovery.export", json!({"password":password,"recovery_password":recovery}))
        }
        Command::Doctor => ("doctor", json!({})),
        Command::Schema | Command::Service(_) | Command::McpAdmin => unreachable!(),
    })
}
async fn call(path: &str, id: &str, m: &str, params: Value) -> Result<IpcResponse> {
    pipe::call(
        path,
        &IpcRequest {
            jsonrpc: "2.0".into(),
            id: id.into(),
            method: m.into(),
            params,
        },
    )
    .await
}
fn tools() -> impl Iterator<Item = &'static AdminMcpToolSpec> {
    ADMIN_MCP_TOOLS
        .iter()
        .filter(|t| matches!(t.ipc_method,
            "gateway.status" | "dashboard.snapshot" | "project.list" | "project.get" |
            "project.create" | "project.plan" | "project.probe" | "route.list" |
            "grant.list" | "plan.list" | "health.get" | "logs.query" | "doctor"))
}
async fn mcp(path: &str, r: Value) -> Value {
    let id = &r["id"];
    let error =
        |code: i32, msg: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}});
    if r["jsonrpc"] != "2.0" {
        return error(-32600, "Invalid Request");
    }
    let result = match r["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":if r["params"]["protocolVersion"]=="2025-06-18"{"2025-06-18"}else{"2025-11-25"},"capabilities":{"tools":{}},"serverInfo":{"name":"gwctl","version":env!("CARGO_PKG_VERSION")}})
        }
        Some("ping") => json!({}),
        Some("tools/list") => json!({"tools":schema::tools_list()}),
        Some("tools/call") => {
            let Some(t) = tools().find(|t| r["params"]["name"] == t.name) else {
                return error(-32602, "Tool unavailable");
            };
            let arguments = r["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !schema::valid_args(t.ipc_method, &arguments) {
                return error(-32602, "Invalid tool arguments. See tools/list inputSchema.");
            }
            match call(
                path,
                &new_prefixed_id("req"),
                t.ipc_method,
                arguments,
            )
            .await
            {
                Ok(out) => {
                    json!({"isError":out.error.is_some(),"content":[{"type":"text","text":out.result.unwrap_or_else(||json!(out.error)).to_string()}]})
                }
                Err(_) => return error(-32603, "Management unavailable"),
            }
        }
        _ => return error(-32601, "Method not found"),
    };
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
async fn admin(path: &str) -> Result<()> {
    for line in io::stdin().lines() {
        let line = line?;
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(r) if r.get("id").is_none() && r["method"].is_string() => continue,
            Ok(r) => mcp(path, r).await,
            Err(_) => {
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
            }
        };
        writeln!(io::stdout(), "{reply}")?;
        io::stdout().flush()?;
    }
    Ok(())
}
fn failure(id: &str) -> ApiResponse<Value> {
    ApiResponse::err(
        id,
        ApiError {
            code: "CLI_ERROR".into(),
            message: "参数无效或本机管理管道不可用".into(),
            retryable: false,
            plan_id: None,
        },
    )
}
#[tokio::main]
async fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    let id = new_prefixed_id("req");
    let cli = match Cli::try_parse() {
        Ok(v) => v,
        Err(e) => {
            if std::env::args().any(|x| x == "--json") {
                println!("{}", json!(failure(&id)));
                return ExitCode::FAILURE;
            }
            e.exit()
        }
    };
    if matches!(cli.command, Command::McpAdmin) {
        return if admin(&cli.pipe).await.is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let result = async {
        let local = match &cli.command {
            Command::Schema => Some(schema::contracts()),
            Command::Service(Service::Hint) => Some(schema::service_hint()?),
            _ => None,
        };
        if let Some(data) = local {
            return Ok(IpcResponse {
                jsonrpc: "2.0".into(), id: id.clone(), result: Some(data), error: None,
            });
        }
        let (m, p) = args(cli.command)?;
        call(&cli.pipe, &id, m, p).await
    }
    .await;
    let out = match result {
        Ok(r) => match r.error {
            Some(e) => ApiResponse::err(&id, e),
            None => ApiResponse::ok(&id, r.result.unwrap_or_default()),
        },
        Err(_) => failure(&id),
    };
    if cli.json {
        println!("{}", json!(out))
    } else if let Some(data) = out.data {
        println!("{}", serde_json::to_string_pretty(&data).unwrap())
    } else if let Some(err) = out.error {
        eprintln!("{} {}", err.code, err.message)
    }
    if out.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_approval_or_apply_on_stdio() {
        assert!(tools().all(|t| !matches!(
            t.ipc_method,
            "plan.approve" | "project.apply" | "secret.set" | "grant.revoke" | "owner.init"
        )));
        assert!(Cli::try_parse_from(["gwctl", "project", "apply", "example", "--yes"]).is_err());
    }
}
