// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! Shared driver state guarded by a single mutex.
//!
//! Ownership model: exclusive single-owner. `init` takes ownership (keyed by
//! connection id); writes and `shutdown` are owner-only; reads work whenever the
//! driver is initialized by anyone. A dropped owner connection runs `cleanup`.

use crate::dll::Dll;

pub struct Shared {
    pub dll: Dll,
    pub initialized: bool,
    /// Connection id of the exclusive owner, when initialized.
    pub owner: Option<u64>,
    pub fan_count: i32,
}

impl Shared {
    pub fn new(dll: Dll) -> Self {
        Shared {
            dll,
            initialized: false,
            owner: None,
            fan_count: 0,
        }
    }

    /// Acquire the driver for `conn`. Returns the fan count on success.
    /// Idempotent for the current owner; `Err` if another client owns it.
    pub fn init(&mut self, conn: u64) -> Result<i32, ()> {
        if self.initialized {
            return if self.owner == Some(conn) {
                Ok(self.fan_count)
            } else {
                Err(())
            };
        }
        unsafe { (self.dll.initialize)() };
        self.fan_count = unsafe { (self.dll.fan_counts)() };
        self.initialized = true;
        self.owner = Some(conn);
        Ok(self.fan_count)
    }

    /// Full cleanup: turn fan test mode off on every fan (so the ASUS driver
    /// resumes automatic control), shut the driver down, and release ownership.
    /// Safe to call when not initialized.
    pub fn cleanup(&mut self) {
        if !self.initialized {
            return;
        }
        for i in 0..self.fan_count.max(0) {
            unsafe {
                (self.dll.set_fan_index)(i as u8);
                (self.dll.set_test_mode)(0);
            }
        }
        unsafe { (self.dll.shutdown)() };
        self.initialized = false;
        self.owner = None;
        self.fan_count = 0;
    }
}
