// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! asus-fan-broker - privileged broker for AsusWinIO64.dll.
//!
//! Runs elevated (as a Windows service under LocalSystem, or `--console` for
//! development), owns the DLL, and brokers fan control over the named pipe
//! `\\.\pipe\asus-fan-broker` using a line-delimited JSON protocol. See
//! `protocol.rs` for the operation set and `pipe.rs` (`SDDL`) for the
//! access-control policy.

#![cfg(windows)]

mod dll;
mod pipe;
mod protocol;
mod server;
mod state;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dll::Dll;
use pipe::{wake_listener, SecurityDescriptor, SDDL};
use server::{serve, SharedState};
use state::Shared;

const SERVICE_NAME: &str = "asus-fan-broker";
/// The DLL must sit next to the executable.
const DLL_FILE: &str = "AsusWinIO64.dll";

fn dll_path() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe
        .parent()
        .map(|p| p.join(DLL_FILE))
        .unwrap_or_else(|| PathBuf::from(DLL_FILE)))
}

/// Load the DLL and wrap it in the shared, mutex-guarded state.
fn init_shared() -> Result<SharedState, String> {
    let path = dll_path().map_err(|e| format!("locating executable: {e}"))?;
    let dll = unsafe { Dll::load(&path) }
        .map_err(|e| format!("loading {}: {e}", path.display()))?;
    Ok(Arc::new(Mutex::new(Shared::new(dll))))
}

fn build_security() -> Result<SecurityDescriptor, String> {
    SecurityDescriptor::from_sddl(SDDL).map_err(|e| format!("building pipe ACL: {e}"))
}

fn main() {
    if std::env::args().any(|a| a == "--console") {
        run_console();
        return;
    }
    // Started by the SCM: hand off to the service dispatcher. If that fails
    // (e.g. launched directly from a shell), fall back to console mode.
    if service::start_dispatcher().is_err() {
        run_console();
    }
}

/// Foreground mode for development. Ctrl-C triggers a graceful shutdown that
/// restores ASUS auto-control.
fn run_console() {
    let state = match init_shared() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("fatal: {e}");
            std::process::exit(1);
        }
    };
    let sd = match build_security() {
        Ok(sd) => sd,
        Err(e) => {
            eprintln!("fatal: {e}");
            std::process::exit(1);
        }
    };

    let running = Arc::new(AtomicBool::new(true));
    {
        let running = running.clone();
        let _ = ctrlc::set_handler(move || {
            running.store(false, Ordering::SeqCst);
            wake_listener();
        });
    }

    eprintln!("asus-fan-broker listening on {}", pipe::PIPE_NAME);
    serve(state, running, sd);
    eprintln!("asus-fan-broker stopped");
}

/// Windows service plumbing.
mod service {
    use std::ffi::OsString;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use windows_service::service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    };
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::{define_windows_service, service_dispatcher};

    use crate::pipe::wake_listener;
    use crate::{build_security, init_shared, serve, SERVICE_NAME};

    define_windows_service!(ffi_service_main, service_main);

    pub fn start_dispatcher() -> windows_service::Result<()> {
        service_dispatcher::start(SERVICE_NAME, ffi_service_main)
    }

    fn service_main(_args: Vec<OsString>) {
        if let Err(e) = run() {
            eprintln!("service error: {e}");
        }
    }

    fn status(state: ServiceState, accept: ServiceControlAccept) -> ServiceStatus {
        ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: accept,
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::default(),
            process_id: None,
        }
    }

    fn run() -> windows_service::Result<()> {
        let state = init_shared().map_err(|_| windows_service::Error::Winapi(
            std::io::Error::new(std::io::ErrorKind::Other, "init failed"),
        ))?;
        let sd = build_security().map_err(|_| windows_service::Error::Winapi(
            std::io::Error::new(std::io::ErrorKind::Other, "acl failed"),
        ))?;

        let running = Arc::new(AtomicBool::new(true));
        let handler = {
            let running = running.clone();
            move |control| match control {
                ServiceControl::Stop | ServiceControl::Shutdown => {
                    running.store(false, Ordering::SeqCst);
                    wake_listener();
                    ServiceControlHandlerResult::NoError
                }
                ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
                _ => ServiceControlHandlerResult::NotImplemented,
            }
        };

        let handle = service_control_handler::register(SERVICE_NAME, handler)?;
        handle.set_service_status(status(ServiceState::Running, ServiceControlAccept::STOP))?;

        serve(state, running, sd);

        handle.set_service_status(status(ServiceState::Stopped, ServiceControlAccept::empty()))?;
        Ok(())
    }
}
