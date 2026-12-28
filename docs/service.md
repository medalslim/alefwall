# The service and the icon near the clock

`alefwall-service.exe` watches connections and counts data all the time, also when the window is
closed. It only watches. Blocking is the work of [the guard](guard.md), a service of its own. This one has no code
to block, filter or change anything on the network, and there is no question that could ask it to. `crates/service/tests/only_watches.rs` checks that.

Its automatic tests run in practice folders with made-up events. What was checked in real use is at the
end.

## Rights

- It runs as `LocalService`, Windows' account for services with few rights. That account is no
  administrator, has no password, and is nobody on the network. Windows allows it to read its
  network events, which an ordinary program may not.
- Of the privileges that account has, it keeps only "pass through folders". It also can't start
  programs or load libraries that are not Microsoft's.
- Other services use the same account. So Windows also gives it an identity of its own, and only that
  identity may write in its folder.
- It depends on no other service, and changes none.

## What it reads

- Windows' events about its own network traffic: sizes, and connections that are opened or let in,
  over IPv4 and IPv6. No names of sites, no contents, no games or other programs.
- Windows' lists of connections, every 10 seconds, in case an event was dropped. Every 2 seconds if
  there are no events. When events were dropped, the window says so and the history marks that day.
- Addresses find the company, and are never written down. While the List view is open, the service also
  hands them to that person's own window. They are kept in memory only, at most 10,000 connections at a
  time, and go when the service stops.

It changes no setting for auditing or filtering. Its event session is called `Alefwall watcher`.

## Start and crashes

It starts with Windows. After a crash, Windows starts it again after 5 seconds, then 30 seconds, then
5 minutes, and then not again before a day without a crash. A crash costs about a minute of history.

## Who sees what

Histories are in `%ProgramData%\Alefwall\people`, one folder for each person. A person can read their
own, and no one else's. Only the service and administrators can write there. People who have never
opened Alefwall are not recorded. What Windows itself does shows for everybody.

A history from before the service is copied over once. The window then reads the copy and checks that
all of it is there. The original stays, until "Delete history" removes both.

## How the programs talk

Over a pipe on this PC, one short question and one answer each. Not from other PCs, and not from
people who aren't signed in here. Both sides look which program is at the other end: it must be the
exact file in the protected folder, with the hash in `sha256.txt`. The window also asks Windows which
process the service is. Messages have a fixed largest size, and whoever asks too often is sent away.

The questions are: how are you, what is new, save, how long to keep the history, this is normal, delete
my history, take over my earlier history, and which connections are there. The icon may only ask the
first one.

## The icon

`alefwall-tray.exe` shows what the service said last, never a guess. Grey means that Alefwall is off: it
shows activity and blocks nothing. Green means that it blocks the apps you chose, and amber that it is
paused. Red means that something is wrong, and pointing at it says what. A
click opens the window, and so does its menu. While Alefwall blocks, the menu can pause it or turn it off.
While it's off, it can turn it on or hide the icon. The service goes on without the icon. Settings has the switches for the icon and for starting it with Windows.

## Checked in real use

On one PC with Windows 11: the install, the start as `LocalService`, and counting from
Windows' real events. The amounts were a little below those of the network card, which also counts the
headers around the data.

These have automatic tests only: IPv6 traffic, copying an earlier history, two people signed in, and
starting again after a crash.
