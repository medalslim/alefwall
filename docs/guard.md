# The guard

The guard is the small service that blocks the apps you choose. It uses Windows' own filtering, and never
lets something through that Windows Firewall or a VPN blocks. When it stops, nothing is blocked any more.

## What it can't stop

Alefwall stops a program from connecting. It can't stop harmful software that uses other programs. That
includes:

- a copy of the program under another name or in another folder
- going online through a program that isn't blocked, such as your browser or one of Windows' own tools
- anything that already has administrator rights on your PC
- what Windows itself does for a program, such as looking up a site's address or opening a shared folder
- the moments between Windows' start and the guard's. Nothing of a block stays when the guard stops, so that
  a fault can never leave the PC offline.
- systems that run inside Windows, such as Linux in Windows or a virtual machine. They can have a network of
  their own.
- a proxy or VPN program on this PC. What goes through one is its traffic, not the app's, and an app may
  always talk to other programs on the same PC.

Use it next to an antivirus, not in place of one.

Some apps go online through a program they share with others, such as web apps that run inside Windows' own
web host or a browser. Blocking that program blocks all of them, and one of them can't be blocked alone. If a
blocked app is seen using Windows' web host (`msedgewebview2.exe`), the list says "Blocked, but its web part
isn't". Alefwall only sees that while the app runs and the window is open.

A program can't be blocked either if its folder has a name that isn't valid text, or a very long one. Its
details say so. If Windows can't hold a block that you chose, the list says "Can't be blocked".

A block covers old and new internet addresses (IPv4 and IPv6) and every kind of connection. A connection that
is already open is stopped when it next sends or receives something.

## Recently blocked

The list says which blocked apps tried to connect, how often and when. It's only in the guard's memory, holds
200 programs at most, and is gone when the guard stops or you choose "Delete history". Windows reports to the
guard when something on the PC is stopped. The guard reads only which filter did it and whose program it
was, and counts it if the filter is its own. It doesn't look at where the app wanted to go. If more
than 4,096 reports come within about two seconds, the rest isn't counted, but it's still blocked.

## Who may touch the blocks

Everything the guard adds to Windows has a list of who may see, change or delete it: Windows itself,
administrators and the guard. It's given in the same step that adds it, so there is no moment without one.
Administrators are on it because the emergency reset and the removal need them. Several changes are always
made together or not at all, and a change that isn't finished cancels itself.

## The privacy shield

It's off until you turn it on in Settings. It then blocks what Windows uses to send diagnostic data and error
reports: the service `DiagTrack`, `CompatTelRunner.exe` and `wermgr.exe`. The service shares a program with
others, so the guard blocks only its traffic, by the number Windows gives each service. Windows Update, the
Store, Defender, names, addresses and the clock are never part of it. `dmwappushservice` isn't either: on PCs
with little memory it runs in one process with Windows Update, which would be blocked with it.

Three more parts have their own switches: web results in Start search, Widgets and Feedback Hub. The first two
also show pages through Windows' web host, which others need, so some of it may still load.

If a Windows update moves one of these programs, that one isn't blocked until Alefwall knows its new place.

It works only while blocking is on, and can't stop what Windows sends before the guard starts or in other ways.
Office has its own privacy settings.

## Turning blocking on

If you block an app while blocking is off, Alefwall asks whether to turn it on too. "Only mark it for later"
stops nothing, and the list and the line at the top say so.

After blocking goes on, Alefwall asks "Is everything still working?". Without a "Yes, keep blocking" within 60
seconds, the guard turns blocking off again, and says so the next time you look. The guard counts the time, not the
window. So it also works if the window closes, or if you sit at another PC and lose the connection to this one.
Time asleep counts, and changing the PC's clock changes nothing. If the PC restarts or the guard stops before
the answer, blocking stays off.

It's asked only when a person turns blocking on. An app you block later, the start of Windows and the end of a pause
don't ask, so nothing can end a block by waiting. Whoever turned it on can answer, and so can an administrator. If the
guard itself hangs, it can't turn anything off. The emergency reset works then too.

## What needs a yes to Windows

- **One click, for an administrator:** blocking an app, turning blocking or the privacy shield on, and ending a pause early. These only ever block more.
- **A yes to Windows:** unblocking, pausing, turning blocking off, saving, loading or deleting rules, and
  blocking a part of Windows or an antivirus that Windows protects.
