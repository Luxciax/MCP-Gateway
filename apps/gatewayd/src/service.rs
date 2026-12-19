use super::*;
use std::{ffi::OsString, time::Duration};
use windows_service::{
    define_windows_service,
    service::{ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType},
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
};

const NAME: &str = "McpGateway";
define_windows_service!(ffi_main, service_main);

pub fn dispatch() -> anyhow::Result<()> {
    service_dispatcher::start(NAME, ffi_main)?;
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Reporter(ServiceStatusHandle);

impl Reporter {
    fn status(&self, state: ServiceState, code: u32) -> anyhow::Result<()> {
        let pending = matches!(state, ServiceState::StartPending | ServiceState::StopPending);
        self.0.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else { ServiceControlAccept::empty() },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: u32::from(pending),
            wait_hint: Duration::from_secs(if pending { 35 } else { 0 }),
            process_id: None,
        })?;
        Ok(())
    }

    pub fn transition(&self, running: bool) -> anyhow::Result<()> {
        self.status(if running { ServiceState::Running } else { ServiceState::StopPending }, 0)
    }
}

fn service_main(_: Vec<OsString>) {
    let stop = CancellationToken::new();
    let signal = stop.clone();
    let Ok(handle) = service_control_handler::register(NAME, move |control| {
        match control {
            ServiceControl::Stop | ServiceControl::Shutdown => signal.cancel(),
            ServiceControl::Interrogate => (),
            _ => return ServiceControlHandlerResult::NotImplemented,
        }
        ServiceControlHandlerResult::NoError
    }) else { return };
    let report = Reporter(handle);
    let result = (|| -> anyhow::Result<()> {
        report.status(ServiceState::StartPending, 0)?;
        let rt = tokio::runtime::Runtime::new()?;
        let result = rt.block_on(start(Args::parse(), Some((stop, report))));
        rt.shutdown_timeout(Duration::from_secs(5));
        result
    })();
    let _ = report.status(ServiceState::Stopped, if result.is_ok() { 0 } else { 1 });
}
