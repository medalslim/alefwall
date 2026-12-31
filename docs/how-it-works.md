# How Alefwall works

## Where the real data comes from

With the [service](service.md), connections, amounts and history come from it. The window reads the rest
itself, and everything if there is no service, in `crates/app/src/live.rs`, `crates/app/src/live/` and
`crates/watch`. It has no administrator rights and only asks questions.

- **Connections** (`net.rs`): once a second, every 10 seconds when the window is out of sight,
  from Windows' own lists of TCP connections and open UDP ports. Shorter connections can be
  missed. UDP lists say that a port is open, not that it is used, so those apps "may be online".
- **Whole PC**: from the counters of real network cards. The tunnel of a VPN is left out, so
  its traffic is not counted twice.
- **Programs**: paths come from Windows' own list, so no program is opened for that. All copies of
  `svchost.exe` are one row, "Windows services".
- **Names, icons and signatures** (`files.rs` and `icons.rs`): from the files on disk, with no
  lookups online. A second copy of the program without a window (`--read-files`, `--read-icons`)
  reads them and ends, so a broken file can't harm the window. When another file takes a file's
  place, it is read again. Files in known game and anti-cheat folders are never read. What an unsigned file says
  about itself is only shown as "The file says", because it can be untrue.
- **VPN** (`vpn.rs` in `crates/watch`): from Windows' own list of network cards and routes, so it
  works the same for every VPN. Windows says when a card or route changes. "VPN is off" shows only
  if a VPN was on before. If it isn't clear, it says "Can't tell". Mullvad's own tool gets two
  read-only questions (`mullvad.rs`), for a more exact answer. Tested in real use with Mullvad only;
  the others with made-up lists of cards. A VPN in a browser extension or in the router can't be
  seen from here, and another VPN's kill switch can't be recognised. A program counts as the VPN's
  own only if that is certain. If it isn't, nothing is left out and the window says that amounts may
  be counted twice. Of the VPN's own traffic only what goes to its server is left out.
- **Your network** (`Home` in `vpn.rs`): an address is only at home if it is private and the connection
  leaves through a normal card, not through a tunnel. So several networks behind one router all count
  without typing in addresses, and a new address needs nothing. A private address at the far end of a VPN is
  "Inside your VPN". When neither is certain, the window says "Can't tell".
- **Opened by an app that skips the VPN** (`openers.rs`): a VPN that leaves a program out also leaves out
  what that program opens. The window says so if the other one still runs and started first, is on the VPN's
  list, and this one was seen outside the VPN. Windows' own programs and an app's own helpers get no note.
- **Rules of Windows Firewall** (`rules.rs`): only read, never changed, and only while the Ports page
  is open. A copy without a window (`--read-rules`) reads them from the registry and ends, and does so
  again when a rule or the network changes. If they can't be read, or a company decides them, the page
  says that it isn't known who may connect.
- **Search the web** (`search.rs`): only after a click. It opens the person's own browser at Google
  with the program's file name, and with the publisher if the signature is valid. Never the folder, an
  address or the name of the Windows account. The first time it says so and asks. Alefwall connects to
  nothing itself, and only remembers that it asked.
- **Companies** (`companies.rs` in `crates/core`): who runs the network at the other end, from a
  table inside the program. That is not always the service itself.
- **Groups and explanations** (`groups.rs`, `explain.rs` and `usual.rs` in `crates/core`): simple
  rules on this PC. They say "probably" when guessing and "purpose unknown" when unsure.
- **Not known**: names of sites, and, without the service or the helper, amounts for each app. The
  window says so.
