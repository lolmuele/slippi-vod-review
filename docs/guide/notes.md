# Markers, drawings and presenting

Everything you add yourself is on the **Notes** page of the side panel. It's kept when you
[save a session](sessions.md); the replay file never changes.

## Markers

A marker is a named place in a replay.

- `M` adds one on the frame you see.
- `N` goes to the next one and `Shift+N` to the one before.
- On the timeline, **double-click** a marker to edit it, or drag it to another frame.
- The Notes page lists them all: click one to go there, press **Edit** to change it, or **×** to delete it.

In a marker's window you can give it a name, a colour and a note. Under **When playback reaches it**, choose what
happens there:

| Action | What it does |
|---|---|
| **Pause** | Stops there. "Resume after" plays on by itself after some seconds. |
| **Show**, **Hide** | Shows or hides a layer of drawings from there on |
| **Speed** | Plays slower or faster from there on |

While you prepare a review and don't want the replay to keep stopping, switch off **Run marker actions** on the Notes
page.

## Drawing

![Drawing: the tools at the top of the view, and the Notes page on the right](pictures/drawing.png)

Press `D`, or the **Draw** button. The replay pauses, a blue frame shows you are drawing, and the tools appear at the
top of the view.

| Key | Tool |
|---|---|
| `1` | Pen |
| `2` | Arrow |
| `3` | Line |
| `4` | Rectangle |
| `5` | Ellipse |
| `6` | Text |
| `7` | Eraser |

`Ctrl+Z` takes the last stroke back and `Ctrl+Shift+Z` brings it again. `Delete` removes the whole drawing you see. `D` or
`Esc` stops drawing.

Beside the tools are the colours and three widths. Hold `Shift` while you drag for a level, upright or diagonal line, or for a
square or circle.

A drawing shows for 3 seconds from the frame where you started it. That is usually what you want, and you can change it.

### When a drawing shows

What you draw is collected in a **layer**, which shows and hides as one. As long as you can see it, new strokes go into it;
otherwise a new layer starts. The Notes page lists the layers. Double-click one to give it a name, or click it to change when
it's **Shown**:

- **for frames**: between two frames. **now** sets one of them to the frame you see.
- **with a marker**: when playback reaches that marker, until you press play, until the next marker, or until a frame.
- **always**

The box in front of a layer hides it, **Up** and **Down** move it over or under the others, and **×** deletes it. `H` hides all drawings at once, and shows them again.

**The easiest way to talk over a drawing:** switch on **Bind drawings to markers** (`B`), go to a marker, and draw. The
replay will stop at that marker, show your drawing, and take it away when you play on.

A drawing belongs to the view you made it in, because the camera isn't the same in 2D, 3D and HQ video. Draw in the view
you will present in. To show a layer in every view anyway, set **Over** to "any view".

## Presenting

Press `P` to show a prepared replay to somebody. Menus and panels disappear; the replay, your drawings and the bar stay.

- `→` and `←` go from marker to marker.
- `Space` plays on to the next stop.
- The note of the marker you are on appears over the view, like a subtitle. Switch that off with **Notes as captions when presenting**.
- `Esc` ends it.

`F` makes the window fill the screen, also while presenting.
