# Mistakes

For every punish in a game of two players, the app works out what the punished player did just before, and says why it
happened. You go through the list, agree or correct it, and it remembers your answer.

The app can be wrong: a replay shows what a player did, not what they meant. Treat the list as places worth looking at.

## The five answers

| Answer | What it means | Example |
|---|---|---|
| **Execution** | They tried the right thing and it didn't come out. | A missed L-cancel, a missed tech |
| **Decision** | It came out, but it was the wrong thing to do. | A move that hit nothing, a roll the opponent waited for |
| **Outplayed** | No mistake stands out: the opponent was better there. | Beaten in neutral, hit by a projectile |
| **Trade** | Both were hit on the same frame. | |
| **Unclear** | The app can't tell. | |

Only execution and decision count as mistakes. "Unclear" is common: the app says so instead of guessing.

A **?** after a name means the app isn't sure of it.

"P1" to "P4" are the players, after their controller port.

## Going through them

Open the **Mistakes** page of the side panel.

1. **Next** goes to the next mistake after the frame you see, and opens it. You can also click one in the list. You see what happened, the frames that show it (click one to go
   there), and what it cost.
2. **Play** watches it from a moment before. While it plays, a box in the view names what to look at, and shows which
   buttons and stick directions the player pressed.
3. Then answer:
   - **Confirm**: that's what it was.
   - **It was something else…**: pick the right answer from the list.
   - **Dismiss**: not worth counting. It leaves the timeline and the totals.
   - **Undo** takes your answer back.

Your answers count in the summary and on the timeline at once. They are part of the session, so save it to keep them. A
[report](students.md#the-report) uses them only while the replay is open: open the session before you make one. The numbers
in the Library always show what the app found itself.

## Choosing what is listed

- The list box switches between **Mistakes**, one kind of answer, and **Every punish**.
- **The players' names**, such as "P1 Fox": click one to see only that player's. Click it again for both.
- **Not looked at** leaves only what you haven't answered yet.
- **On the timeline** shows or hides the mistakes there.
- **Evidence in the view** shows or hides the box with the frames and buttons.

**Create markers for these** puts a [marker](notes.md#markers) on every mistake listed, with the reason as its note. That is
a quick way to prepare a review for somebody. With **Markers made here pause playback** ticked, the replay stops at each of
them.

## The summary

The table counts, for each player:

- **Execution** and **Decision**, and what kinds of them
- **Punishes** they got, and how many took a stock
- **Damage per punish**, on average
- **Dropped punishes**: they stopped while the opponent was still in a bad spot
- **No DI** and **Wrong DI**: hits where holding the stick another way would probably have helped

Below it are **habits**: up to three situations per player that came up at least 5 times, and in which they did the same
thing more than 60 % of the time.

## Every kind the app knows

**Execution**

| Name | What it means |
|---|---|
| Missed L-cancel | Hit in the landing lag an L-cancel would have removed |
| Missed tech | Hit the ground without a tech, and was hit there |
| Tech too early | Pressed too early or twice, so no tech came out |
| Failed wavedash | The air dodge came too early or didn't reach the ground |
| Failed ledgedash | Grabbed the ledge again, fell, or got up instead |
| Accidental roll | Shielded with the stick still held, so a roll or spot dodge came out |
| Self-destruct by input | Died to their own air dodge or special move, or missed the ledge |
| Other failed technique | For example an up smash instead of a grab, or a full hop instead of a short hop |
| Wrong input | Another action came out than the one meant. Only you can say this. |

**Decision**

| Name | What it means |
|---|---|
| Whiffed move | A move that hit nothing, and the opponent went for it before they could act again |
| Unsafe on shield | Hit a shield with a move that left them open |
| Read option | A roll, dodge, tech or get-up the opponent was ready for |
| Ran into a hitbox | Moved into an attack that was already out |
| Held shield too long | Stayed in shield until they were grabbed, hit past the shield, or it broke, or left it too late |
| Predictable recovery | Came back the way that was covered. Only you can say this. |
| Other decision | Anything else. Only you can say this. |

**Outplayed**

| Name | What it means |
|---|---|
| Beaten in neutral | The opponent's approach or poke won, or both attacked and theirs hit first |
| Covered mix-up | The opponent was ready for everything they could do, or guessed right. Only you can say this. |
| Projectile | Hit by a projectile while free to act, or before their own move could hit |
| Counter hit | Hit back in the middle of their own punish. The app lists these as [events](events.md), but only you can say that it was the reason. |

**Unclear** has one kind of its own: **Intentional**, when it wasn't a real attempt, because somebody quit or it was a
handwarmer.

## With and without your disc

With your Melee disc chosen, the app knows how long every move takes and what is safe on shield. Without it, it can still
name many mistakes, but more punishes stay unclear. Choose it under Settings > Melee disc and Dolphin.
