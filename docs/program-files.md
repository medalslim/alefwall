# The copy under Program Files

The [service](service.md) needs it, and so does counting data without the service. The emergency reset
uses it if it is there. Adding and taking away have both worked under Program Files on one PC, with the
service and the history.

## What it is

One folder, `C:\Program Files\Alefwall`, with eight files: the window, the counting helper, the
emergency reset (two files), the service, the guard, the icon near the clock, and `sha256.txt`, the list by which
they know each other. Also the two services in Windows' list of services, their folder
`%ProgramData%\Alefwall`, and one line that starts the icon with Windows, which its menu can turn off,
and "Reset Alefwall" in the Start menu, so that the emergency reset is easy to find.
No scheduled task, no firewall rule, no change to PATH. It takes one
question from Windows to put it there, and one to take it away.

## Putting it there: `Add-Alefwall.cmd`

`build.cmd` puts these files and a list of their hashes in `dist/for-program-files`.
`tools/program-files.ps1` then does this:

1. As the person: look at everything first, so that Windows does not ask for nothing.
2. As administrator, after one question for "Windows Command Processor": copy into `Alefwall.new` beside
   the real folder, compare the hash of each **copy**, make administrators the owner, and check that
   nobody else may change the files. Only then stop an older service of ours, swap the folders with two
   renames, and start the new service.
3. As the person again: compare the hashes and the rights once more, and show the icon.

If anything goes wrong, the new folder goes away and an older version stays whole. If the PC goes
off halfway, the next try puts the old version back first. If the service doesn't start, it is taken
away again and the window works without it. If the rules on this PC are from a newer version, nothing is
changed and the script says so. The administrator part runs only if the
script still has the hash it had when the person started it.

It cannot help against a harmful program that already runs as the same person at that moment:
that could change the script and its list before the start.

## Taking it away: `Remove-Alefwall.cmd`

- First asks whether history, settings and blocked apps should go too. Without a "yes" they stay.
- If Alefwall let apps skip the VPN, it names them and offers to take them off the VPN's list, with the VPN's
  own tool and without administrator rights. Those that stay are named, with where to change it.
- If other devices were stopped from connecting to an app, it names the apps and offers to allow it again.
  That happens before anything is removed, and if it fails, nothing is.
- Asks the window to close, as its X does, before Windows asks for permission. If it stays open, nothing
  is changed. It ends no other program than our services and icon.
- Stops and deletes the two services, only if they run the programs in this very folder. Every block ends
  when the guard stops.
- Ends a leftover event session, by our two exact names only. "Not found" is the usual answer.
- The folder must be a real one, not a link. Our files go by name, then the folder if it is
  empty. Anything else in it stays and is named.
- Takes away the line that starts the icon with Windows, and Windows' note about it.
- With a "yes", the histories of everybody on this PC go, and this person's `%LOCALAPPDATA%\Alefwall`,
  by name too.

What Windows itself may remember about any program that ran is Windows' and is not touched.

## The installer

`tools/installer.iss` is a script for Inno Setup 7.1.1 that makes `dist\Alefwall-Setup.exe` for
64-bit Windows 11. **The script is untested**, so use `Add-Alefwall.cmd`. It puts the same files in the same folder,
with the licences and one Start menu entry, and adds the service and the icon. It adds no firewall rule
and uses no network. If Alefwall is open it asks to close it.

If you stopped other devices connecting to some apps, uninstalling first asks whether to allow it again. Then it
removes the services, runs the emergency reset, ends a leftover event
session by its exact name and removes our files. If the reset fails, it stays and the uninstaller says where. It asks
before deleting history and settings. A silent uninstall asks nothing: it lets other devices connect again and keeps
history and settings.

The two scripts above leave an installed copy alone. They know it by its `unins000.exe`.

To make it: `build.cmd`, then `python tools\licences.py`, which lists the licences of all
libraries in `dist\LIBRARIES.txt`, then `ISCC tools\installer.iss`.

## Tests

`tools/test-program-files.ps1`, on folders in `target` only. The question from
Windows, setting the owner and starting the service worked in real use. In these tests a stand-in plays
the service, and nothing ends a real leftover session.

`tools/test-removal.ps1` adds, uses and removes a practice copy, and fails if anything of it stays. With
`-Look` it shows what of Alefwall is on this PC, and changes nothing.
