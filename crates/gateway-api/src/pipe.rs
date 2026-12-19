use super::*;
use anyhow::{Result, ensure};
use std::{io, os::windows::io::AsRawHandle, ptr::null_mut, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};
pub fn local(name: &str) -> Result<()> {
    ensure!(name.strip_prefix(r"\\.\pipe\").is_some_and(|s| {
        !s.is_empty()
            && s.len() < 200
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    }));
    Ok(())
}
fn checked(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
// Owned token data stays aligned and alive through SID conversion.
fn sid(process: HANDLE) -> Result<String> {
    unsafe {
        let mut token = null_mut();
        checked(OpenProcessToken(process, TOKEN_QUERY, &mut token))?;
        token_sid(token)
    }
}
fn token_sid(token: HANDLE) -> Result<String> {
    unsafe {
        let mut data = [0usize; 128];
        let mut used = 0;
        let ok = checked(GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut used,
        ));
        CloseHandle(token);
        ok?;
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        sid_string(user.User.Sid)
    }
}
fn sid_string(value: PSID) -> Result<String> {
    unsafe {
        let mut ptr = null_mut();
        checked(ConvertSidToStringSidW(value, &mut ptr))?;
        let mut n = 0;
        while *ptr.add(n) != 0 {
            n += 1
        }
        let result = String::from_utf16(std::slice::from_raw_parts(ptr, n));
        LocalFree(ptr.cast());
        Ok(result?)
    }
}
pub fn current_sid() -> Result<String> {
    unsafe { sid(GetCurrentProcess()) }
}

fn validate_sid(s: &str) -> Result<()> {
    ensure!(s.starts_with("S-1-") && s.len() < 185
        && s[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-'));
    unsafe {
        let wide: Vec<_> = s.encode_utf16().chain([0]).collect();
        let mut value = null_mut();
        checked(ConvertStringSidToSidW(wide.as_ptr(), &mut value))?;
        let canonical = sid_string(value);
        LocalFree(value);
        ensure!(canonical? == s);
    }
    Ok(())
}

fn default_service_sid() -> Result<String> {
    let name: Vec<_> = "NT SERVICE\\McpGateway\0".encode_utf16().collect();
    let mut data = [0usize; 32];
    let mut size = size_of_val(&data) as u32;
    let mut domain = [0u16; 256];
    let mut count = domain.len() as u32;
    let mut kind = 0;
    unsafe {
        checked(LookupAccountNameW(null_mut(), name.as_ptr(), data.as_mut_ptr().cast(),
            &mut size, domain.as_mut_ptr(), &mut count, &mut kind))?;
        sid_string(data.as_mut_ptr().cast())
    }
}

fn process_sid(pipe: HANDLE, server: bool) -> Result<String> {
    unsafe {
        let mut pid = 0;
        checked(if server {
            GetNamedPipeServerProcessId(pipe, &mut pid)
        } else {
            GetNamedPipeClientProcessId(pipe, &mut pid)
        })?;
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        ensure!(!handle.is_null());
        let other = sid(handle);
        CloseHandle(handle);
        other
    }
}

// Non-elevated callers often cannot open a virtual account's process token.
// Check the owner on the connected kernel object, never a path-based second open.
fn pipe_owner(pipe: HANDLE) -> Result<String> {
    unsafe {
        let mut owner = null_mut();
        let mut sd = null_mut();
        let status = GetSecurityInfo(pipe, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION,
            &mut owner, null_mut(), null_mut(), null_mut(), &mut sd);
        ensure!(status == ERROR_SUCCESS);
        let result = sid_string(owner);
        LocalFree(sd);
        result
    }
}

fn service_name(owner: &str) -> Result<String> {
    if owner == "S-1-5-18" {
        return Ok("McpGateway".into());
    }
    ensure!(owner.starts_with("S-1-5-80-"));
    let wide: Vec<_> = owner.encode_utf16().chain([0]).collect();
    let mut name = [0u16; 257];
    let mut domain = [0u16; 256];
    let mut n = name.len() as u32;
    let mut d = domain.len() as u32;
    let mut kind = 0;
    unsafe {
        let mut value = null_mut();
        checked(ConvertStringSidToSidW(wide.as_ptr(), &mut value))?;
        let lookup = checked(LookupAccountSidW(null_mut(), value, name.as_mut_ptr(),
            &mut n, domain.as_mut_ptr(), &mut d, &mut kind));
        LocalFree(value);
        lookup?;
    }
    Ok(String::from_utf16(&name[..n as usize])?)
}

fn check_service_process(pipe: HANDLE, owner: &str) -> Result<()> {
    use windows_service::{
        service::{ServiceAccess, ServiceState},
        service_manager::{ServiceManager, ServiceManagerAccess},
    };
    let mut pid = 0;
    unsafe { checked(GetNamedPipeServerProcessId(pipe, &mut pid))?; }
    let scm = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let status = scm.open_service(service_name(owner)?, ServiceAccess::QUERY_STATUS)?.query_status()?;
    ensure!(pid != 0 && status.process_id == Some(pid) && status.current_state == ServiceState::Running);
    Ok(())
}

fn check_server(pipe: HANDLE, service: Option<&str>) -> Result<()> {
    let owner = pipe_owner(pipe)?;
    let user = current_sid()?;
    let trusted = |s: &str| s == user || s == "S-1-5-18" || Some(s) == service;
    match process_sid(pipe, true) {
        Ok(other) => ensure!(trusted(&other) && (owner == other || owner == "S-1-5-32-544")),
        Err(_) => {
            ensure!(trusted(&owner) && owner != user);
            check_service_process(pipe, &owner)?;
        }
    }
    Ok(())
}

pub fn server(name: &str, first: bool) -> Result<NamedPipeServer> {
    server_with_sids(name, first, &[])
}
pub fn server_with_sids(name: &str, first: bool, extra: &[String]) -> Result<NamedPipeServer> {
    local(name)?;
    unsafe {
        let owner = sid(GetCurrentProcess())?;
        let mut acl = format!("O:{owner}D:P(A;;GA;;;{owner})");
        for allowed in extra {
            validate_sid(allowed)?;
            // FILE_GENERIC_READ | FILE_WRITE_DATA, excluding FILE_CREATE_PIPE_INSTANCE.
            acl.push_str(&format!("(A;;0x12008b;;;{allowed})"));
        }
        let sddl: Vec<_> = acl.encode_utf16().chain([0]).collect();
        let mut sd = null_mut();
        checked(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut sd,
            null_mut(),
        ))?;
        let mut attr = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let result = ServerOptions::new()
            .reject_remote_clients(true)
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, (&raw mut attr).cast());
        LocalFree(sd);
        Ok(result?)
    }
}
pub fn check_client(pipe: &NamedPipeServer) -> Result<()> {
    ensure!(process_sid(pipe.as_raw_handle(), false)? == current_sid()?);
    Ok(())
}

