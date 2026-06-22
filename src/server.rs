// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! Accept loop, per-connection handler, and request dispatch.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use serde_json::{json, Value};

use crate::pipe::{LineReader, PipeStream, SecurityDescriptor};
use crate::protocol::{error, Request};
use crate::state::Shared;

/// Hard cap on a single request line (bytes).
const MAX_LINE: usize = 64 * 1024;

pub type SharedState = Arc<Mutex<Shared>>;

/// Lock the shared state, recovering from poisoning so one panicked handler
/// can't wedge the whole service.
fn lock(state: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn clamp_pct(pct: i32) -> i32 {
    pct.clamp(0, 100)
}

/// Mirror the C# truncation: `(byte)(percent / 100f * 255)`.
fn duty_from_pct(pct: i32) -> i16 {
    (pct as f32 / 100.0 * 255.0) as i16
}

/// `Some(error)` if `conn` may not perform an owner-only operation.
fn require_owner(s: &Shared, conn: u64) -> Option<Value> {
    if !s.initialized {
        Some(error("not_initialized", "driver not initialized"))
    } else if s.owner != Some(conn) {
        Some(error("not_owner", "another client owns the driver"))
    } else {
        None
    }
}

/// Run one request to completion under the global lock and return the response.
fn dispatch(state: &SharedState, conn: u64, req: Request) -> Value {
    let mut s = lock(state);
    match req {
        Request::Init => match s.init(conn) {
            Ok(fans) => json!({ "ok": true, "fans": fans }),
            Err(()) => error("busy", "another client owns the driver"),
        },

        Request::Shutdown => match require_owner(&s, conn) {
            Some(e) => e,
            None => {
                s.cleanup();
                json!({ "ok": true })
            }
        },

        Request::GetFanCount => {
            if !s.initialized {
                error("not_initialized", "driver not initialized")
            } else {
                json!({ "count": s.fan_count })
            }
        }

        Request::GetFanSpeed { index } => {
            if !s.initialized {
                error("not_initialized", "driver not initialized")
            } else if index as i32 >= s.fan_count {
                error("bad_request", "fan index out of range")
            } else {
                let rpm = unsafe {
                    (s.dll.set_fan_index)(index);
                    (s.dll.fan_rpm)()
                };
                json!({ "rpm": rpm })
            }
        }

        Request::SetFanSpeed { index, pct } => {
            if let Some(e) = require_owner(&s, conn) {
                e
            } else if index as i32 >= s.fan_count {
                error("bad_request", "fan index out of range")
            } else {
                apply_fan_speed(&s, index, clamp_pct(pct));
                json!({ "ok": true })
            }
        }

        Request::GetCpuTemp => {
            if !s.initialized {
                error("not_initialized", "driver not initialized")
            } else {
                let celsius = unsafe { (s.dll.cpu_temp)() };
                json!({ "celsius": celsius })
            }
        }
    }
}

/// Apply a clamped percent to a single fan. Caller holds the lock and has
/// validated ownership and the index.
fn apply_fan_speed(s: &Shared, index: u8, pct: i32) {
    unsafe {
        (s.dll.set_fan_index)(index);
        (s.dll.set_test_mode)(if pct > 0 { 1 } else { 0 });
        (s.dll.set_pwm_duty)(duty_from_pct(pct));
    }
}

/// Serve one connection until EOF or error, then run owner cleanup if needed.
fn handle_connection(pipe: PipeStream, conn: u64, state: SharedState) {
    let mut reader = LineReader::new(pipe, MAX_LINE);
    loop {
        let line = match reader.read_line() {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(_) => break,
        };
        if line.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Request>(&line) {
            Ok(req) => dispatch(&state, conn, req),
            Err(e) => error("bad_request", format!("invalid request: {e}")),
        };
        let mut out = serde_json::to_vec(&resp).unwrap_or_default();
        out.push(b'\n');
        if reader.pipe.write_all(&out).is_err() {
            break;
        }
    }

    // Dropped connection == implicit shutdown for the owner.
    let mut s = lock(&state);
    if s.owner == Some(conn) {
        s.cleanup();
    }
}

/// Accept connections until `running` is cleared. Returns after final cleanup.
pub fn serve(state: SharedState, running: Arc<AtomicBool>, sd: SecurityDescriptor) {
    let next_id = AtomicU64::new(1);

    while running.load(Ordering::SeqCst) {
        let pipe = match PipeStream::create(sd) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("failed to create pipe instance: {e}");
                thread::sleep(std::time::Duration::from_millis(500));
                continue;
            }
        };

        let connected = pipe.accept();

        // A stop request wakes us via a self-connect; bail before serving it.
        if !running.load(Ordering::SeqCst) {
            break;
        }
        if !connected {
            continue;
        }

        let conn = next_id.fetch_add(1, Ordering::Relaxed);
        let st = state.clone();
        thread::spawn(move || handle_connection(pipe, conn, st));
    }

    // Best-effort restore of ASUS auto-control on shutdown.
    lock(&state).cleanup();
}
