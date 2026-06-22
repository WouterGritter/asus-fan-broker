// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Wouter Gritter

//! Low-level named-pipe server primitives over the Win32 API.
//!
//! Synchronous, blocking I/O: one OS thread per connection keeps the per-message
//! read/write loop trivially correct. The listening pipe is created with an ACL
//! built from an SDDL string (see [`SDDL`]).

use std::io;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FlushFileBuffers, ReadFile, WriteFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
};

pub const PIPE_NAME: &str = r"\\.\pipe\asus-fan-broker";

/// Access control for the pipe:
///   SY (LocalSystem)      -> full control
///   BA (Administrators)   -> full control
///   IU (Interactive Users)-> read + write (0x12019b = FILE_GENERIC_READ|WRITE)
/// Interactive-only keeps the desktop session in control while excluding
/// service/network/remote logons.
pub const SDDL: &str = "D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x12019b;;;IU)";

const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
const PIPE_WAIT: u32 = 0x0000_0000;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
const BUF_SIZE: u32 = 64 * 1024;

const SDDL_REVISION_1: u32 = 1;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;

const ERROR_PIPE_CONNECTED: u32 = 535;
const ERROR_BROKEN_PIPE: u32 = 109;
const ERROR_NO_DATA: u32 = 232;

fn invalid_handle() -> HANDLE {
    -1isize as HANDLE
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A process-lifetime security descriptor parsed from [`SDDL`]. The backing
/// allocation is intentionally leaked (lives as long as the listener).
#[derive(Clone, Copy)]
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// The pointer is read-only after construction and only used to fill a
// SECURITY_ATTRIBUTES; sharing it across the accept loop is sound.
unsafe impl Send for SecurityDescriptor {}
unsafe impl Sync for SecurityDescriptor {}

impl SecurityDescriptor {
    pub fn from_sddl(sddl: &str) -> io::Result<Self> {
        let wsddl = wide(sddl);
        let mut psd: PSECURITY_DESCRIPTOR = null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wsddl.as_ptr(),
                SDDL_REVISION_1,
                &mut psd,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(SecurityDescriptor(psd))
    }
}

/// One end of a connected named-pipe instance.
pub struct PipeStream {
    handle: HANDLE,
}

// The handle is owned exclusively by the thread handling its connection.
unsafe impl Send for PipeStream {}

impl PipeStream {
    /// Create a new listening pipe instance with the given ACL.
    pub fn create(sd: SecurityDescriptor) -> io::Result<PipeStream> {
        let name = wide(PIPE_NAME);
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                BUF_SIZE,
                BUF_SIZE,
                0,
                &mut sa,
            )
        };
        if handle == invalid_handle() {
            return Err(io::Error::last_os_error());
        }
        Ok(PipeStream { handle })
    }

    /// Block until a client connects. `false` means the connect failed (the
    /// caller should drop this instance and create a fresh one).
    pub fn accept(&self) -> bool {
        let ok = unsafe { ConnectNamedPipe(self.handle, null_mut()) };
        ok != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED
    }

    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut read: u32 = 0;
        let ok = unsafe {
            ReadFile(
                self.handle,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
                null_mut(),
            )
        };
        if ok == 0 {
            let e = unsafe { GetLastError() };
            // A client closing its end surfaces as a broken pipe -> EOF.
            if e == ERROR_BROKEN_PIPE || e == ERROR_NO_DATA {
                return Ok(0);
            }
            return Err(io::Error::from_raw_os_error(e as i32));
        }
        Ok(read as usize)
    }

    pub fn write_all(&self, mut buf: &[u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let mut written: u32 = 0;
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr().cast(),
                    buf.len() as u32,
                    &mut written,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            buf = &buf[written as usize..];
        }
        Ok(())
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        unsafe {
            FlushFileBuffers(self.handle);
            DisconnectNamedPipe(self.handle);
            CloseHandle(self.handle);
        }
    }
}

/// Open and immediately close a client handle to our own pipe. Used to unblock a
/// thread parked in `accept()` so the accept loop can observe a stop request.
pub fn wake_listener() {
    let name = wide(PIPE_NAME);
    let h = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null_mut(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if h != invalid_handle() {
        unsafe { CloseHandle(h) };
    }
}

/// Buffered newline-delimited line reader over a [`PipeStream`].
pub struct LineReader {
    pub pipe: PipeStream,
    buf: Vec<u8>,
    max_line: usize,
}

impl LineReader {
    pub fn new(pipe: PipeStream, max_line: usize) -> Self {
        LineReader {
            pipe,
            buf: Vec::with_capacity(4096),
            max_line,
        }
    }

    /// Returns the next line (without the trailing `\n`/`\r`), or `None` at EOF.
    pub fn read_line(&mut self) -> io::Result<Option<String>> {
        loop {
            if let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=pos).collect();
                let text = String::from_utf8_lossy(&line[..line.len() - 1])
                    .trim_end_matches('\r')
                    .to_string();
                return Ok(Some(text));
            }
            if self.buf.len() > self.max_line {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "request line exceeds limit",
                ));
            }
            let mut tmp = [0u8; 4096];
            let n = self.pipe.read(&mut tmp)?;
            if n == 0 {
                if self.buf.is_empty() {
                    return Ok(None);
                }
                // Trailing data without a newline: treat as the final line.
                let text = String::from_utf8_lossy(&self.buf).trim().to_string();
                self.buf.clear();
                return Ok(if text.is_empty() { None } else { Some(text) });
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }
}
