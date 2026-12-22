// The life of one note, one function per moment. Each takes its own progress
// from 0 to 1 and returns a full description of the picture. No clock, no
// memory: a page can drive it by scrolling, an app by time.
import { add, apply, chain, clamp, heavy, mix, mix3, move, mul, outward, scale, smooth, span, turn, turnX, turnY, turnZ, unit, type M4, type V3 } from "./math.ts";
import type { Card, Coin, Frame, Item } from "./stage.ts";

export interface View {
  aspect: number;
  /** Where the page puts its words: the object goes to the other side. */
  words: "left" | "below" | "none";
  /** What the reader's hand adds to the coin, in radians. */
  hand?: { yaw: number; pitch: number };
  /** How far the rings have been driven, in turns of the outer one; the page feeds its scrolling in. */
  drive?: number;
}
export type Moment = (t: number, v: View) => Frame;

const DAY: V3 = [.0215, .0228, .0252], DIM: V3 = [.0055, .0058, .0063];
const EDGE_ON = 1.485, TAU = Math.PI * 2;
/** Outer ring with the clock, the signs against it, the scale with it: 3, -2, 1, as three wheels that share one motion. */
export const turns = (d: number): [number, number, number] => [d * TAU, -d * TAU * 2 / 3, d * TAU / 3];
const coinAt = (at: M4, v: View, strike = 1, extra = 0): Coin => ({ kind: "coin", at, strike, turns: turns((v.drive ?? 0) + extra) });
/** The opening angle that shows `size` around the aim at distance `d` within the free part of the picture. */
function open(size: number, d: number, v: View, wide = .56, high = .86): number {
  const w = v.words === "left" ? wide : .94, h = v.words === "below" ? .56 : high;
  return 2 * Math.atan(Math.max(size / h, size / (w * v.aspect)) / d);
}
const place = (v: View, k = 1): [number, number] => v.words === "left" ? [.40 * k, 0] : v.words === "below" ? [0, .36 * k] : [0, 0];
const card = (at: V3, w: number, h: number, light: number, aim: V3 = [0, 0, 0], tint: V3 = [.955, .98, 1.03]): Card => ({ at, aim, size: [w, h], light: mul(tint, light) });
const hand = (v: View, k = 1): M4 => chain(turnX((v.hand?.pitch ?? 0) * k), turnY((v.hand?.yaw ?? 0) * k));
const studio = (key: number, x = 0): Card[] => [
  card([-1.9 + x, 2.5, 3.6], 3.2, 2.6, 7.6 * key), card([3.6, .2, 1.6], 1, 4, 1.8 * key), card([-3.4, -1.4, 1.8], 1, 3, 1.0 * key)];

/** 1. Held. Tossed in, it shows its face, then comes to rest on its edge. Turned by the reader it shows its face again.
    `intro` runs once from 0 to 1 when the page opens. */
export const held = (t: number, v: View, intro = 1): Frame => {
  const tall = v.aspect < 1, back = heavy(span(t, .04, .62)), side = smooth(span(t, .45, .95)), near = smooth(span(t, .60, 1));
  const up = outward(span(intro, 0, .50)), fall = heavy(span(intro, .58, .92)), w = span(intro, .84, 1), wobble = .11 * Math.sin(w * 13) * (1 - w) ** 2 * (w > 0 ? 1 : 0);
  const a = (EDGE_ON * fall + wobble) * (1 - back), spin = (1 - up) * TAU * 1.75;
  const pose = tall ? turnX(-a - spin) : chain(turnZ(-.035 * fall * (1 - back)), turnY(-a), turnX(-spin));
  const y = mix(-3.6, 0, up) + .16 * Math.sin(Math.PI * span(intro, .30, .88));
  return {
    eye: [0, 0, 6], aim: [0, 0, 0], fov: mix(tall ? 2 * Math.atan(1.12 / v.aspect / 6) : open(1.12, 6, { ...v, words: "none" }), open(1.04, 6, v), side), shift: [place(v)[0] * side, place(v)[1] * side],
    cards: [card(mix3(tall ? [.8, 2.6, 4.2] : [1.5, 2.0, 4.4], [-1.9, 2.5, 3.6], Math.max(back, 1 - fall)), mix(tall ? 3.4 : 1.2, 3.2, Math.max(back, 1 - fall)), mix(tall ? 1.3 : 4.4, 2.6, Math.max(back, 1 - fall)), 7.6),
      card(tall ? [.4, -3.4, 1.4] : [-3.4, .6, 1.2], tall ? 4 : 1.2, tall ? 1.2 : 4, mix(4.6, 1.3, back)), card([3.6, .2, 1.6], 1, 4, mix(.8, 1.8, back))],
    around: DAY, exposure: 1.12, glow: .055,
    items: [coinAt(chain(move(0, y, 0), pose, hand(v, back), turnY(.16 * near)), v, 1, -(1 - up) * .2)],
  };
};

