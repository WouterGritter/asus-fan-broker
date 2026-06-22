# asus-fan-broker

A small, installable Windows service that creates and listens on a named pipe,
and passes the commands it receives through to the ASUS fan driver
(`AsusWinIO64.dll`), responding accordingly.

The driver needs ring-0 / Administrator access (the WinIO kernel driver), which
ordinary userspace processes can't have. This service runs elevated (LocalSystem)
and brokers that access to userspace clients over a named pipe, so any client can
read fan/thermal telemetry and set fan speeds without being elevated itself.

## How it works

- **IPC:** named pipe `\\.\pipe\asus-fan-broker`, line-delimited JSON (one compact
  JSON object per line, `\n`-terminated), synchronous request/response.
- **Ownership:** exclusive single-owner. The first client to `init` owns the
  driver; others get `{"error":"busy"}`. Writes and `shutdown` are owner-only;
  reads work whenever the driver is initialized.
- **Crash safety:** a dropped owner connection is an implicit shutdown — fan test
  mode is cleared on every fan and the driver is shut down, so ASUS automatic fan
  control resumes.
- **Access control:** the pipe ACL grants LocalSystem and Administrators full
  control, and Interactive Users read+write (SDDL in `src/pipe.rs`).

### Operations

Each request is a JSON object with an `op` field:

| `op`             | fields           | response                  |
| ---------------- | ---------------- | ------------------------- |
| `init`           | —                | `{"ok":true,"fans":N}`    |
| `shutdown`       | —                | `{"ok":true}`             |
| `get_fan_count`  | —                | `{"count":N}`             |
| `get_fan_speed`  | `index`          | `{"rpm":N}`               |
| `set_fan_speed`  | `index`, `pct`   | `{"ok":true}`             |
| `get_cpu_temp`   | —                | `{"celsius":N}`           |

`pct` is clamped to `[0,100]`; the PWM duty is `floor(pct/100*255)`. `0` disables
test mode for that fan (returning it to automatic control). Errors come back as
`{"error":"<code>","message":"..."}`.

## Building

The service is Windows-only. With the Rust toolchain installed:

```
cargo build --release
```

Run it in the foreground for development (requires Administrator):

```
target\release\asus-fan-broker.exe --console
```

## Installing as a service

The `installer/` directory contains a WiX v4/v5 MSI that installs the binary and
`AsusWinIO64.dll` into `Program Files\asus-fan-broker`, registers the
`asus-fan-broker` LocalSystem service, and starts it. With the
[WiX toolset](https://wixtoolset.org/) installed (`dotnet tool install -g wix`):

```
pwsh installer\build-msi.ps1
```

This produces `installer\target\asus-fan-broker-<version>.msi`.

## Vendored DLL

`vendor/AsusWinIO64.dll` is redistributed here for convenience and is **not**
covered by this project's license — see `vendor/NOTICE.md`.
