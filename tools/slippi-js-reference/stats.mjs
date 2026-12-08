// Dev-only: writes slippi-js getStats() for each replay as JSON, one file per replay. The Rust tests in
// crates/analysis (plan step 5.0) compare svr_analysis::stats against these files. Node is not needed to
// build or run the app.
//
//   cd tools/slippi-js-reference && npm install        (installs @slippi/slippi-js 9.1.3; node_modules is gitignored)
//   node tools/slippi-js-reference/stats.mjs test/fixtures/expected/stats test/fixtures/*.slp
//
// Replays slippi-js can't compute stats for get `{ "error": "…" }`.
//
// `_lastProcessedFrame` is the last frame slippi-js computed stats on (read from a private field).
// Without a Game End event slippi-js only processes frames it considers final, which stops a few
// frames before the end of a damaged replay; the Rust tests use it to compare those replays too.
import fs from 'node:fs';
import path from 'node:path';
import { SlippiGame } from '@slippi/slippi-js/node';

const [outDir, ...files] = process.argv.slice(2);
if (!outDir || files.length === 0) {
  console.error('usage: node stats.mjs <out dir> <replay.slp>...');
  process.exit(2);
}
fs.mkdirSync(outDir, { recursive: true });
for (const p of files) {
  let out;
  try {
    const g = new SlippiGame(fs.readFileSync(p));
    const s = g.getStats();
    out = s ? { ...s, _lastProcessedFrame: g.statsComputer?.lastProcessedFrame ?? null } : { error: 'no stats (no game start)' };
  } catch (e) {
    out = { error: String(e) };
  }
  const name = path.basename(p, '.slp') + '.json';
  // `undefined` fields (open-ended stocks/conversions, ratios over 0) are written as null so the
  // Rust side sees every field.
  fs.writeFileSync(path.join(outDir, name), JSON.stringify(out, (_k, v) => (v === undefined ? null : v), 1) + '\n');
  console.error(`${name}: ${out.error ?? 'ok'}`);
}
