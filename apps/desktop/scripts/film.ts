// A film of the window with the stand-in app: node scripts/film.ts <file.mp4>
// The window's clock and every animation are stepped one frame at a time, so
// a slow computer gives the same film as a fast one and nothing is skipped.
import { spawn } from "node:child_process";
import type { Locator, Page } from "playwright-core";
import { preview } from "./browser.ts";

const out = process.argv[2] ?? "film.mp4", FPS = 30, W = 1400, H = 900;
const OTHER = "bhr1p5c8vw3ek0ghzr7td2q9xnm4jl6ysuafy8kqe3xv0wt5hr2dz9mlc7nug4s";
const letters = (kind: string): string => `bhrn1${kind}${"x4k8wq0z7ndy3v5tmr9e2fjcs6ulahg7pw0kd4x8yq3zvn5rt2mce9sjf6u".repeat(4)}`;

const s = await preview(4189);
const page: Page = await s.browser.newPage({ viewport: { width: W, height: H } });
page.on("pageerror", (e) => { console.error(e.message); process.exitCode = 1; });
const ff = spawn("ffmpeg", ["-y", "-loglevel", "error", "-f", "image2pipe", "-c:v", "mjpeg", "-framerate", String(FPS), "-i", "-",
  "-c:v", "libx264", "-preset", "medium", "-crf", "17", "-pix_fmt", "yuv420p", "-movflags", "+faststart", out], { stdio: ["pipe", "inherit", "inherit"] });
let n = 0, x = 820, y = 640;
const frame = async (): Promise<void> => {
  const dt = Math.round(((n + 1) * 1000) / FPS) - Math.round((n * 1000) / FPS);
  n++;
  await page.clock.runFor(dt);
  await page.evaluate(([dt, x, y]) => {
    for (const a of document.getAnimations() as (Animation & { at?: number })[]) {
      if (a.at === undefined) { a.at = 0; a.pause(); a.currentTime = 0; continue; }
      a.at += dt as number;
      const end = Number(a.effect?.getComputedTiming().endTime ?? 0);
      if (a.at >= end) a.finish(); else a.currentTime = a.at;
    }
    // A dialog lies above everything, so the pointer moves into it.
    const box = [...document.querySelectorAll("dialog[open]")].at(-1) ?? document.body;
    let c = document.getElementById("pointer");
    if (!c) {
      c = document.createElement("div"); c.id = "pointer";
      c.style.cssText = "position:fixed;left:0;top:0;width:22px;height:26px;z-index:99;pointer-events:none;background:#fff;clip-path:polygon(0 0,0 76%,22% 60%,40% 98%,56% 91%,39% 55%,70% 54%);margin:0";
    }
    if (c.parentElement !== box) box.append(c);
    const inside = box !== document.body && getComputedStyle(box).transform !== "none" ? box.getBoundingClientRect() : { left: 0, top: 0 };
    c.style.transform = `translate(${(x as number) - inside.left}px,${(y as number) - inside.top}px)`;
  }, [dt, x, y]);
  // A busy computer sometimes has no picture ready; the frame is the same if asked again.
  let jpg: Buffer | null = null;
  for (let i = 0; !jpg; i++) try { jpg = await page.screenshot({ type: "jpeg", quality: 96, animations: "allow", caret: "initial" }); }
  catch (e) { if (i > 20) throw e; await new Promise((r) => setTimeout(r, 300)); }
  if (!ff.stdin.write(jpg)) await new Promise((r) => ff.stdin.once("drain", r));
};
const hold = async (sec: number): Promise<void> => { for (let i = 0; i < Math.round(sec * FPS); i++) await frame(); };
const reach = async (to: Locator, sec = 0.6): Promise<void> => {
  const b = await to.boundingBox();
  if (!b) throw new Error("nothing to point at");
  const x0 = x, y0 = y, x1 = b.x + Math.min(b.width * 0.55, 150), y1 = b.y + b.height * 0.6, k = Math.round(sec * FPS);
  for (let i = 1; i <= k; i++) { const t = i / k, e = t * t * (3 - 2 * t); x = x0 + (x1 - x0) * e; y = y0 + (y1 - y0) * e; await page.mouse.move(x, y); await frame(); }
};
const press = async (to: Locator, sec?: number): Promise<void> => { await reach(to, sec); await page.mouse.down(); await frame(); await frame(); await page.mouse.up(); await frame(); };
const button = (name: string): Locator => page.getByRole("button", { name, exact: true });
const nav = (name: string): Locator => page.locator("nav").getByRole("button", { name, exact: true });
const paste = async (to: Locator, what: string): Promise<void> => { await press(to, 0.45); await page.keyboard.insertText(what); await hold(0.35); };

try {
  const begin = Date.now();
  await page.clock.install({ time: begin });
  // From here on time passes only in frame().
  await page.clock.pauseAt(begin + 1000);
  await page.goto(`${s.url}?wallet=open&pays=1&all=1&lead=7800`);
  for (let i = 0; i < 20 && !(await page.locator("h1").count()); i++) await page.clock.runFor(50);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.clock.runFor(300);
  await hold(2.6);
  await press(nav("Send")); await hold(0.2);
  await paste(page.getByLabel("To", { exact: true }), OTHER); await hold(0.3);
  await press(page.getByLabel("Amount"), 0.4);
  for (const k of "40") { await page.keyboard.type(k); await hold(0.2); }
  await hold(0.4);
  await press(button("Review"), 0.5); await hold(1.3);
  await press(button("Send 40 BHRAM"), 0.6); await hold(3.9);
  await press(button("Play slowly"), 0.6); await hold(7.4);
  await press(nav("Offline"), 0.6); await hold(1.3);
  await press(button("Give"), 0.5); await hold(0.4);
  await paste(page.getByLabel("Their message"), letters("request")); await press(button("Continue"), 0.35); await hold(1.2);
  await press(button("Same number, go on"), 0.4); await hold(0.3);
  await paste(page.getByLabel("Their message"), letters("answer")); await press(button("Continue"), 0.35); await hold(0.6);
  await press(button("Hand it over"), 0.45); await hold(1.2);
  await paste(page.getByLabel("Their message"), letters("receipt")); await press(button("Continue"), 0.35); await hold(1.8);
} finally {
  ff.stdin.end();
  await new Promise((r) => ff.once("close", r));
  await s.close();
}
console.log(`${out}: ${(n / FPS).toFixed(1)} s, ${n} frames`);
