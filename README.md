# Alefwall

Alefwall is a personal firewall app for Windows 11, written in Rust. It shows which apps use the
internet, how much they send and receive, and what they are probably doing, in plain words. It can also
block the apps you choose.

**This is version 0.17.0. Blocking is off until you turn it on. It works beside Windows Firewall and doesn't
replace it, so keep Windows Firewall on.** [What was checked in real use](docs/guard.md#checked-in-real-use), and what
has automatic tests only.

## What it does

- Shows which apps are online, with their icon, publisher and signature.
- Blocks the apps you choose, for old and new addresses and every kind of connection. Unblocking and
  pausing need a yes to Windows. An emergency reset takes everything away again. [What it can't stop](docs/guard.md).
- Has a privacy shield that blocks what Windows uses to send diagnostic data. It is off until you turn it on.
- Counts how much each app sends and receives, also while the window is closed.
- Lists every connection, if you want to see it all: app, company and country, address, port, amount and state.
- Can stop other devices from connecting to an app, by turning off that app's own rules in Windows Firewall, and
  turn exactly those on again. Windows asks each time.
- Shows which ports are open, what they are normally used for, and whether the rules of Windows Firewall let
  other devices connect to them.
- Saves a report you can read, and a table for a spreadsheet, in a folder you choose.
- Sorts apps into everyday groups, such as games or browsing, and says what an app is probably doing.
- Names the company that runs the network an app connects to, from a table inside the program.
- Shows how much came and went in each hour, day or month, and which apps it was.
- "My data" shows how much went to which company's network in the last 7 days, and which apps sent it. It
  can't see what was in it.
- Points out what is worth a look: new apps without a signature, apps that send much more than usual, and apps
  that skip the VPN only because another app opened them.
- Searches the web for an app you don't know, in your own browser and only when you click.
- Keeps a history: 8 days in detail, and daily totals for 3 months, or for a year if you choose.
  [What is saved](docs/how-it-works.md#what-is-saved) lists all of it, and Settings has a button to delete it. After an update from 0.9.3 or
  earlier, a copy of the old history stays for a week.
- Shows whether a VPN is on and which apps go around it, and leaves out the VPN's own copy of the traffic.
  It was tested with Mullvad.
- Knows your own network by the way the traffic goes, also with several networks behind your router.
- Lets one app skip the VPN, after a click and a question. This works with Mullvad only. With another VPN,
  use its own app.

Alefwall makes no internet connections of its own, and your history stays on your PC. "Search the web"
opens Google in your browser, and Google then sees the program's file name, and its publisher if the
signature is valid. Addresses are kept in memory only. They are written down only if you save a report
yourself.

"Skip the VPN for this app" asks Mullvad's own program to add the app to its split tunneling list. The app's
servers then see your real IP address. All your other apps stay as they are in your VPN. Alefwall takes back
only what it added itself: from the app's row, for all of them in Settings, or when you remove Alefwall.

## Install

You need Windows 11, [Rust](https://rustup.rs) (tested with 1.101), and the Microsoft C++
Build Tools with a Windows SDK.

1. Run `build.cmd`. It builds the programs into `dist`.
2. Run `Add-Alefwall.cmd`. Windows asks for permission once, for "Windows Command
   Processor". The programs go to `C:\Program Files\Alefwall`, two small services start, and an icon
   appears near the clock.
3. Click the icon to open Alefwall.

After that, counting data needs no more permission questions. The services and the icon start with
Windows. The icon's menu can turn off its own start; the services go on without it.

To only have a look, start `dist\alefwall.exe` after building. It shows your apps and their
connections, and installs nothing. `dist\alefwall.exe --sample` shows made-up data.

## Remove

Run `Remove-Alefwall.cmd`. It asks whether to delete the history, settings and blocked apps too. If Alefwall
let apps skip your VPN, or stopped other devices from connecting to an app, it names them and offers to undo that. Windows asks for permission
once. Then the services, the icon, the programs and every block are gone. [More about both](docs/program-files.md).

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
| `crates/guard` | The [guard](docs/guard.md), the service that blocks. |
| `crates/rules`, `crates/engine`, `crates/wfp` | Which apps are blocked, and how that is told to Windows' own filtering. |
| `crates/tray` | The icon near the clock. |
| `crates/watch` | Reading connections and keeping the history, for the window and the service. |
| `crates/core` | Shared parts: signatures, history, ports, fixed names. |
| `crates/counter` | A small helper that counts data when the service isn't installed. |
| `crates/recovery` | The emergency reset. |
| `Reset-Alefwall.cmd` | Runs the emergency reset. It stops the services and removes only firewall rules with Alefwall's own mark. |
| `docs` | [How it works](docs/how-it-works.md), [service](docs/service.md), [guard](docs/guard.md), [counting](docs/counting.md), [security limits](docs/security.md), [testing](docs/testing.md), [data sources](docs/data-sources.md). |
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