const LEAVES = 16, SIDE = .5;
/** The past as one strip of hinged leaves that starts behind the coin and runs away from the reader. */
function past(from: V3, heading: number, bend: number, fold: number, rise: number, halves: number, shrink: number): Item[] {
  const items: Item[] = [], thick = .012 * (1 - .75 * shrink);
  let p = from;
  for (let i = 0; i < LEAVES; i++) {
    const a = heading + bend * i + (i % 2 ? -fold : fold), d: V3 = [Math.cos(a), 0, -Math.sin(a)], mid = add(p, mul(d, SIDE / 2));
    let m = chain(move(mid[0], mid[1], mid[2]), turnY(a));
    if (halves > 0) {                                        // the strip lies straight: fold it, half over half
      m = move((i + .5) * SIDE, 0, 0);
      let at = i, layers = 1;
      for (let k = 0, n = LEAVES / 2; n >= 1; k++, n /= 2) {
        const go = heavy(clamp(halves - k));
        if (at >= n) {
          const hinge: V3 = [n * SIDE, 0, layers * thick * go + .0005];
          m = chain(move(...hinge), turnY(-Math.PI * go), move(-hinge[0], 0, -hinge[2]), m);
          if (go >= 1) at = 2 * n - 1 - at; else break;
        } else if (go < 1) break;
        layers *= 2;
      }
      m = chain(move(...from), turnY(heading), m);
    }
    items.push({ kind: "leaf", at: chain(m, scale(SIDE * .985)), no: i + 1 });
    p = add(add(p, mul(d, SIDE)), [0, rise * SIDE, 0]);
  }
  return items;
}
const TRAIL = { heading: 2.36, bend: .035, fold: .42, rise: .05 };
const GIVEN_AT: V3 = [.62, -.10, .9];

/** 2. Given. It moves on, and its past unfolds behind it. */
export const given: Moment = (t, v) => {
  const go = heavy(span(t, 0, .75)), out = outward(span(t, .12, .95)), pos = mul(GIVEN_AT, go);
  const coin = chain(move(...pos), turnY(mix(.16, -.62, go)), hand(v, 1 - go)), from = apply(coin, [0, 0, -.09]);
  return {
    eye: [mix(0, -.3, go), mix(0, .95, go), 6], aim: [0, mix(0, .02, go), 0], fov: mix(open(1.04, 6, v), open(1.62, 6, v, .62), go), shift: place(v),
    cards: studio(1), around: DAY, exposure: 1.12, glow: .055,
    items: [coinAt(coin, v), ...(t > .02 ? past(from, TRAIL.heading, TRAIL.bend, mix(1.545, TRAIL.fold, out), TRAIL.rise * out, 0, 0) : [])],
  };
};

/** 3. Folded. Half over half, sixteen become one, and it goes into the edge of the coin. */
export const folded: Moment = (t, v) => {
  const flat = smooth(span(t, 0, .22)), halves = 4 * span(t, .24, .74), home = heavy(span(t, .76, .95)), turnEdge = heavy(span(t, .70, .97));
  const coin = chain(move(...mix3(GIVEN_AT, [0, 0, 0], turnEdge)), turnY(mix(-.62, -Math.PI / 2, turnEdge)));
  const from = apply(chain(move(...GIVEN_AT), turnY(-.62)), [0, 0, -.09]);
  let leaves = past(from, mix(TRAIL.heading, 2.44, flat), TRAIL.bend * (1 - flat), TRAIL.fold * (1 - flat), TRAIL.rise * (1 - flat), flat >= 1 ? Math.max(halves, .0001) : 0, home);
  if (home > 0) {
    const first = leaves[0]!, start = first.kind === "leaf" ? apply(first.at, [0, 0, 0]) : from, end = apply(coin, [1, 0, 0]), arc = Math.sin(home * Math.PI);
    leaves = [{ kind: "leaf", at: chain(move(...add(mix3(start, end, home), [0, .5 * arc, .4 * arc])), turnY(mix(2.44 - Math.PI, 0, home)), scale(SIDE * mix(1, .15, home))), no: 1, warm: .25 * arc }];
  }
  return {
    eye: [mix(-.3, 0, turnEdge), mix(.95, 0, turnEdge), 6], aim: [0, mix(.02, 0, turnEdge), 0], fov: mix(open(1.62, 6, v, .62), open(1.12, 6, v), turnEdge), shift: place(v),
    cards: studio(1, mix(0, 2.6, turnEdge)), around: DAY, exposure: 1.12, glow: .055, items: [coinAt(coin, v), ...leaves],
  };
};