/// Call after reading the frame so Windows identifies its actual sender.
pub fn check_client_with_sids(pipe: &NamedPipeServer, extra: &[String]) -> Result<()> {
    unsafe {
        checked(ImpersonateNamedPipeClient(pipe.as_raw_handle()))?;
        let mut token = null_mut();
        let opened = checked(OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token));
        // Never return a thread with an impersonated identity to Tokio.
        if RevertToSelf() == 0 { std::process::abort(); }
        opened?;
        let other = token_sid(token)?;
        ensure!(other == current_sid()? || extra.contains(&other));
        Ok(())
    }
}
pub async fn read<T: serde::de::DeserializeOwned>(io: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let len = io.read_u32_le().await? as usize;
    ensure!((1..=MAX_IPC_FRAME_BYTES).contains(&len));
    let mut body = vec![0; len];
    io.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}
pub async fn write(io: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= MAX_IPC_FRAME_BYTES);
    io.write_u32_le(bytes.len() as u32).await?;
    io.write_all(&bytes).await?;
    io.flush().await?;
    Ok(())
}
fn connect(name: &str) -> io::Result<NamedPipeClient> {
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let h = CreateFileW(wide.as_ptr(), GENERIC_READ | FILE_WRITE_DATA, 0, null_mut(),
            OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            null_mut());
        if h == INVALID_HANDLE_VALUE { return Err(io::Error::last_os_error()); }
        NamedPipeClient::from_raw_handle(h)
    }
}
pub async fn call(name: &str, req: &IpcRequest) -> Result<IpcResponse> {
    call_with_service_sid(name, req, None).await
}
pub async fn call_with_service_sid(name: &str, req: &IpcRequest, service: Option<&str>) -> Result<IpcResponse> {
    local(name)?;
    let default;
    let service = match service {
        Some(s) => { validate_sid(s)?; Some(s) }
        None => { default = default_service_sid().ok(); default.as_deref() }
    };
    tokio::time::timeout(Duration::from_secs(605), async {
        let mut tries = 0;
        let mut pipe = loop {
            match connect(name) {
                Ok(p) => break p,
                Err(e) if e.raw_os_error() == Some(231) && tries < 50 => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => return Err(e.into()),
            }
        };
        check_server(pipe.as_raw_handle(), service)?;
        write(&mut pipe, req).await?;
        let reply: IpcResponse = read(&mut pipe).await?;
        ensure!(
            reply.jsonrpc == "2.0"
                && reply.id == req.id
                && reply.result.is_some() != reply.error.is_some()
        );
        Ok(reply)
    })
    .await?
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rejects_oversize_before_reading_payload() {
        let prefix = ((MAX_IPC_FRAME_BYTES + 1) as u32).to_le_bytes();
        let mut bytes = &prefix[..];
        assert!(read::<Value>(&mut bytes).await.is_err());
        assert!(local(r"\\remote\pipe\other").is_err());
        assert!(local(NAMED_PIPE_PATH).is_ok());
    }
}
