// Dev-only: writes what slippi-js reads from each fixture (frame counts, game end, final stocks, winners)
// as JSON. Rust tests (steps 0.4, 1.2) compare crates/replay and crates/indexer against this. Node is not needed to build or run the app.
//
//   npm install @slippi/slippi-js@9.1.3   (in any scratch folder; don't commit node_modules)
//   node test/fixtures/tools/slippi_js_summary.mjs test/fixtures/*.slp > test/fixtures/expected/slippi-js-summary.json
//
// Run it from the folder where slippi-js is installed, or set NODE_PATH to its node_modules.
import fs from 'node:fs';
import { SlippiGame } from '@slippi/slippi-js/node';
const out = {};
for (const p of process.argv.slice(2)) {
  const g = new SlippiGame(fs.readFileSync(p));
  const s = g.getSettings(); const f = g.getFrames(); const end = (() => { try { return g.getGameEnd() } catch { return null } })();
  const keys = Object.keys(f).map(Number);
  const last = g.getLatestFrame();
  // A frame is complete when every player has both a pre- and a post-frame update. Damaged replays
  // end with a partial frame (and may contain garbage frame numbers); crates/replay drops those.
  const players = s.players.map(pl => pl.playerIndex);
  const complete = keys.filter(i => players.every(pi => f[i].players?.[pi]?.pre && f[i].players?.[pi]?.post));
  out[p.split('/').pop()] = {
    version: s.slpVersion, stage: s.stageId, teams: s.isTeams,
    players: s.players.map(pl => ({ port: pl.port, character: pl.characterId, type: pl.type })),
    frames: keys.length, firstFrame: Math.min(...keys), lastFrame: Math.max(...keys),
    completeFrames: complete.length, lastCompleteFrame: Math.max(...complete),
    gameEnd: end && { method: end.gameEndMethod, lrasInitiator: end.lrasInitiatorIndex, placements: end.placements?.map(x => x.position) },
    finalStocks: last?.players ? Object.values(last.players).filter(Boolean).map(x => x.post?.stocksRemaining) : null,
    // Last complete frame's post-frame state per leader (port index, stocks, percent).
    finalState: Number.isFinite(Math.max(...complete)) ? Object.values(f[Math.max(...complete)].players).filter(Boolean)
      .map(x => ({ port: x.post.playerIndex, stocks: x.post.stocksRemaining, percent: x.post.percent })) : null,
    winners: g.getWinners().map(w => w.playerIndex),
    startAt: g.getMetadata()?.startAt ?? null,
    matchId: s.matchInfo?.matchId ?? null,
  };
}
console.log(JSON.stringify({ generator: "slippi-js 9.1.3 via test/fixtures/tools/slippi_js_summary.mjs", fixtures: out }, null, 1));
