import { chromium } from "playwright-core";
const sets = { default: [], egl: ["--use-gl=angle", "--use-angle=gl-egl", "--ignore-gpu-blocklist"], vulkan: ["--use-angle=vulkan", "--enable-features=Vulkan", "--ignore-gpu-blocklist"], gl: ["--use-angle=gl", "--ignore-gpu-blocklist"] };
for (const [name, args] of Object.entries(sets)) {
  const b = await chromium.launch({ headless: true, args });
  const p = await b.newPage();
  const r = await p.evaluate(() => { const gl = document.createElement("canvas").getContext("webgl2"); if (!gl) return "no webgl2"; const e = gl.getExtension("WEBGL_debug_renderer_info"); return e ? gl.getParameter(e.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER); });
  console.log(name.padEnd(8), r);
  await b.close();
}
