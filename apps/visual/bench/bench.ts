import * as M from "../src/math.ts";
import { Stage, QUALITY } from "../src/stage.ts";
import faceL from "../assets/face-l.webp?url";
import faceS from "../assets/face-s.webp?url";
import body from "../assets/body.webp?url";
import ringsL from "../assets/rings-l.webp?url";
import ringsS from "../assets/rings-s.webp?url";
import ringsBody from "../assets/rings-body.webp?url";
const files = { faceL, faceS, body, ringsL, ringsS, ringsBody };
const canvas = document.getElementById("c") as HTMLCanvasElement;
Object.assign(window, { M, start: async (q: "high" | "middle" | "low") => {
  await Promise.all(["850 80px Mona", "400 20px Mona"].map((f) => document.fonts.load(f)));
  const s = await Stage.open(canvas, QUALITY[q], files); if (!s) throw new Error("no stage");
  s.size(innerWidth, innerHeight, devicePixelRatio); Object.assign(window, { stage: s }); return true;
} });
