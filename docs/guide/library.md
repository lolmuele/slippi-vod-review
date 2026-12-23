# Finding games

The **Library** tab lists every replay in your replay folders, newest first. New games appear by themselves while the
app is open.

- **Click** a game to see its numbers on the right.
- **Double-click** it, or press `Enter`, to watch it. The button **Watch this replay** does the same.
- **Drag a replay file** from your file manager onto the window to open it without adding its folder. If you drag a whole
  folder onto it, the app offers to add it to the list.

![The Library: filters at the top, the list of games below, sessions and students on the right](pictures/library.png)

## The list

| Column | What it shows |
|---|---|
| Date | When the game was played. Grey means the replay doesn't say, so it's the date of the file. |
| Stage | The stage, shortened where usual (FD, FoD). |
| Players | Character, name and connect code. The winner is green. |
| Result | Who won. After the dot: how it ended, if not by the last stock. |
| Stocks | By how many stocks the winner won. |
| Length | How long the game took. |
| Folder | Where the file is. |

Click a heading to sort by it, and click it again to turn the order around. Drag the lines between headings to make a
column wider.

How a game can end, besides the last stock:

- **time**: the eight minutes ran out
- **LRAS by P1**: the player on controller port 1 quit by pressing L, R, A and Start together
- **unfinished**, with an orange **!**: the recording stops early, after a crash or a disconnect, or part of it is damaged. You can watch it up to
  there.

## Searching

- **Search** looks in names, codes, characters, stages and file names. Several words narrow it down: `fox battlefield`.
- **Player** is for one person: a name, or a connect code such as `ABC#123`. The results then read "Win" and "Loss"
  from that person's side. Several codes with `|` between them (`ABC#123|XYZ#9`) count as the same person.
- **Pin** keeps that player as a button above the list. Right-click the button to remove it.
- **Character** and **stage** each have a list to pick from.
- **Played from … to** takes a day (`2026-11-20`), a month (`2026-11`) or a year (`2026`).
- **Hide < 30 s** leaves out handwarmers and quick quits.
- **Clear filters** shows everything again.

## The panel on the right

At the top are your saved **Sessions** and your **Students** (see [Sessions](sessions.md) and
[Students and reports](students.md)). Below them are the numbers of the game you clicked:

- **Stocks lost**: when, at what percent, by which move. The arrow says which side of the stage they flew off. Click a
  line to watch how it happened.
- **Mistakes**: what each player was punished for, as the app sees it. See [Mistakes](mistakes.md).
- **Inputs, punishes, neutral, technique**: the same numbers Slippi Launcher shows, and some more. Rest the mouse on a
  name to read what it counts.

Some of these numbers exist only for games of two players.

## Player report

With a name or code under **Player**, the button **Player report…** goes through all the games listed and sums up how
that player does. See [Students and reports](students.md#the-report).
