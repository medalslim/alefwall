# Testing

`test.cmd` runs the automatic tests.

`tools\self-test.ps1` tries simple tricks against Alefwall, such as fake names, planted libraries
and a stranger on the counting pipe, and says PASS, FAIL or NOT TESTED. Run it by hand after
`build.cmd`. It asks for no permission and changes no setting.

The other scripts in `tools` measure a special build. They work on a separate Windows desktop that is
never shown, so no window appears. Each has a limit on starts and time, and stops when the file
`target\STOP-TESTS` exists.

Make the special build first:

```
cargo build --release --locked -p alefwall --features trial --target-dir target\trial
cargo build --release --locked -p alefwall-counter -p alefwall-guard -p alefwall-service -p alefwall-tray --features alefwall-counter/trial,alefwall-guard/trial,alefwall-service/trial,alefwall-tray/trial --target-dir target\counter-trial
```

| Script | What it measures |
| --- | --- |
| `tools\smooth.ps1` | Frames on time, and the time from a click to its picture. |
| `tools\window.ps1` | One window only, its place, a frozen window, and moving to another scaling. |
| `tools\compare.ps1` | Start-up, memory, processor time, the app's own connections, and opening and closing 50 times. |
| `tools\several.ps1` | `compare.ps1` at several display scalings at once. |
| `tools\tray.ps1` | The icon near the clock, with a taskbar of our own. |
| `tools\test-removal.ps1` | Whether anything stays after removing a practice copy. |
| `tools\practice-service.ps1` | The window's code and the service together, in a practice folder. |
| `tools\practice-guard.ps1` | Blocking from the window, with a guard that filters nothing. |
| `tools\practice-question.ps1` | The guard's own question. |
| `tools\spoken.ps1` | What a screen reader finds while an app is blocked. |
| `tools\certificate.ps1` | Whether Windows' certificate window connects to anything. |
| `tools\fast.ps1` | What the service needs during a very fast download. |
| `tools\soak.ps1` | What a window holds after hours. |
| `tools\shots.py` | Pictures of every view, from sample data. Needs Python and Pillow. |

Two scripts change something for a short time. Windows asks once, and they remove what they made. Read them first:

- `tools\real-check.ps1` puts blocks for test programs into Windows' real filtering for about a minute.
- `tools\devices-check.ps1` adds one rule to Windows Firewall, for a program that doesn't exist, and has the
  installed Alefwall turn it off and on.

Limits to stay within, at 100 % scaling under normal traffic:

| Part | Private memory | One processor core |
| --- | --- | --- |
| Open window | 20 MB | 3 % |
| Service | 10 MB | 0.5 % |
| Guard | 5 MB | 0.1 % |
| Tray icon | 3 MB | 0.1 % |

All programs together stay under 40 MB on disk. 99 % of frames are on time in normal use, and 95 % of
clicks show within 50 ms.
