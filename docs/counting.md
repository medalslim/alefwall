# Counting data per app

Windows tells only administrators and some services how much each program sends. If the
[service](service.md) is there, it counts, and nothing asks for permission. Without it, a small helper,
`alefwall-counter.exe`, does this one thing, because the window never runs as administrator.

In a test of the helper with real traffic, 5 minutes long, it counted 159 MB of downloads
where Windows' own counters showed about 169 MB. Those also include the headers around the data,
which probably explains most of the gap. For uploads it counted 4 MB where the network card showed
9 MB. About 3 MB of the difference were probably the short replies that confirm a download: they
came to 2% of what was downloaded, and there is no data in them. The rest was probably headers and
the VPN's own wrapping. So the amounts are what apps sent, and a provider's meter shows more.

Windows can drop events when traffic is very heavy. The service and the helper ask each second how many were
dropped. If any were, the window says that amounts are too low, and the history marks that day.
That was tested with made-up numbers, not with very fast downloads.

## The helper

- It reads the sizes in Windows' own network events. Those also carry addresses, which it uses
  only to leave out traffic that stays on this PC, and never passes on. Contents are not in them.
- It writes one message each second into a pipe that the window made. It reads nothing from it,
  so nobody can tell it to do anything. The pipe closing is what stops it.
- It opens no connection, writes no file, starts no program, and gives up every right it does
  not need. `crates/counter/tests/only_counts.rs` checks the finished program for that.
- Both sides check that the other is the very process they expect. The pipe exists once, takes
  one client, is open only to this person and administrators, and not from other PCs.
- It ends when the window closes or crashes, and ends its counting session. One left over after
  the helper was ended by force is found by its exact name, `Alefwall data counter`, and ended
  the next time counting is turned on. Until then, or until Windows restarts, it stays: it has at
  most 2 MB of buffers, and nobody reads it. The window can't see it, because Windows shows these
  sessions only to administrators.
- If somebody else ends the session, the helper ends too, so that time is "not recorded" and
  never zero.

## Where it may start from

A program that is started as administrator must not lie where ordinary programs can swap it.
"Count data per app" therefore works only if the window and the helper lie in a folder under
Program Files that this person's programs can't write to (`crates/app/src/live/data.rs`). In any
other folder it can't be started from the window at all.

## With a VPN

What the VPN's own program sends holds what the other apps sent through it. It is left out, as
is what Windows itself sends while the VPN is on, so nothing is counted twice. Which program carries
the VPN is worked out from Windows' own lists. If that isn't certain, the window says that amounts
may be counted twice. Tested in real use with Mullvad only.

## Tests

`cargo test -p alefwall-counter --features trial --target-dir target/counter-trial`. With that
feature the helper has made-up numbers and no code to start a trace with, so tests never need
administrator rights.
