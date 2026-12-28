# Security limits

- **Only the guard can block.** It is a service of its own, and [its page](guard.md) says what it can't
  stop. Nothing is blocked while it is off, paused or stopped. If it can't read its rules, nothing is
  blocked either, and the window and the icon say so.
- **The window itself has no way to block.** `crates/app/tests/only_watches.rs` fails if its program or code
  contains anything that could filter or trace other programs. One file may ask Windows about a
  running program, with one permission. See
  [below](#what-alefwall-asks-about-running-programs).
- **It does not see contents.** It sees which app is connected, to which address and port. It
  never opens encrypted traffic.
- **It can miss things.** Short connections can be missed, and an app can go online through
  another app, such as a browser or a Windows service.
- **"Verified" does not mean safe.** It means that Windows finds the file's signature valid and
  that the signer is on Alefwall's list. It doesn't prove that the file is unchanged. The check uses only what is on the PC, so a very
  recent revocation can be missed.
- **A port is a hint.** Any program can use any port.
- **Files in known game and anti-cheat folders are never read**, and those programs are never asked
  about.
- **The watching service can only watch.** It runs with few rights, and other programs can't give it orders. See
  [the service](service.md). Without it, counting data per app needs a helper with administrator
  rights, which can only count. See [counting](counting.md).
- **A list of makers gives no rights.** It decides what "Verified" and "Hide verified" show, and nothing
  about blocking. Signed tools that can run commands stay in the list, with a note.
- **No data is collected.** History and settings stay on this PC, and
  [this is all that is saved](how-it-works.md#what-is-saved). Only "Search the web" passes
  something on: a file name and its publisher, to Google in your own browser, after a click.

## What Alefwall asks about running programs

Before the window shows "Verified", it makes sure that the file it checked belongs to the program that
is running.

- **Which programs**: only those whose signer is on Alefwall's list, and only if someone other than an
  administrator could have changed the file. Programs in known game and anti-cheat folders, and a
  program that fills the screen, are left out. A game outside the known folders could be asked about.
- **How**: with the Windows permission "query information" (`PROCESS_QUERY_INFORMATION`) and no
  other. No memory is read and nothing in the program is changed. Once an answer is there, Alefwall
  doesn't ask again while the program runs.
- **Who**: only the window, which has no administrator rights. The service never does this.
- **In doubt**: any unexpected answer gives "Not checked", with the reason.

"Show certificate" opens Windows' own certificate window, in a separate small process. Alefwall tells
it to use only what is already on the PC, and no connection was seen in our tests.

## What "Skip the VPN" does

It changes a setting of the VPN, and only through the VPN's own tool. This works with Mullvad only.

- **Only after a click and a question** in the window. The services have no part in it, and no other program
  can ask Alefwall to let an app skip the VPN.
- **What it does**: it adds the app to Mullvad's split tunneling list, and turns split tunneling on if it was
  off. The question says so, and also that the app's servers will see your real IP address.
- **Which tool**: only the one in Mullvad's own folder with a valid signature of its maker. It is started
  directly, with the path of the app as one argument.
- **Afterwards** the list is read again. If the change isn't in it, the window says so.
- **Taking it back**: Alefwall writes down what it added and never removes anything else. If an app is on the
  list and Alefwall is removed, the script names it and offers to take it off first. If that isn't possible,
  it says that the app stays on the list.
- **Not for** Windows' own programs, apps from the Microsoft Store, the VPN itself or Alefwall. Programs that
  the app opens may skip the VPN too.

## What "Stop other devices connecting" does

It turns off rules of Windows Firewall that let other devices in to one app, and "Allow again" turns the same
ones on again. It never makes a rule, and never turns on one that it didn't turn off. Windows asks each time.
[The guard's page](guard.md#other-devices-and-an-app) says which rules count.

## How the reset decides what to remove

Every firewall rule Alefwall creates must carry Alefwall's provider key, from
`crates/core/src/lib.rs`. The reset removes objects with that key and no others,
all in one transaction. If a sublayer or the provider is still used by something
else, it is left in place and reported. Never change the keys once a version that
creates rules has been used.

It runs the copy under Program Files if there is one that works and that only administrators
can change. Otherwise it says so and uses the files beside it.

It stops a service only by its exact name: `Alefwall`, `AlefwallGuard`, or one of two earlier names. For the
earlier names, the service's program must also be in one of Alefwall's own folders, because
other programs have similar names.
