mod service;
use tokio_util::sync::CancellationToken;
use clap::Parser;
use std::{net::SocketAddr, path::PathBuf};
#[derive(Parser)]
struct Args {
    #[arg(long, required_unless_present="service", conflicts_with="service")]
    console: bool,
    #[arg(long)]
    service: bool,
    #[arg(long, default_value=gatewayd::health::DEFAULT_URL)]
    ready_url: String,
    #[arg(long, default_value=gatewayd::health::DEFAULT_SERVICE)]
    tunnel_service: String,
    #[arg(long)]
    allow_sid: Vec<String>,
    #[arg(long, default_value = "127.0.0.1:18787")]
    listen: SocketAddr,
    #[arg(long, default_value = "data")]
    data_dir: PathBuf,
    #[arg(long,default_value=gateway_api::NAMED_PIPE_PATH)]
    pipe: String,
    #[arg(long, default_value_t = 180)]
    code_secs: u32,
    #[arg(long, default_value_t = 1800)]
    access_secs: u32,
    #[arg(long, default_value_t = 2592000)]
    refresh_idle_secs: u32,
    #[arg(long, default_value_t = 7776000)]
    refresh_absolute_secs: u32,
}
fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.service {
        return service::dispatch();
    }
    tokio::runtime::Runtime::new()?.block_on(start(args, None))
}

async fn start(args: Args, service: Option<(CancellationToken, service::Reporter)>) -> anyhow::Result<()> {
    anyhow::ensure!(!args.service || args.data_dir.is_absolute(), "service requires absolute --data-dir");
    gateway_api::pipe::local(&args.pipe)?;
    let ttl = gateway_storage::auth::Lifetimes {
        code: args.code_secs,
        access: args.access_secs,
        idle: args.refresh_idle_secs,
        absolute: args.refresh_absolute_secs,
    };
    ttl.validate()?;
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    let db = gateway_storage::Store::open(args.data_dir).await?;
    let mut gateway = gatewayd::Gateway::new(db, listener.local_addr()?.to_string())?;
    gateway.ttl = ttl;
    gateway.allow_sids = args.allow_sid.into();
    gateway.monitor = gatewayd::health::Monitor::new(args.ready_url, args.tunnel_service)?;
    if let Some((stop, report)) = service {
        gateway.run_until(listener, args.pipe, stop, |running| report.transition(running)).await
    } else {
        gateway.run(listener, args.pipe).await
    }
}
