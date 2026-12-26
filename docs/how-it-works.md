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
- **Programs**: paths come from Windows' own list, so no program is opened. All copies of
  `svchost.exe` are one row, "Windows services".
- **Names, icons and signatures** (`files.rs` and `icons.rs`): from the files on disk, with no
  lookups online. A second copy of the program without a window (`--read-files`, `--read-icons`)
  reads them and ends, so a broken file can't harm the window. When another file takes a file's
  place, it is read again. Files of games and anti-cheat are never read. What an unsigned file says
  about itself is only shown as "The file says", because it can be untrue.
- **VPN** (`vpn.rs` in `crates/watch`): from Windows' own list of network cards and routes, so it
  works the same for every VPN. Windows says when a card or route changes. "VPN is off" shows only
  if a VPN was on before. If it isn't clear, it says "Can't tell". Mullvad's own tool gets two
  read-only questions (`mullvad.rs`), for a more exact answer. Tested in real use with Mullvad only;
  the others with made-up lists of cards. A VPN in a browser extension or in the router can't be
  seen from here, and another VPN's kill switch can't be recognised. A program counts as the VPN's
  own only if that is certain. If it isn't, nothing is left out and the window says that amounts may
  be counted twice. Of the VPN's own traffic only what goes to its server is left out.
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
- **History** (`diary.rs` and `years.rs` in `crates/core`): which app was online in which minute,
  8 days and 1 MB at most, in `history.txt`, and one total a day for up to a year, 2 MB at most,
  in `history.days`. At most 200 new apps a day get their own row; the rest share one, "Many other
  programs", and still count. The window says so. When the file is full, programs with the shortest
  history share that row first. Each program file has its own row, and a Store app one for all its
  versions. The window joins the versions of another app only if each file has a valid signature from
  the same publisher. Amounts for each app and hour are kept for 8 days in `history.hours`, 2 MB at most.
  `fine.txt` holds the unsigned programs you said you know. The daily totals hold no addresses and no companies. Days when nothing
  watched are "not recorded", not zero. What is new is saved about once a minute in
  `history.recent`, 64 KB at most, so a crash costs a minute at most. Settings has "Delete history", which
  deletes all of these. Up to 0.9.3 different apps could share a row. Those amounts can't be taken apart, so
  the details say that they may include other apps, and a copy from before the change stays for a week.

`crates/app/tests/only_watches.rs` fails if the program or its code contains anything that could
filter, trace or open other programs. The one thing that can ask for administrator rights is the
helper for [counting data](counting.md), and only when a person turns that on.

## What the window shows

Start the app with `--sample` for made-up data, or `--sample-conflicts` to also see the
conflict card. Only sample data has switches to block with.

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
- **Apps page.** On top, bars of what came and went in the last 24 hours, week, month or year. A click on
  one lists the apps of that time, the most data first. Below, "Worth a look" says in a sentence why, for
  at most five at once. Then come the apps that are active, those from the last 24 hours, and one line that
  opens the quiet ones. Rows change places at most every 5 seconds and never under the pointer. The order
  can also be by name or by groups. An app that is worth a look or that nobody can vouch for is never
  green. The details show the last hour as a still line.
- **Worth a look** (`notes.rs`). An app without a valid signature that is new, or one that sent much more
  than usual. A note goes after eight days or with "This is fine", which holds for that exact file and
  never makes it count as verified.
- **Glass.** The panels are pictures drawn once by our own code, not Windows' own blur. The
  background is kept at half detail to save memory; its edges stay sharp.
- **Colours.** Only for meaning, always with a word. Green goes through the VPN, blue around it,
  amber is worth a look, red is blocked. White means that no VPN is in use, and dim grey that it
  can't be told. If two hold, red comes first, then amber, and the words still say the rest. The history doesn't
  record the way, so its bars have no VPN colours. Switches and main buttons are
  white. Small blue words are a little lighter than the blue in the tubes, to be readable. A test keeps text at 4.5 to 1 or more against the brightest glass under it.
- **Switches** block or allow an app in the sample data, with Undo for 8 seconds. Blocking
  the VPN asks first.
- **Did you know?** (`crates/app/src/tips.rs`). The next tip at each start, never while running.
  Tips about blocking wait until blocking is real; the VPN one needs a VPN.
- **Hide verified** (`verified`, `signature` and `publishers.txt` in `crates/core`). An app is
  verified when Windows finds its signature valid **and** the exact publisher name is on our
  short list. The check stays on this PC: nothing is looked up online, and revocation uses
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
- **Save report** (`crates/app/src/report.rs`). A page to read and a CSV table, written by the window with
  the person's own rights and never over another file. Only the table has addresses. Cells that a
  spreadsheet could take for a formula are made harmless.

## How the app looks after itself

In `crates/app/src/safety.rs`. No network, no pop-ups, and it never restarts itself.

- **Self-watch.** Once a minute it checks its own private memory and handles. After five
  checks in a row over a limit it writes one line to a log of at most 64 KB in two files.
- **Safe start.** A small `opening` file exists until the window has run for a second. If
  it is still there at the next start, app icons are left out and one line says so. Drawing
  is always in software, so there is no safer drawing mode to switch to.
- **Settings** (the order of the list, "Hide verified", Tips and the last tip shown) are written to a new file that then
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
