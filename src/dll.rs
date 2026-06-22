// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! FFI bindings to `AsusWinIO64.dll`.
//!
//! On x64 Windows there is a single calling convention, so `extern "C"` matches
//! the DLL's exports. Types mirror `AsusWinIO64.cs`: `SetFanPwmDuty` takes a
//! `short` (i16) and `Thermal_Read_Cpu_Temperature` returns a `ulong` (u64).

use libloading::{Library, Symbol};
use std::ffi::OsStr;

/// Loaded library plus resolved function pointers. The pointers stay valid for
/// as long as `_lib` is kept alive (the whole process lifetime here).
pub struct Dll {
    _lib: Library,
    pub initialize: unsafe extern "C" fn(),
    pub shutdown: unsafe extern "C" fn(),
    pub fan_counts: unsafe extern "C" fn() -> i32,
    pub set_fan_index: unsafe extern "C" fn(u8),
    pub fan_rpm: unsafe extern "C" fn() -> i32,
    pub set_test_mode: unsafe extern "C" fn(u8),
    pub set_pwm_duty: unsafe extern "C" fn(i16),
    pub cpu_temp: unsafe extern "C" fn() -> u64,
}

// The fields are raw function pointers into a library that lives for the whole
// process. Access is always serialized behind a Mutex by the caller.
unsafe impl Send for Dll {}

impl Dll {
    /// # Safety
    /// The DLL must export the documented symbols with the documented signatures.
    pub unsafe fn load(path: impl AsRef<OsStr>) -> Result<Self, libloading::Error> {
        let lib = Library::new(path)?;

        macro_rules! sym {
            ($name:literal, $t:ty) => {{
                let s: Symbol<$t> = lib.get($name)?;
                *s
            }};
        }

        let dll = Dll {
            initialize: sym!(b"InitializeWinIo\0", unsafe extern "C" fn()),
            shutdown: sym!(b"ShutdownWinIo\0", unsafe extern "C" fn()),
            fan_counts: sym!(b"HealthyTable_FanCounts\0", unsafe extern "C" fn() -> i32),
            set_fan_index: sym!(b"HealthyTable_SetFanIndex\0", unsafe extern "C" fn(u8)),
            fan_rpm: sym!(b"HealthyTable_FanRPM\0", unsafe extern "C" fn() -> i32),
            set_test_mode: sym!(b"HealthyTable_SetFanTestMode\0", unsafe extern "C" fn(u8)),
            set_pwm_duty: sym!(b"HealthyTable_SetFanPwmDuty\0", unsafe extern "C" fn(i16)),
            cpu_temp: sym!(b"Thermal_Read_Cpu_Temperature\0", unsafe extern "C" fn() -> u64),
            _lib: lib,
        };
        Ok(dll)
    }
}