- **History** (`diary.rs` and `years.rs` in `crates/core`): see [what is saved](#what-is-saved). At most
  200 new apps a day get their own row; the rest share one, "Many other programs", and still count. The
  window says so. When the file is full, programs with the shortest history share that row first. Each
  program file has its own row, and a Store app one for all its versions. The window joins the versions of
  another app only if each file has a valid signature from the same publisher. Days when nothing watched are
  "not recorded", not zero. Up to 0.9.3 different apps could share a row. Those amounts can't be taken apart,
  so the details say that they may include other apps.

`crates/app/tests/only_watches.rs` fails if the program or its code contains anything that could
filter or trace other programs. [One file](security.md#what-alefwall-asks-about-running-programs) may
ask Windows about a running program. The one thing that can ask for administrator rights is the
helper for [counting data](counting.md), and only when a person turns that on.

## What the window shows

Start the app with `--sample` for made-up data, or `--sample-conflicts` to also see the
conflict card.

- **Tubes** (`crates/app/src/glass.rs`, `crates/app/src/traffic.rs`). Each app has two lanes. The
  top one is download and runs left, to your PC. The bottom one is upload and runs right, to the
  internet. More data flows faster and is brighter. A blocked tube is split with a red rim,
  and a try lights the rim.
- **Movement** (`crates/app/src/motion.rs`, `crates/app/src/lanes.rs`). Each lane flows
  at its own speed, by parts of a pixel, and changes speed smoothly. The speed follows the amount
  on a scale that levels off, so it isn't an exact measure. The lights are copied straight to the
  window, so moving them doesn't draw the rest again. Minimised, covered or in another view,
  nothing moves; one short check a second remains (`crates/app/src/visible.rs`). If the PC can't keep
  up, or Windows' "Animation effects" is off, all lanes become still bars that show the amount.
- **Data** (`crates/app/src/feed.rs`) comes in on its own thread. The window picks up what is ready
  and never waits for it.
- **Long lists.** Only the rows in view exist and are drawn, and only their icons are read.
- **Activity page.** On top, bars of what came and went in the last 24 hours, week, month or year, in two
  greys on one scale: down above the line, up below it. Pointing at one says its hour and amounts. A click
  lists the apps of that time, the most data first, and says which way it went: through the VPN, around it,
  without one, at home, or through a private network. Below, "Worth a look" says in a sentence why, for at
  most five at once. Then come the apps that are active, those that are blocked, those that are online but
  quiet, and one line that opens the others of the last 24 hours. An app goes to a calmer heading only after
  10 seconds. Rows change places at most every 5 seconds and never under the pointer. The order can also be
  by name or by groups. "Show" can pick the blocked or hidden apps, or list every connection. An app that is
  worth a look or that nobody can vouch for is never green.
- **Last hour** (`strip.rs`). A strip in the details: light where the app was online, red where it was
  blocked. An app that only tries to send, without an answer, doesn't count as online. Only the open window
  remembers when an app was blocked, and none of that is saved. What isn't known is empty.
- **Worth a look** (`notes.rs`). An app without a valid signature that is new, or one that sent much more
  than usual. A note goes after eight days or with "This is fine", which holds for that exact file and
  never makes it count as verified. And an app that skips the VPN only because another one opened it, until
  it is closed. There "This is fine" holds for these two apps.
- **How often** (`often.rs` in `crates/core`). The details say "Goes online about every 12 hours." if an app
  did so at least 4 times in the last 8 days, after about the same time. It comes from the minutes in the history,
  and nothing more is saved for it. Only times when the PC was awake count.
- **Glass.** The panels are pictures drawn once by our own code, not Windows' own blur. The
  background is kept at half detail to save memory; its edges stay sharp.
- **Colours.** Only for meaning, always with a word. Green goes through the VPN, blue around it,
  amber is worth a look, red is blocked. White means that no VPN is in use, and dim grey that it
  can't be told. If two hold, red comes first, then amber, and the words still say the rest. The bars on
  top have no colours, only two greys. Switches and main buttons are
  white. Small blue words are a little lighter than the blue in the tubes, to be readable. A test keeps text at 4.5 to 1 or more against the brightest glass under it.
- **Switches** block or allow an app. In the sample data nothing is really blocked. With the guard, blocking
  is one click and allowing needs a yes to Windows. See [the guard](guard.md).
- **My data** (`my_data.rs`). A ring and a list: sent or received, by company or by app, in 7 days or today.
  The service adds this up. The company is the one that runs the network, which may not be the one behind
  the app. A click on a company shows its apps, and one on an app opens a menu. What stayed in the home
  network, and what couldn't be matched to a company, stand below in a line of their own.
- **Skip the VPN for this app** (`skip.rs`). See [security](security.md#what-skip-the-vpn-does). A row says
  "Around the VPN" only when its connections really leave outside the tunnel.
- **Hide verified** (`verified`, `signature` and `publishers.txt` in `crates/core`). An app is
  verified when Windows finds its signature valid **and** the exact publisher name is on our
  short list. That doesn't mean that the file is safe or unchanged. A click on "Program and signature" in an app's
  details shows who signed it, who confirmed that, and when. The check stays on this PC: nothing is looked up online, and revocation uses
  only what Windows already has. So a very recent revocation can be missed. Blocked, new,
  unsigned and unknown apps always stay in the list. This changes the list only. **It must
  never be used to allow anything.**
- **Conflicts** (`conflicts`). One card at a time, most serious first, at most two choices. One
  that was set aside stays quiet until it goes away and happens again.
- **Sending more than usual** (`usual`). A note under "Worth a look" and in the details, never a pop-up.
  A day is compared with the app's own days that were counted for about as long, at least 7 of the
  last 60. It takes over 200 MB, four times a normal day and three times the busiest one, and it
  must not be a download. It says how much, and what often does that, never what it means.
  "This is normal" raises the bar. `crates/core/tests/uploads.rs` tries it on made-up weeks.
- **Ports** (`ports`). Usual use in plain words. A program can use any port, so it is a hint.
- **Who may connect** (`inbound`). Compares an open port with the rules of Windows Firewall: program,
  service, port, TCP or UDP, kind of network and address. A rule that blocks wins. If a rule has something
  in it that isn't understood, the answer is "not known", never a guess.

- **Icons.** The program's own, or one plain window for programs that have none or whose files
  are never read.

- **List.** One row for each connection. The service keeps them in memory, 10,000 at most, and hands them
  only to the person's own window. Without it the window reads Windows' list of TCP connections itself.
  Rows that ended stay for a while, dimmed. While the pointer is over the list, rows don't move. What
  can't be named says why.
- **Ports page** (`crates/app/src/live/doors.rs`). Windows' lists of waiting TCP ports and open UDP ports,
  read only while the page is open. The rules of Windows Firewall decide whether an app stands under
  "Other devices may connect", "Kept in by Windows Firewall" or "Only this PC". Nothing is tested, and a VPN
  or another firewall may still stop a connection. The one warning is for an app without a signature that
  other devices may connect to. "I know this app" quiets it until its file changes or it opens a new port.
- **Save report**, in Settings (`crates/app/src/report.rs`). A page to read and a CSV table, written by the window with
  the person's own rights and never over another file. Only the table has addresses. Cells that a
  spreadsheet could take for a formula are made harmless.

## What is saved

All of it is on this PC only. "Delete history" in Settings deletes the first list, and the
log of faults. "What is saved" there shows a short version of this list.

For each person, in `%ProgramData%\Alefwall`, or in `%LOCALAPPDATA%\Alefwall` without the service:

- `history.txt`: for 8 days, in which minutes each app was online and which companies' networks it reached.
  1 MB at most. No addresses and no sites.
- `history.days`: for each app and day, the connections opened and the data sent and received. For
  3 months, or for 8 days or 1 year if you choose that in Settings. A history from before 0.16.2 is kept for
  a year unless you chose otherwise. 2 MB at most.
- `history.hours`: data for each app and hour, for 8 days.
- `history.ways`: for 8 days, how much went through a VPN, around it or without one in each hour, and one
  total a day of what Windows had to send again because it didn't arrive. No apps or addresses.
- `history.places`: data for each app, company and day, for 8 days. "My data" shows it. After 1,500 lines in
  a day, new ones are added up as "Everything else". 4 MB at most.
- `history.recent`: what is new since the last full save, so that a crash costs about a minute.
- After an update from 0.9.3 or earlier, a copy of the old history, for a week.
- `makers.txt` and `fine.txt`: who signed the earlier versions of an app, and the unsigned programs you said
  you know, each with its SHA-256 and the ports it had open. Also which app you said may open which outside the VPN.

The rest has its own way to go:

- **Rules**, in `%ProgramData%\Alefwall`: the apps you chose to block. Settings has a button to delete them.
- **Settings** of the window, such as hidden apps, the order of the list, and the size and place of the window.
- `skips.txt`: the apps that Alefwall let skip the VPN, to be able to take that back.
- `inward\turned-off.txt`, in `%ProgramData%\Alefwall`: the rules of Windows Firewall that "Stop other devices
  connecting" turned off. A rule goes from it when it's on again.
- A log of faults in the app itself, 64 KB at most: times, places in the code and Windows' error numbers. No
  names of apps, addresses or sites.

Addresses, sites and connections are never saved, unless you save a report yourself. How often a blocked app
tried to connect is only in the guard's memory.

## How the app looks after itself

In `crates/app/src/safety.rs`. No network, no pop-ups, and it never restarts itself.

- **Self-watch.** Once a minute it checks its own private memory and handles. After five
  checks in a row over a limit it writes one line to a log of at most 64 KB in two files.
- **Safe start.** A small `opening` file exists until the window has run for a second. If
  it is still there at the next start, app icons are left out and one line says so. Drawing
  is always in software, so there is no safer drawing mode to switch to.
- **Settings** (the chosen time, the order of the list, "Hide verified" and the view) are written to a new file that then
  replaces the old one. A damaged file is kept as `settings-damaged.txt`.
- **One window.** A second start brings the open window to the front and ends. If that window
  doesn't answer within 2 seconds, a new one opens anyway. This holds for each signed-in person, and
  not for `--sample`.
- **Place.** Size and position are kept in `window.txt`. If the place can't be seen well on the
  screens that are there now, the window opens in the middle of the main one.
- **Closing.** If the window has not closed 3 seconds after the X, the app ends its own
  process. If it was already frozen before the X, the app cannot notice the click, and
  Windows offers to end it instead.

These files are in `%LOCALAPPDATA%\Alefwall`, because the window runs without
administrator rights. With the service, the history is in `%ProgramData%\Alefwall`.
