// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! Wire protocol: one compact JSON object per line (`\n`-terminated).
//!
//! Requests are an internally-tagged enum on the `op` field. Responses are built
//! ad hoc as JSON in `server::dispatch`. Unknown fields are ignored and unknown
//! ops fail to deserialize, yielding a `bad_request` error.

use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Acquire exclusive ownership and initialize the driver. -> {"ok":true,"fans":N}
    Init,
    /// Owner-only. Restore ASUS auto-control and release. -> {"ok":true}
    Shutdown,
    /// -> {"count":N}
    GetFanCount,
    /// -> {"rpm":N}
    GetFanSpeed { index: u8 },
    /// Owner-only. pct clamped to [0,100]; 0 disables test mode. -> {"ok":true}
    SetFanSpeed { index: u8, pct: i32 },
    /// -> {"celsius":N}
    GetCpuTemp,
}

/// Build a `{"error":...,"message":...}` response.
pub fn error(code: &str, message: impl Into<String>) -> Value {
    json!({ "error": code, "message": message.into() })
}