export const SEATS = 7, NEEDED = 5;
const seat = (i: number): V3 => { const a = Math.PI * (1.08 - 1.16 * i / (SEATS - 1)); return [1.42 * Math.cos(a), 1.42 * Math.sin(a) + .02, .75]; };
/** The order in which the seats strike; the last two are not needed. */
const ORDER = [1, 4, 2, 6, 3], DEPTH = [0, .07, .16, .28, .45, 1], HITS = [.22, .33, .44, .55, .70];
/** 4. Judged. A blank coin; seven seats; every vote is a strike of the die. The fifth makes it final, and the rings snap into line. */
export const judged: Moment = (t, v) => {
  const turnIn = heavy(span(t, 0, .16));
  let strike = 0, flash = 0, from: V3 = seat(ORDER[0]!), push = 0, done = 0;
  HITS.forEach((h, k) => {
    if (t < h) return;
    const last = k === NEEDED - 1;
    strike = mix(DEPTH[k]!, DEPTH[k + 1]!, outward((t - h) / .035)); done = k + 1;
    flash = Math.exp(-(t - h) * (last ? 13 : 30)) * (last ? 3.4 : 1.5); from = seat(ORDER[k]!); push = Math.exp(-(t - h) * 34) * (last ? .14 : .05);
  });
  const rest = smooth(span(t, .74, .96)), d = unit(from), yaw = -Math.PI / 2 * (1 - turnIn);
  const snap = 1 - outward(span(t, .70, .735)), loose = (1 / 14) * (2 + Math.floor(clamp((t - .16) / .11, 0, 4.9))) * snap;  // a tooth at every strike, home at the last
  const coin: Coin = { ...coinAt(chain(move(0, 0, -push * 1.6), turn(push > 1e-4 ? unit([-d[1], d[0], 0]) : [1, 0, 0], push), turnY(yaw), hand(v, rest)), { ...v, drive: (v.drive ?? 0) * rest }, strike), turns: turns(loose + (v.drive ?? 0) * rest) };
  const lamps: Item[] = Array.from({ length: SEATS }, (_, i) => {
    const n = ORDER.indexOf(i), hit = n >= 0 && n < done, fresh = n === done - 1 ? flash : 0, show = smooth(span(t, .02 + i * .015, .12 + i * .015));
    return { kind: "lamp" as const, at: seat(i), size: .20 + .22 * Math.min(fresh, 2), light: mul([.86, .94, 1.08], show * ((hit ? 3.2 : .34) + fresh * 9)) };
  });
  return {
    eye: [0, 0, 6], aim: [0, .10, 0], fov: open(1.48, 6, v, .54, .84), shift: place(v),
    cards: [card(mix3([from[0] * 1.5, from[1] * 1.5, 2.3], [-1.9, 2.5, 3.6], rest), mix(.8, 3.2, rest), mix(.8, 2.6, rest), mix(done ? 5 + flash * 26 : 1.2, 7.6, rest)), card([3.6, .2, 1.6], 1, 4, mix(.35, 1.8, rest)), card([-3.4, 1.4, 1.2], .8, 3.4, .8)],
    around: mul(DAY, mix(.5, 1, rest)), exposure: 1.12, glow: .06 + .03 * Math.min(flash, 1.5), items: [coin, ...lamps],
  };
};

