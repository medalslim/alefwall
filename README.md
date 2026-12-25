# Alefwall

Alefwall is a personal firewall for Windows 11, written in Rust. It is at an early stage.
**This version only watches. It cannot block anything yet**, so keep Windows Firewall on.

## What it does now

- Shows which apps are online, with their icon, publisher and signature.
- Shows how many connections each app has, and what their ports are normally used for.
- Shows how fast the whole PC sends and receives.
- Sorts apps into everyday groups, such as games or browsing, and says in plain words what an
  app is probably doing.
- Names the company that runs the network an app connects to, from a table inside the program.
- Keeps a history of when each app was online: 8 days in detail, and daily totals for up to a
  year. It stays on your PC, takes 3 MB at most and can be deleted in Settings.
- Can work alongside a VPN without counting its traffic twice. Only one VPN is recognised so far;
  see [counting](docs/counting.md).

It needs no administrator rights for this, installs nothing and makes no internet connections.

## What it can't do yet

- Block or allow apps.
- Count data for each app without some setting up. **This is early.** It worked in its first
  5-minute test with real traffic, but amounts may be too low when traffic is very heavy, and
  uploads need a closer check. It needs a small helper with administrator rights, which can only be
  started from a protected folder under Program Files. See [docs/counting.md](docs/counting.md).
- Say when an app sends more than usual. This is built, but it needs that counting.
- Name the sites that apps connect to.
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
| `crates/counter` | The small helper that counts data for each app. Early. |
| `crates/recovery` | The emergency reset, for later versions that can block. |
| `Add-Alefwall.cmd`, `Remove-Alefwall.cmd` | Put the programs in a protected folder, or [take them away](docs/program-files.md). |
| `Reset-Alefwall.cmd` | Runs the emergency reset. It removes only Alefwall's own firewall rules. |
| `docs` | [How it works](docs/how-it-works.md), [security limits](docs/security.md), [testing](docs/testing.md), [counting](docs/counting.md), [data sources](docs/data-sources.md). |
| `tools` | Scripts for measuring, screenshots and the icon. |
| `assets` | The logo. |

## Licence

Copyright (C) 2026 medalslim

Alefwall is free software under the [GNU General Public License, version 3 only](LICENSE).
It comes with no warranty. The libraries it uses keep their own licences.

The company table is made from [IPtoASN](https://iptoasn.com) data, public domain under the
[PDDL 1.0](https://opendatacommons.org/licenses/pddl/1-0/). Port names were checked against the
[IANA port list](https://www.iana.org/assignments/service-names-port-numbers), public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). See
[data sources](docs/data-sources.md).
