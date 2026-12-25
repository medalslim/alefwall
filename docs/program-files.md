# The copy under Program Files

Counting data for each app needs it; see [counting](counting.md). The emergency reset uses it
if it is there. Adding the copy
has worked under Program Files on one PC. **Taking it away has only been tried on ordinary folders.**

## What it would be

One folder, `C:\Program Files\Alefwall`, with four files: `alefwall.exe`,
`alefwall-counter.exe`, `alefwall-recovery.exe` and `Reset-Alefwall.cmd`. No service, no scheduled task, no start with
Windows, no firewall rule, no registry entry, no change to PATH. No entry in the Start menu
either. It takes one question from Windows to put it there, and one to take it away.

## Putting it there: `Add-Alefwall.cmd`

`build.cmd` puts these files and a list of their hashes in `dist/for-program-files`.
`tools/program-files.ps1` then does this:

1. As the person: look at everything first, so that Windows does not ask for nothing.
2. As administrator, after one question for "Windows PowerShell": copy into `Alefwall.new` beside
   the real folder, compare the hash of each **copy**, make administrators the owner, and check that
   nobody else may change the files. Only then swap the folders, with two renames.
3. As the person again: compare the hashes and the rights once more.

If anything goes wrong, the new folder goes away and an older version stays whole. If the PC goes
off halfway, the next try puts the old version back first. The administrator part runs only if the
script still has the hash it had when the person started it.

It cannot help against a harmful program that already runs as the same person at that moment:
that could change the script and its list before the start.

## Taking it away: `Remove-Alefwall.cmd`

- Stops if a program in the folder is still open. It ends nothing by force.
- Ends a leftover counting session, by its exact name only. "Not found" is the usual answer.
- The folder must be a real one, not a link. The four files go by name, then the folder if it is
  empty. Anything else in it stays and is named.
- History and settings in `%LOCALAPPDATA%\Alefwall` stay, because every copy of Alefwall uses the
  same ones. They go only if the person types "yes", and then by name too.

What Windows itself may remember about any program that ran is Windows' and is not touched.

## The installer

`tools/installer.iss` is a script for Inno Setup 7.1.1 that makes `dist\Alefwall-Setup.exe` for
64-bit Windows 11. **It has not been built or tried.** It puts the same files in the same folder,
with the licences and one Start menu entry. It adds no service, no start with Windows and no
firewall rule, and uses no network. If Alefwall is open it asks to close it.

Uninstalling first runs the emergency reset, then ends a leftover counting session by its exact
name, then removes our files. If the reset fails, it stays and the uninstaller says where. It asks
before deleting history and settings, and a silent uninstall keeps them.

The two scripts above leave an installed copy alone. They know it by its `unins000.exe`.

To make it: `build.cmd`, then `python tools\licences.py`, which lists the licences of all
libraries in `dist\LIBRARIES.txt`, then `ISCC tools\installer.iss`.

## Tests

`tools/test-program-files.ps1`, on folders in `target` only. The question from
Windows and setting the owner worked in the first real use. Ending a real leftover session has not
been tested.
