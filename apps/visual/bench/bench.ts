import * as M from "../src/math.ts";
import { Stage, QUALITY } from "../src/stage.ts";
import reliefL from "../assets/relief-l.webp?url";
import reliefS from "../assets/relief-s.webp?url";
import matter from "../assets/matter.webp?url";
const files = { reliefL, reliefS, matter };
const canvas = document.getElementById("c") as HTMLCanvasElement;
Object.assign(window, { M, start: async (q: "high" | "middle" | "low") => {
  await Promise.all(["850 80px Mona", "400 20px Mona"].map((f) => document.fonts.load(f)));
  const s = await Stage.open(canvas, QUALITY[q], files); if (!s) throw new Error("no stage");
  s.size(innerWidth, innerHeight, devicePixelRatio); Object.assign(window, { stage: s }); return true;
} });
