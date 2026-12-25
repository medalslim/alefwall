# Alefwall

Alefwall is a personal firewall for Windows 11, written in Rust. It is at an early stage.
**This version only watches. It cannot block anything yet**, so keep Windows Firewall on.

## What it does now

- Shows which apps are online, with their icon, publisher and signature.
- Shows how many connections each app has, and what their ports are normally used for.
- Shows how fast the whole PC sends and receives.
- Keeps a short history of when each app was online. It stays on your PC, takes 1 MB at
  most and can be deleted in Settings.
- Works alongside VPNs: traffic through a VPN is not counted twice.

It needs no administrator rights, installs nothing and makes no internet connections.

## What it can't do yet

- Block or allow apps.
- Count data for each app.
- Name the sites or companies that apps connect to.
- Catch every connection: one that lasts less than a second can be missed.

## Build

You need Windows 11, [Rust](https://rustup.rs) (tested with 1.101), and the Microsoft C++
Build Tools with a Windows SDK.

```
build.cmd
```

This makes `dist\alefwall.exe`. Start it with `--sample` to see made-up data instead.

## Test

```
test.cmd
```

[docs/testing.md](docs/testing.md) describes the longer checks of speed and memory.

## Files

| Path | What it is |
| --- | --- |
| `crates/app` | The window, and the code that looks at this PC. |
| `crates/core` | Shared parts: signatures, history, ports, fixed names. |
| `crates/recovery` | The emergency reset, for later versions that can block. |
| `Reset-Alefwall.cmd` | Runs the emergency reset. It removes only Alefwall's own firewall rules. |
| `docs` | [How it works](docs/how-it-works.md), [security limits](docs/security.md), [testing](docs/testing.md). |
| `tools` | Scripts for measuring, screenshots and the icon. |
| `assets` | The logo. |

## Licence

Copyright (C) 2026 medalslim

Alefwall is free software under the [GNU General Public License, version 3 only](LICENSE).
It comes with no warranty. The libraries it uses keep their own licences.