/** Sent out, received, sent back: where the ring of light is, and how bright. */
function ringAt(t: number, far: number): { radius: number; k: number } { const u = clamp(t) * 2; return { radius: far * (u < 1 ? u : 2 - u), k: smooth(u * 8) * smooth((2 - u) * 8) }; }
/** 5. Dark. No network. Light measures how far the other phone is, then the note changes hands. */
export const dark: Moment = (t, v) => {
  const night = smooth(span(t, 0, .12));
  if (night < 1) return { eye: [0, 0, 6], aim: [0, .10, 0], fov: open(1.48, 6, v, .54, .84), shift: place(v), cards: studio((1 - night) ** 2), around: mul(DAY, (1 - night) ** 2), exposure: 1.12, glow: .055, items: [coinAt(turnY(0), v)] };
  const gap = 2.3, a = -gap / 2, b = gap / 2, first = t < .56, go = heavy(span(t, .62, .88)), wake = smooth(span(t, .13, .2)), arc = Math.sin(go * Math.PI);
  const ring = first ? ringAt(span(t, .16, .52), gap) : { radius: gap * outward(span(t, .56, .70)), k: smooth(span(t, .56, .60)) * (1 - .55 * smooth(span(t, .8, .98))) };
  const lie = (x: number, yaw: number): M4 => chain(move(x, .06, 0), turnY(yaw), turnX(-Math.PI / 2)), glow = (on: number): V3 => mul([.72, .88, 1.1], .20 * on);
  return {
    eye: [0, 3.5, 4.5], aim: [0, 0, .06], fov: open(1.78, 5.7, v, .60, .8), shift: place(v),
    cards: [card([-1.2, 3.4, -3.4], 5, 1, .55 * wake), card([2.8, 1.6, 1.6], 1, 2, .22 * wake)], around: mul(DIM, .7), exposure: 1.15, glow: .10,
    ring: { at: [a, .03, 0], radius: ring.radius, light: mul([.72, .90, 1.22], 2.6 * ring.k) },
    items: [{ kind: "floor", at: chain(move(0, -.02, 0), turnX(-Math.PI / 2), scale(9)) }, { kind: "phone", at: lie(a, .14), glow: glow(1 - go) }, { kind: "phone", at: lie(b, -.14), glow: glow(go) },
      coinAt(chain(move(mix(a, b, go), .10 + .34 * arc, .12), turnZ(-go * TAU), turnX(-Math.PI / 2 + .5 * arc), scale(.19)), v)],
  };
};

/** 6. Copied. Two coins from one. Each says nothing; laid over each other, they name their maker. */
export const copied: Moment = (t, v) => {
  const part = heavy(span(t, .06, .28)), over = heavy(span(t, .28, .46)), join = heavy(span(t, .56, .80)), rise = smooth(span(t, 0, .08));
  const apart = .80 * part * (1 - join), size = mix(.74, mix(.70, 1.02, join), part), yaw = Math.PI * over, back = over > .5, lit = smooth(span(t, .36, .48)), items: Item[] = [];
  for (const s of [-1, 1]) {
    const x = s * apart, at = chain(move(x, 0, s * -.02 * join), turnY(yaw - (back ? Math.PI : 0)), scale(size));
    if (back) items.unshift({ kind: "lamp", at: [x, 0, -.7], size: 1.75 * size, light: mul([.86, .94, 1.08], lit * mix(1.9, 1.25, join)), wide: true });
    items.push(back ? { kind: "sieve", at, share: s < 0 ? "share a" : "share b" } : coinAt(at, v));
    if (part <= 0) break;
  }
  return {
    eye: [0, 0, 7], aim: [0, 0, 0], fov: open(1.62, 7, v, .60, 1.26), shift: place(v),
    cards: [card([-1.9, 2.5, 3.6], 3.2, 2.6, rise * mix(6.6, .75, over)), card([3.6, .2, 1.6], 1, 4, rise * mix(1.4, .5, over))], around: mul(DAY, rise * mix(1, .3, over)), exposure: 1.12, glow: .07, items,
  };
};

