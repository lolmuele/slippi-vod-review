# Instructions for agents

This repo is built step by step from [plan.md](plan.md). Before doing anything:

1. Read `plan.md` §0 ("How to work on this plan") and the status table.
2. Work on **one** step. Claim it by setting its status to `in progress`.
3. Branch name: `step/<id>-<short-name>`. Open a PR to `main` when done.
4. Stay inside the step's `Touches` paths. Changes to `src/shared/` must be minimal and backwards compatible.
5. Tests are required for pure logic (`src/analysis`, `src/shared`, playback controller, session schema).
   Run `npm run lint && npm run typecheck && npm test` before opening the PR (once step 0.1 exists).
6. When finished: tick the step's checkboxes, set its status to `done`, and add anything the next agent
   needs under "Notes from implementers" at the bottom of `plan.md`.
7. Record architecture decisions in plan.md §3 (Decision log).

Conventions:
- TypeScript strict; no `any` in `src/shared`.
- Time is always an integer Slippi frame index (`-123` = first frame). Never store seconds.
- The renderer process never touches the filesystem directly; it goes through the typed IPC in `src/shared/ipc.ts`.
- Must work on Linux and Windows: use `path.join`, no shell-specific commands in npm scripts.
- Don't commit `.slp` files, ISOs, or Dolphin builds that the repo owner didn't supply for `test/fixtures/`.
