# Alefwall

Alefwall is a personal firewall app for Windows 11, written in Rust. It shows which apps use the
internet, how much they send and receive, and what they are probably doing, in plain words.

**Version 0.9.4 watches and doesn't block, so keep Windows Firewall on.**

## What it does

- Shows which apps are online, with their icon, publisher and signature.
- Counts how much each app sends and receives, also while the window is closed.
- Lists every connection, if you want to see it all: app, company and country, address, port, amount and state.
- Shows which ports are open, what they are normally used for, and whether the rules of Windows Firewall let
  other devices connect to them. It only reads those rules.
- Saves a report you can read, and a table for a spreadsheet, in a folder you choose.
- Sorts apps into everyday groups, such as games or browsing, and says what an app is probably doing.
- Names the company that runs the network an app connects to, from a table inside the program.
- Shows how much came and went in each hour, day or month, and which apps it was.
- Points out what is worth a look: new apps without a signature, and apps that send much more than usual.
- Searches the web for an app you don't know, in your own browser and only when you click.
- Keeps a history: 8 days in detail, with amounts for each hour, and daily totals for up to a year. It takes
  5 MB at most for each person, and Settings has a button to delete it. After an update from 0.9.3 or
  earlier, a copy of the old history stays for a week.
- Shows whether a VPN is on and which apps go around it, and leaves out the VPN's own copy of the traffic.
  It was tested with Mullvad.

Alefwall makes no internet connections of its own, and your history stays on your PC. "Search the web"
opens Google in your browser, and Google then sees the program's file name, and its publisher if the
signature is valid. Addresses are kept in memory only. They are written down only if you save a report
yourself.

## Install

You need Windows 11, [Rust](https://rustup.rs) (tested with 1.101), and the Microsoft C++
Build Tools with a Windows SDK.

1. Run `build.cmd`. It builds the programs into `dist`.
2. Run `Add-Alefwall.cmd`. Windows asks for permission once, for "Windows PowerShell". The programs go
   to `C:\Program Files\Alefwall`, a small service starts, and an icon appears near the clock.
3. Click the icon to open Alefwall.

After that, counting data needs no more permission questions. The service and the icon start with
Windows. The icon's menu can turn off its own start; the service keeps watching without it.

To only have a look, start `dist\alefwall.exe` after building. It shows connections and the speed of the
whole PC, and installs nothing. `dist\alefwall.exe --sample` shows made-up data.

## Remove

Run `Remove-Alefwall.cmd`. It asks whether to delete the history too, and Windows asks for permission
once. It takes away the service, the icon and the programs. [More about both](docs/program-files.md).

## Good to know

- It doesn't show the names of the sites that apps connect to, or what they send.
- Amounts can be too low when traffic is very heavy. The window says so when Windows reports that some
  was missed.
- Not every VPN can be told for certain. Then the window says that amounts may be counted twice.
- A VPN in a browser extension or in your router can't be seen from here.
- A valid signature says who made a program, not that it is safe.

[Security limits](docs/security.md) has the details.

## Test

`test.cmd` runs the automatic tests. [Testing](docs/testing.md) describes the longer checks of speed and
memory.

## Files

| Path | What it is |
| --- | --- |
| `crates/app` | The window. |
| `crates/service` | The [service](docs/service.md) that watches and counts. |
| `crates/tray` | The icon near the clock. |
| `crates/watch` | Reading connections and keeping the history, for the window and the service. |
| `crates/core` | Shared parts: signatures, history, ports, fixed names. |
| `crates/counter` | A small helper that counts data when the service isn't installed. |
| `crates/recovery` | The emergency reset. |
| `Reset-Alefwall.cmd` | Runs the emergency reset. It stops the service and removes only firewall rules with Alefwall's own mark. |
| `docs` | [How it works](docs/how-it-works.md), [service](docs/service.md), [counting](docs/counting.md), [security limits](docs/security.md), [testing](docs/testing.md), [data sources](docs/data-sources.md). |
| `tools` | Scripts for installing, measuring, screenshots and the icon. |
| `assets` | The logo. |

## Licence

Copyright (C) 2026 medalslim

Alefwall is free software under the [GNU General Public License, version 3 only](LICENSE).
It comes with no warranty. The libraries it uses keep their own licences.

The company table is made from [IPtoASN](https://iptoasn.com) data, public domain under the
[PDDL 1.0](https://opendatacommons.org/licenses/pddl/1-0/). Port names were checked against the
[IANA port list](https://www.iana.org/assignments/service-names-port-numbers), public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/). A few audio ports come from other pages. See
[data sources](docs/data-sources.md).
