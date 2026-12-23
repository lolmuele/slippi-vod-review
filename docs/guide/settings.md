# Settings and keys

Most settings are in the **Settings** menu in the top bar. They are saved as soon as you change them.

## Replay folders

The folders whose games the Library lists.

- **Choose a folder…** adds one. You can add several, also on other drives.
- **with subfolders** includes the folders inside it. Slippi can save each month in a folder of its own, so leave it on.
- **Remove** takes a folder off the list. The files stay where they are.
- **Count again** checks the folders again.

## Melee disc and Dolphin

- **Melee disc (ISO)**: for the 3D view with its sounds, a surer mistake analysis, and everything that runs Dolphin.
- **Slippi's playback Dolphin**: for HQ videos, Open in Dolphin and taking over.

If you have set these in Slippi Launcher, the app uses the same ones. **Choose…** picks another, and
**Use Slippi Launcher's** goes back.

## HQ videos

- **Make videos of all open tabs** records them one after the other.
- **Hide Dolphin meanwhile** (only on Linux, and only with the program Xvfb installed) keeps Dolphin's window out of sight.
  It takes much longer, and is off again the next time you start the app.
- **Delete all…** removes the finished videos. They can be made again.

## Keyboard shortcuts

Click a key to change it, then press the new one. **Reset** brings the old one back, **Clear** leaves the command without a key, and **Reset all to defaults** brings back all
of them. If two
commands have the same key, both are marked in red.

## Settings that are somewhere else

| What | Where |
|---|---|
| Which events new tabs show | [Events](events.md) page of the side panel, **Save as default** |
| 2D, 3D or HQ video | The switch below the view; new tabs use the last one |
| Sound volume | The slider in the bar below the view |
| Players you look at often | **Pin** in the Library |
| What the view shows | **Replay** page of the side panel, for each tab |

## All keys

These are the keys the app comes with. `?` shows the current ones at any time. If a key is hard to type on your keyboard,
such as `[` or `\`, change it as described above.

**Playing**

| Key | What it does |
|---|---|
| `Space` | Play or pause |
| `←` / `→` | Back or forward 10 seconds |
| `Shift+←` / `Shift+→` | Back or forward 1 second |
| `,` / `.` | Previous or next frame |
| `[` / `]` | Slower or faster |
| `\` | Normal speed |
| `Shift+M` | Sound off or on |

**The view**

| Key | What it does |
|---|---|
| `V` | Next view: 2D, 3D, HQ video |
| `F` | Fullscreen |
| `P` | Present |
| `Esc` | Close a window, or leave drawing, presenting or fullscreen |

**Drawing**

| Key | What it does |
|---|---|
| `D` | Start or stop drawing |
| `1` to `7` | Pen, arrow, line, rectangle, ellipse, text, eraser |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo or redo |
| `H` | Hide or show all drawings |
| `Delete` | Delete the drawing shown (`Ctrl+Z` brings it back) |

**Markers and events**

| Key | What it does |
|---|---|
| `M` | Add a marker |
| `N` / `Shift+N` | Next or previous marker |
| `B` | Bind new drawings to the marker you are on |
| `E` / `Shift+E` | Next or previous event |
| `T` | Take over a player |

**Tabs and the app**

| Key | What it does |
|---|---|
| `Ctrl+S` / `Ctrl+Shift+S` | Save the session, or save it as another |
| `Ctrl+O` | Open a session |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next or previous tab |
| `Ctrl+W` | Close the tab |
| `F1` | This guide |
| `?` | All keys |

## Where the app keeps its files

| What | Windows | Linux |
|---|---|---|
| Settings | `%APPDATA%\slippi-vod-review\config` | `~/.config/slippi-vod-review` |
| Students, unsaved work, unpacked shared sessions | `%APPDATA%\slippi-vod-review\data` | `~/.local/share/slippi-vod-review` |
| HQ videos, the list of games | `%LOCALAPPDATA%\slippi-vod-review\cache` | `~/.cache/slippi-vod-review` |

You can delete the last folder while the app is closed. The list of games comes back by itself; HQ videos have to be made
again. Sessions are wherever you saved them.