export const FACES = ["head", "front", "left", "right", "foot", "back"] as const;
/** 7. Built on. The text of a contract is a flat plate; folded, it is a safe with the money inside. */
export const built: Moment = (t, v) => {
  const s = 1.04, rise = smooth(span(t, 0, .1)), hide = heavy(span(t, .22, .40)), close = heavy(span(t, .40, .74)), a = Math.PI / 2 * close, go = heavy(span(t, .52, .98));
  const world = chain(turnX(.42 * go), turnY(-.62 * go), move(0, 0, s / 2 * close));
  const wall = (axis: V3, hinge: V3, sign: number, off: V3): M4 => chain(move(...hinge), turn(axis, sign * a), move(off[0], off[1], 0)), up = wall([1, 0, 0], [0, s / 2, 0], -1, [0, s / 2, 0]);
  const at: Record<(typeof FACES)[number], M4> = {
    front: move(0, 0, 0), head: up, foot: wall([1, 0, 0], [0, -s / 2, 0], 1, [0, -s / 2, 0]), left: wall([0, 1, 0], [-s / 2, 0, 0], -1, [-s / 2, 0, 0]), right: wall([0, 1, 0], [s / 2, 0, 0], 1, [s / 2, 0, 0]),
    back: chain(up, move(0, s / 2, 0), turn([1, 0, 0], -a), move(0, s / 2, 0)),
  };
  const items: Item[] = FACES.map((f) => ({ kind: "plate" as const, at: chain(world, at[f]), size: [s * .992, s * .992, .02] as const, text: `safe ${f}`, depth: -.5, polish: .9 }));
  if (close < .98) items.push(coinAt(chain(world, move(mix(2.6, 0, hide), mix(.2, 0, hide), -s / 2), turnY(1.2 * (1 - hide)), scale(s * .42)), v));
  return {
    eye: [0, 0, 7], aim: [0, mix(.5, 0, close), 0], fov: open(mix(2.05, .98, smooth(span(t, .48, .86))), 7, v, .60, .88), shift: place(v),
    cards: [card(mix3([-2.6, 3.4, 2.4], [-2.2, 3.2, 3.6], go), 3, 1.8, 7.5 * rise), card([3.8, .8, 2.4], 1.2, 4, 1.9 * rise), card([0, -3.4, 2.4], 4, 1, .7 * rise)], around: mul(DAY, rise), exposure: 1.1, glow: .05, items,
  };
};

/** 8. Final. It rolls to a stop on its own name. */
export const final: Moment = (t, v) => {
  const rise = smooth(span(t, .02, .3)), roll = outward(span(t, .02, .62)), tall = v.aspect < 1, x = mix(-3.4, tall ? 0 : .55, roll), yaw = mix(-1.25, -.26, smooth(span(t, .35, .75)));
  return {
    eye: [-.25, 1.55, 6.4], aim: [tall ? 0 : .1, .58, -.2], fov: open(tall ? 1.32 : 1.72, 6.6, { ...v, words: v.words === "left" ? "none" : v.words }, .9, .84), shift: v.words === "below" ? [0, .30] : [.10, -.06],
    cards: [card([-1.9, 4.1, 2.8], 3, 2.6, 13 * rise, [.5, .8, -.6]), card([.6, 2.4, -5.6], 4.6, 1.2, 2.6 * rise), card([4, 1.8, .6], .7, 3, 1.6 * rise, [.6, 1, -.6])], around: mul(DAY, .8 * rise), exposure: 1.1, glow: .055,
    items: [coinAt(chain(move(x, .985, -.75), turnY(yaw), hand(v, smooth(span(t, .7, 1)) * .5), turnZ((tall ? 0 : .55) - x)), v), { kind: "plate", at: chain(move(0, 0, .12), turnX(-Math.PI / 2)), size: [7.4, 2.775, .12], text: "name", depth: 1.5, polish: .12, fade: rise }],
  };
};

// --- single moments for the apps ----------------------------------------------
/** The coin at rest; `t` lets the light pass once. `veil` darkens it, for private money. */
export const rest = (t: number, v: View, veil = 0): Frame => ({
  eye: [0, 0, 6], aim: [0, 0, 0], fov: open(1.06, 6, { ...v, words: "none" }), cards: studio(mix(1, .10, veil), mix(-3.2, 0, outward(t))), around: mul(DAY, mix(1, .25, veil)), exposure: 1.12, glow: .055,
  items: [coinAt(chain(turnY(.14), hand(v)), v)],
});
/** A payment while it is being confirmed: `votes` of the seven have arrived, `t` runs since the last one. */
export const strikes = (votes: number, t: number, v: View): Frame => {
  const n = clamp(Math.floor(votes), 0, NEEDED); return judged(n === 0 ? .18 : HITS[n - 1]! + (n === NEEDED ? .29 : .10) * clamp(t), v);
};
export const story: readonly Moment[] = [held, given, folded, judged, dark, copied, built, final];
