# Security limits

- **It cannot block.** `crates/app/tests/only_watches.rs` fails if the window's program or code
  contains anything that could filter, trace or open other programs.
- **It does not see contents.** It sees which app is connected, to which address and port. It
  never opens encrypted traffic.
- **It can miss things.** Short connections can be missed, and an app can go online through
  another app, such as a browser or a Windows service.
- **A valid signature does not mean safe.** It says who signed a file. The check uses only what
  is on the PC, so a very recent revocation can be missed.
- **A port is a hint.** Any program can use any port.
- **Files of games and anti-cheat are never read**, and no process is opened.
- **The service can only watch.** It runs with few rights, and other programs can't give it orders. See
  [the service](service.md). Without it, counting data per app needs a helper with administrator
  rights, which can only count. See [counting](counting.md).
- **No data is collected.** History and settings stay on this PC. Only "Search the web" passes
  something on: a file name and its publisher, to Google in your own browser, after a click.

## How the reset decides what to remove

Every firewall rule Alefwall creates must carry Alefwall's provider key, from
`crates/core/src/lib.rs`. The reset removes objects with that key and no others,
all in one transaction. If a sublayer or the provider is still used by something
else, it is left in place and reported. Never change the keys once a version that
creates rules has been used.

It runs the copy under Program Files if there is one that works and that only administrators
can change. Otherwise it says so and uses the files beside it.

It stops a service only by its exact name: `Alefwall`, or one of its two earlier names. For the
earlier names, the service's program must also be in one of Alefwall's own folders, because
other programs have similar names.