- **Never:** blocking Microsoft Defender or Windows Update. They keep the PC safe, and harmful software would
  like them gone. Alefwall knows them by their folders, where only administrators and Windows can write.
- **Not from the window:** blocking a program that Alefwall knows as a VPN, because it could take the PC offline.

Windows only says that Alefwall wants administrator rights. So the guard then shows its own question, with
what will happen, and the full path of each app that it frees or that needs care. "No" is chosen already.
The 5-minute pause has no second question. It works once an hour, counted anew after a restart.

If another window keeps lying over that question, the answer counts as No. A question can't fully protect a PC
on which harmful software already runs.

If Windows asks you about Alefwall and you didn't just click something in it, say no.

The emergency reset doesn't need the guard to answer, and has no second question. The guard only blocks while the
reset's files are beside it, so a block can't outlast the way to undo it.

To use it, open "Reset Alefwall" in the Start menu, or `Reset-Alefwall.cmd` in `C:\Program Files\Alefwall`. It
works without internet. If Windows itself doesn't start as usual, start it in safe mode: the guard doesn't run
there, so nothing is blocked.

### PCs with several accounts

What is blocked is blocked for everyone on the PC. So an account that isn't an administrator's gets
Windows' question before every change, also before blocking something, and Windows then wants an
administrator's password. The guard decides that by what Windows says about the account, and never by what
the window says. An administrator's account works as above.

Everyone can see the rules, because they explain why an app can't go online. But rules for apps in another
person's own folder are only shown to that person and to administrators, and they're left out of a copy of the
rules. "Recently blocked" shows such an account only its own apps, and it can clear only those. What Windows
stopped for its own services is shown to administrators.

## Other devices and an app

On the Ports page, "Stop other devices connecting" turns off the rules of Windows Firewall that let other
devices in to that one app. Windows asks first, and then Alefwall shows exactly which rules they are.
"Allow again" is in the same place, and Settings lists all such apps.

- The service has no part in this. The guard's program is started for it, does it and ends.
- Only rules made on this PC count that let others in to this one program. A rule for a port or for several
  programs stays as it is, and the page says so if one still lets devices in.
- What was turned off is written down first, in `%ProgramData%\Alefwall\inward`, which everyone can read and
  only administrators can change. "Allow again" turns on only those rules, and only if they still say the
  same. It never makes a rule or turns on another one.
- It isn't offered for parts of Windows, antivirus, VPNs and programs for using the PC from afar, for rules
  of a company, or while another device is connected to the app. An app can turn its rule on again, and then
  the page says so.
- Connections that are already open stay open.
- The emergency reset turns these rules on again, and removing Alefwall asks whether to.

`tools/devices-check.ps1` tries it on Windows' real rules, with one rule of its own.

## Apps with several programs

Blocking an app in the window also blocks its helper programs. Those are programs with the same name and a
valid signature from the same publisher, inside the app's own folder, that were seen online. A helper seen
later isn't blocked by itself. The app then says "Blocked, but a helper isn't", and allowing and blocking it
again covers both, unless Windows has to ask about that helper.

## Apps that move or update

- A block covers later versions of an app, also when each has a folder with a version such as `1.2` in its
  name, and Store apps. Unblocking also covers all of them.
- If an app is moved and a link is left in its old place, the block goes with it once the guard has looked,
  usually within 10 seconds. If the new place belongs to Windows, an antivirus or a VPN, the window says that
  the app can't be blocked.
- A Store app that you move to another drive may show up as a new app. Then block it again there.
- A block that is there is never changed by another request to block. Only a yes to Windows takes it away.

## Checked in real use

The automatic tests use a stand-in for Windows' filtering, so they never block anything on the PC they run on.
With Windows' real filters, on one PC with Windows 11, these were checked:

- blocking, unblocking and pausing, for new connections and open ones, with a VPN on and off
- one app is blocked and others aren't, also a Store app and a single Windows service
- the guard ended by force, stopped and started again
- a restart with blocking on, with an earlier version and a test program
- the emergency reset
- turning one rule of Windows Firewall off and on again, with all others compared before and after

These have automatic tests only: a second Windows account, IPv6, and blocking that turns itself off because nobody
confirmed it. Safe mode was never tried, and of VPNs only Mullvad and one mesh network. "Ask me first", a mode that would ask about each new app, isn't part of Alefwall.
