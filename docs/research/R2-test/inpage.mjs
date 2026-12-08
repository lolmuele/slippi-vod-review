import { chromium } from "playwright-core";
import { writeFileSync } from "node:fs";
const [from, count] = process.argv.slice(2).map(Number);
const browser = await chromium.launch({ headless: true, args: ["--use-gl=angle", "--use-angle=gl-egl", "--ignore-gpu-blocklist"] });
const page = await browser.newPage({ viewport: { width: 876, height: 720 } });
await page.goto(`http://127.0.0.1:5173/host.html?replay=/replays/lras-fod-fox-puff-v3.19.0.slp&frame=${from}&extra=${encodeURIComponent("&controllers=off")}`);
await page.waitForFunction(() => window.msgs.some((m) => m.type === "loaded"), null, { timeout: 60000 });
await page.waitForTimeout(4000);
const r = await page.evaluate(async ([from, count]) => {
  const ifr = document.getElementById("v"); const doc = ifr.contentDocument; const win = ifr.contentWindow;
  const cv = [...doc.querySelectorAll("canvas")].sort((a, b) => b.width * b.height - a.width * a.height)[0];
  const out = new OffscreenCanvas(cv.width, cv.height); const ctx = out.getContext("2d", { willReadFrequently: true });
  const raf = () => new Promise((r) => win.requestAnimationFrame(r));
  let sum = 0; let misses = 0; const t = performance.now(); let sample = null;
  for (let i = 0; i < count; i++) {
    const f = from + i;
    await new Promise((res) => { const to = setTimeout(() => { misses++; res(); }, 500); const h = (e) => { if (e.data?.type === "frame" && e.data.frame === f) { clearTimeout(to); removeEventListener("message", h); res(); } }; addEventListener("message", h); window.send({ type: "seek", frame: f }); });
    await raf(); await raf();
    ctx.drawImage(cv, 0, 0); const px = ctx.getImageData(0, 0, out.width, out.height).data; sum += px[1000] + px[px.length >> 1];
    if (i === 30) sample = await (await out.convertToBlob({ type: "image/png" })).arrayBuffer().then((b) => Array.from(new Uint8Array(b)));
  }
  return { misses, fps: count / ((performance.now() - t) / 1000), w: cv.width, h: cv.height, sum, sample };
}, [from, count]);
writeFileSync("inpage-sample.png", Buffer.from(r.sample));
console.log(`misses ${r.misses}; in-page capture: ${r.fps.toFixed(1)} fps at ${r.w}x${r.h}`);
await browser.close();
