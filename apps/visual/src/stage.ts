// Draws one frame. It keeps nothing about time: the same frame description
// always gives the same picture.
import { cross, lens, look, sub, times, undo, unit, type M4, type V3 } from "./math.ts";
import { band, bed, edge, face, plate, slab, under, wheel, type Mesh } from "./mesh.ts";
import * as S from "./shaders.ts";

/** A rectangle of light. The first one is the key and casts the shadows. */
export interface Card { at: V3; aim: V3; size: readonly [number, number]; light: V3; up?: V3 }
/** `turns`: how far each ring has turned with the clock, in radians: outer, signs, scale. */
export interface Coin { kind: "coin"; at: M4; strike: number; warm?: number; turns?: readonly [number, number, number] }
export type Metal = "osmium" | "bismuth" | "antimatter" | "clay";
const METALS: readonly Metal[] = ["osmium", "bismuth", "antimatter", "clay"];
export interface Plate { kind: "plate"; at: M4; size: readonly [number, number, number]; text: string; depth: number; polish?: number; fade?: number }
/** One payment of the past: a thin square leaf, side 1 before scaling. */
export interface Leaf { kind: "leaf"; at: M4; no: number; warm?: number }
export interface Phone { kind: "phone"; at: M4; glow?: V3 }
export interface Floor { kind: "floor"; at: M4; fade?: number }
/** A coin pierced by one of two shares; `share` names a grid made by `pierce`. */
export interface Sieve { kind: "sieve"; at: M4; share: string }
/** A light one can see. Wide: a soft glow, otherwise a point. */
export interface Lamp { kind: "lamp"; at: V3; size: number; light: V3; wide?: boolean }
export type Item = Coin | Plate | Leaf | Phone | Floor | Sieve | Lamp;
export const PHONE = { w: .72, h: 1.5, thick: .075 };
export interface Frame {
  eye: V3; aim: V3; up?: V3; fov: number; shift?: readonly [number, number];
  cards: Card[]; around: V3; items: Item[]; exposure: number; glow: number;
  ring?: { at: V3; radius: number; light: V3 };
}
export interface Quality { name: "high" | "middle" | "low"; density: number; samples: number; rings: number; spokes: number; relief: "l" | "s"; fine: number; glow: number }
export const QUALITY: Record<Quality["name"], Quality> = {
  high: { name: "high", density: 2, samples: 4, rings: 150, spokes: 640, relief: "l", fine: 1, glow: 5 },
  middle: { name: "middle", density: 1.5, samples: 4, rings: 96, spokes: 400, relief: "l", fine: 1, glow: 5 },
  low: { name: "low", density: 1, samples: 2, rings: 60, spokes: 256, relief: "s", fine: .6, glow: 4 },
};
export interface Files { faceL: string; faceS: string; body: string; ringsL: string; ringsS: string; ringsBody: string }

interface Prog { p: WebGLProgram; u: (n: string) => WebGLUniformLocation | null }
interface Shape { vao: WebGLVertexArrayObject; count: number }
interface Target { fb: WebGLFramebuffer; tex: WebGLTexture; w: number; h: number }
type GL = WebGL2RenderingContext;

export class Stage {
  readonly gl: GL;
  private progs = new Map<string, Prog>();
  private shapes = new Map<string, Shape>();
  private texts = new Map<string, WebGLTexture>();
  private face!: WebGLTexture; private faceH!: WebGLTexture; private ring!: WebGLTexture; private ringH!: WebGLTexture; private horA!: WebGLTexture; private horB!: WebGLTexture;
  private none!: WebGLVertexArrayObject;
  private msaa: { fb: WebGLFramebuffer; color: WebGLRenderbuffer; depth: WebGLRenderbuffer } | null = null;
  private scene: Target | null = null; private glows: Target[] = [];
  private w = 0; private h = 0; private seed = 0;
  lost = false; metal: Metal = "osmium";

  readonly canvas: HTMLCanvasElement; readonly q: Quality;
  private constructor(canvas: HTMLCanvasElement, gl: GL, q: Quality) { this.canvas = canvas; this.gl = gl; this.q = q; }

  /** null when this machine cannot do it; the caller then keeps the still picture. */
  static async open(canvas: HTMLCanvasElement, q: Quality, files: Files): Promise<Stage | null> {
    const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, depth: false, stencil: false, powerPreference: "high-performance", preserveDrawingBuffer: false });
    if (!gl || !(gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float"))) return null;
    const s = new Stage(canvas, gl, q);
    const get = async (url: string): Promise<ImageBitmap> => {
      const r = await fetch(url); if (!r.ok) throw new Error(`${url}: ${r.status}`);
      return createImageBitmap(await r.blob(), { colorSpaceConversion: "none", premultiplyAlpha: "none" });
    };
    const large = q.relief === "l" && (gl.getParameter(gl.MAX_TEXTURE_SIZE) as number) >= 8192;
    const [face, body, rings, ringsBody] = await Promise.all([large ? files.faceL : files.faceS, files.body, large ? files.ringsL : files.ringsS, files.ringsBody].map(get));
    s.prepare(face!, body!, rings!, ringsBody!);
    canvas.addEventListener("webglcontextlost", (e) => { e.preventDefault(); s.lost = true; });
    return s;
  }

  private prog(name: string, v: string, f: string): Prog {
    const old = this.progs.get(name); if (old) return old;
    const gl = this.gl, p = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, v], [gl.FRAGMENT_SHADER, f]] as const) {
      const s = gl.createShader(type)!; gl.shaderSource(s, src); gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(`${name}: ${gl.getShaderInfoLog(s)}`);
      gl.attachShader(p, s);
    }
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error(`${name}: ${gl.getProgramInfoLog(p)}`);
    const at = new Map<string, WebGLUniformLocation | null>();
    const made: Prog = { p, u: (n) => { if (!at.has(n)) at.set(n, gl.getUniformLocation(p, n)); return at.get(n)!; } };
    this.progs.set(name, made);
    return made;
  }
  private shape(name: string, make: () => Mesh): Shape {
    const old = this.shapes.get(name); if (old) return old;
    const gl = this.gl, m = make(), vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, m.data, gl.STATIC_DRAW);
    [3, 3, 2].reduce((o, n, i) => { gl.enableVertexAttribArray(i); gl.vertexAttribPointer(i, n, gl.FLOAT, false, 32, o); return o + n * 4; }, 0);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, m.index, gl.STATIC_DRAW);
    gl.bindVertexArray(null);
    const made = { vao, count: m.index.length }; this.shapes.set(name, made); return made;
  }
  private tex(w: number, h: number, inner: number, mips = false): WebGLTexture {
    const gl = this.gl, t = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texStorage2D(gl.TEXTURE_2D, mips ? Math.floor(Math.log2(Math.max(w, h))) + 1 : 1, inner, w, h);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, mips ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return t;
  }
  private into(...t: WebGLTexture[]): WebGLFramebuffer {
    const gl = this.gl, fb = gl.createFramebuffer(); gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    t.forEach((x, i) => gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0 + i, gl.TEXTURE_2D, x, 0));
    gl.drawBuffers(t.map((_, i) => gl.COLOR_ATTACHMENT0 + i));
    if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE && !gl.isContextLost()) throw new Error("this graphics card cannot draw into the texture");
    return fb;
  }
  private bind(p: Prog, name: string, t: WebGLTexture, unitNo: number): void {
    this.gl.activeTexture(this.gl.TEXTURE0 + unitNo); this.gl.bindTexture(this.gl.TEXTURE_2D, t); this.gl.uniform1i(p.u(name), unitNo);
  }
  private show(s: Shape): void { this.gl.bindVertexArray(s.vao); this.gl.drawElements(this.gl.TRIANGLES, s.count, this.gl.UNSIGNED_INT, 0); }
  private full(): void { this.gl.bindVertexArray(this.none); this.gl.drawArrays(this.gl.TRIANGLES, 0, 3); }

  private prepare(face: ImageBitmap, body: ImageBitmap, rings: ImageBitmap, ringsBody: ImageBitmap): void {
    const gl = this.gl; this.none = gl.createVertexArray();
    gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
    const near = gl.getExtension("EXT_texture_filter_anisotropic");
    const grey = (b: ImageBitmap): WebGLTexture => {
      const t = this.tex(b.width, b.height, gl.R8); gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, b.width, b.height, gl.RED, gl.UNSIGNED_BYTE, b); return t;
    };
    gl.disable(gl.DEPTH_TEST); gl.disable(gl.BLEND); gl.disable(gl.CULL_FACE);
    const run = (name: string, frag: string, w: number, h: number, out: WebGLTexture[], ins: [string, WebGLTexture][], rows = 0): void => {
      const p = this.prog(name, S.FLAT_VERT, frag), fb = this.into(...out);
      gl.useProgram(p.p); gl.viewport(0, 0, w, h); ins.forEach(([k, t], i) => this.bind(p, k, t, i)); gl.uniform1f(p.u("uRows"), rows); this.full(); gl.deleteFramebuffer(fb);
    };
    const around = (t: WebGLTexture): void => { gl.bindTexture(gl.TEXTURE_2D, t); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT); };
    const half = (slope: ImageBitmap, bodyOf: ImageBitmap, rows: number): [WebGLTexture, WebGLTexture] => {
      const a = grey(slope), b = grey(bodyOf), w = slope.width, h = slope.height / 2, bw = bodyOf.width, bh = bodyOf.height / rows;
      const skin = this.tex(w, h, gl.RGBA8, true), high = this.tex(bw, bh, gl.RG16F);
      if (rows === 3) { around(skin); around(high); around(b); }
      run("pack", S.PACK_FRAG, w, h, [skin], [["uSlope", a], ["uBody", b]], rows);
      gl.bindTexture(gl.TEXTURE_2D, skin); gl.generateMipmap(gl.TEXTURE_2D);
      if (near) gl.texParameterf(gl.TEXTURE_2D, near.TEXTURE_MAX_ANISOTROPY_EXT, this.q.name === "low" ? 2 : 8);
      run("high", S.HIGH_FRAG, bw, bh, [high], [["uBody", b]], rows);
      gl.deleteTexture(a); gl.deleteTexture(b); slope.close(); bodyOf.close(); return [skin, high];
    };
    [this.face, this.faceH] = half(face, body, 4); [this.ring, this.ringH] = half(rings, ringsBody, 3);
    const z = this.q.name === "low" ? 320 : 640; this.horA = this.tex(z, z, gl.RGBA8); this.horB = this.tex(z, z, gl.RGBA8);
    run("horizon", S.HORIZON_FRAG, z, z, [this.horA, this.horB], [["uHigh", this.faceH]]);
  }

  /** Writing for a plate: white on black, drawn with the page's own fonts. */
  write(id: string, w: number, h: number, draw: (c: CanvasRenderingContext2D) => void): void {
    const gl = this.gl, c = document.createElement("canvas"); c.width = w; c.height = h;
    const x = c.getContext("2d")!; x.fillStyle = "#000"; x.fillRect(0, 0, w, h); x.fillStyle = x.strokeStyle = "#fff"; draw(x);
    const old = this.texts.get(id); if (old) gl.deleteTexture(old);
    const t = this.tex(w, h, gl.R8, true);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, gl.RED, gl.UNSIGNED_BYTE, c); gl.generateMipmap(gl.TEXTURE_2D);
    const near = gl.getExtension("EXT_texture_filter_anisotropic");
    if (near) gl.texParameterf(gl.TEXTURE_2D, near.TEXTURE_MAX_ANISOTROPY_EXT, 8);
    this.texts.set(id, t);
  }
  /** A grid of holes, n by n; 1 is a hole. */
  pierce(id: string, n: number, holes: Uint8Array): void {
    const gl = this.gl, t = this.tex(n, n, gl.R8);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, n, n, gl.RED, gl.UNSIGNED_BYTE, holes.map((x) => x * 255));
    this.texts.set(id, t);
  }
  has(id: string): boolean { return this.texts.has(id); }

  size(cssW: number, cssH: number, ratio: number): void {
    const k = Math.min(ratio, this.q.density), w = Math.max(2, Math.round(cssW * k)), h = Math.max(2, Math.round(cssH * k));
    if (w === this.w && h === this.h) return;
    const gl = this.gl; this.w = this.canvas.width = w; this.h = this.canvas.height = h;
    if (this.msaa) { gl.deleteFramebuffer(this.msaa.fb); gl.deleteRenderbuffer(this.msaa.color); gl.deleteRenderbuffer(this.msaa.depth); }
    for (const t of [this.scene, ...this.glows]) if (t) { gl.deleteFramebuffer(t.fb); gl.deleteTexture(t.tex); }
    const samples = Math.min(this.q.samples, gl.getParameter(gl.MAX_SAMPLES) as number);
    const rb = (f: number): WebGLRenderbuffer => { const r = gl.createRenderbuffer(); gl.bindRenderbuffer(gl.RENDERBUFFER, r); gl.renderbufferStorageMultisample(gl.RENDERBUFFER, samples, f, w, h); return r; };
    const color = rb(gl.RGBA16F), depth = rb(gl.DEPTH_COMPONENT24), fb = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, color); gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
    this.msaa = { fb, color, depth };
    const target = (tw: number, th: number): Target => { const tex = this.tex(tw, th, gl.RGBA16F); return { tex, fb: this.into(tex), w: tw, h: th }; };
    this.scene = target(w, h); this.glows = [];
    for (let i = 0, a = w, b = h; i < this.q.glow; i++) { a = Math.max(2, a >> 1); b = Math.max(2, b >> 1); this.glows.push(target(a, b)); }
  }

  draw(f: Frame): void {
    if (this.lost || !this.msaa || !this.scene) return;
    const gl = this.gl, w = this.w, h = this.h;
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.msaa.fb); gl.viewport(0, 0, w, h);
    gl.clearColor(0, 0, 0, 1); gl.depthMask(true); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST); gl.disable(gl.BLEND); gl.enable(gl.CULL_FACE); gl.cullFace(gl.BACK);
    const view = times(lens(f.fov, w / h, .05, 60, f.shift ?? [0, 0]), look(f.eye, f.aim, f.up ?? [0, 1, 0]));
    const coin = f.items.find((i): i is Coin => i.kind === "coin");
    const vec = (p: Prog, n: string, v: V3): void => gl.uniform3f(p.u(n), v[0], v[1], v[2]);
    const set = new Set<string>();
    const begin = (name: string, v: string, fr: string): Prog => {
      const p = this.prog(name, v, fr); gl.useProgram(p.p);
      if (set.has(name)) return p;
      set.add(name); gl.uniform1f(p.u("uMetal"), METALS.indexOf(this.metal));
      gl.uniformMatrix4fv(p.u("uView"), false, view); vec(p, "uEye", f.eye); vec(p, "uAround", f.around);
      const at: number[] = [], u: number[] = [], wv: number[] = [], i: number[] = [], hh: number[] = [];
      for (let k = 0; k < 3; k++) {
        const c = f.cards[k];
        if (!c) { at.push(0, 9, 0); u.push(1, 0, 0); wv.push(0, 0, 1); i.push(0, 0, 0); hh.push(1, 1); continue; }
        const n = unit(sub(c.aim, c.at)), side = unit(cross(n, c.up ?? (Math.abs(n[1]) > .97 ? [0, 0, 1] : [0, 1, 0]))), top = cross(side, n);
        at.push(...c.at); u.push(...side); wv.push(...top); i.push(...c.light); hh.push(c.size[0] / 2, c.size[1] / 2);
      }
      gl.uniform3fv(p.u("uCardAt"), at); gl.uniform3fv(p.u("uCardU"), u); gl.uniform3fv(p.u("uCardW"), wv); gl.uniform3fv(p.u("uCardI"), i); gl.uniform2fv(p.u("uCardH"), hh);
      const r = f.ring; gl.uniform4f(p.u("uRingAt"), r?.at[0] ?? 0, r?.at[1] ?? 0, r?.at[2] ?? 0, r?.radius ?? 0); vec(p, "uRingI", (r?.light ?? [0, 0, 0]));
      return p;
    };
    const shade = (p: Prog, on: boolean): void => { const c = on ? coin : undefined; gl.uniform1f(p.u("uDiscOn"), c ? 1 : 0); if (c) gl.uniformMatrix4fv(p.u("uDiscInv"), false, undo(c.at)); };
    for (const it of f.items) {
      if (it.kind === "coin") {
        const p = begin("coin", S.COIN_VERT, S.COIN_FRAG);
        gl.uniformMatrix4fv(p.u("uModel"), false, it.at); gl.uniform1f(p.u("uStrike"), it.strike); gl.uniform1f(p.u("uFine"), this.q.fine); gl.uniform1f(p.u("uWarm"), it.warm ?? 0); shade(p, false);
        const t = it.turns ?? [0, 0, 0]; gl.uniform3f(p.u("uTurn"), t[0], t[1], t[2]);
        this.bind(p, "uFaceH", this.faceH, 0); this.bind(p, "uFace", this.face, 1); this.bind(p, "uHorA", this.horA, 2); this.bind(p, "uHorB", this.horB, 3); this.bind(p, "uRing", this.ring, 4); this.bind(p, "uRingH", this.ringH, 5);
        const { rings, spokes } = this.q, part = (n: number, s: Shape): void => { gl.uniform1f(p.u("uPart"), n); this.show(s); };
        gl.enable(gl.SAMPLE_ALPHA_TO_COVERAGE); part(0, this.shape("face", () => face(rings, spokes))); gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
        S.RINGS.forEach(([a, b], i) => part(3 + i, this.shape(`ring ${i}`, () => band(a - .002, b + .002, Math.round(rings / 5), spokes))));
        part(6, this.shape("bed", () => bed(.62, .96, 160))); part(1, this.shape("under", () => under(270))); part(2, this.shape("edge", () => edge(this.q.name === "low" ? 4 : 6)));
      } else if (it.kind === "leaf") {
        const p = begin("leaf", S.PLATE_VERT, S.LEAF_FRAG);
        gl.uniformMatrix4fv(p.u("uModel"), false, it.at); gl.uniform1f(p.u("uNo"), it.no); gl.uniform1f(p.u("uFine"), this.q.fine); gl.uniform1f(p.u("uWarm"), it.warm ?? 0);
        shade(p, true);
        this.show(this.shape("leaf", () => plate(1, 1, .010, true)));
      } else if (it.kind === "phone" || it.kind === "floor" || it.kind === "sieve") {
        const p = begin("thing", S.PLATE_VERT, S.THING_FRAG);
        gl.uniformMatrix4fv(p.u("uModel"), false, it.at); gl.uniform1f(p.u("uWhat"), it.kind === "phone" ? 0 : it.kind === "floor" ? 1 : 2); gl.uniform1f(p.u("uFine"), this.q.fine);
        gl.uniform1f(p.u("uFade"), it.kind === "floor" ? it.fade ?? 1 : 1); vec(p, "uGlow", (it.kind === "phone" ? it.glow ?? [0, 0, 0] : [0, 0, 0]));
        shade(p, it.kind === "floor");
        this.bind(p, "uText", it.kind === "sieve" ? this.texts.get(it.share)! : this.horA, 0);
        if (it.kind === "sieve") gl.enable(gl.SAMPLE_ALPHA_TO_COVERAGE);
        this.show(it.kind === "phone" ? this.shape("phone", () => slab(PHONE.w, PHONE.h, PHONE.thick, .115)) : it.kind === "floor" ? this.shape("floor", () => plate(1, 1, .001)) : this.shape("wheel", () => wheel(220, .05)));
        gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
      } else if (it.kind === "lamp") {
        const p = this.prog("lamp", S.LAMP_VERT, S.LAMP_FRAG), z = unit(sub(f.eye, f.aim)), r = unit(cross(f.up ?? [0, 1, 0], z)), u = cross(z, r); gl.useProgram(p.p);
        gl.uniformMatrix4fv(p.u("uView"), false, view); vec(p, "uAt", it.at); vec(p, "uRight", r); vec(p, "uUp", u);
        gl.uniform1f(p.u("uSize"), it.size); vec(p, "uI", it.light); gl.uniform1f(p.u("uWide"), it.wide ? 1 : 0);
        gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE); gl.depthMask(false); gl.disable(gl.CULL_FACE); gl.bindVertexArray(this.none); gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
        gl.enable(gl.CULL_FACE); gl.depthMask(true); gl.disable(gl.BLEND);
      } else {
        const t = this.texts.get(it.text); if (!t) continue;
        const p = begin("plate", S.PLATE_VERT, S.PLATE_FRAG), [pw, ph, thick] = it.size;
        gl.uniformMatrix4fv(p.u("uModel"), false, it.at); gl.uniform2f(p.u("uSize"), pw, ph); gl.uniform1f(p.u("uDepth"), it.depth); gl.uniform1f(p.u("uPolish"), it.polish ?? .5); gl.uniform1f(p.u("uFade"), it.fade ?? 1); gl.uniform1f(p.u("uFine"), this.q.fine);
        shade(p, true);
        this.bind(p, "uText", t, 0);
        this.show(this.shape(`plate ${it.size.join(" ")}`, () => plate(pw, ph, thick)));
      }
    }
    // to one sample, then the glare of the lens, then to the screen
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, this.msaa.fb); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, this.scene.fb);
    gl.blitFramebuffer(0, 0, w, h, 0, 0, w, h, gl.COLOR_BUFFER_BIT, gl.NEAREST);
    gl.disable(gl.DEPTH_TEST); gl.disable(gl.CULL_FACE);
    let from = this.scene;
    const down = this.prog("down", S.FLAT_VERT, S.DOWN_FRAG); gl.useProgram(down.p);
    this.glows.forEach((t, i) => { gl.bindFramebuffer(gl.FRAMEBUFFER, t.fb); gl.viewport(0, 0, t.w, t.h); gl.uniform1f(down.u("uFirst"), i ? 0 : 1); this.bind(down, "uTex", from.tex, 0); this.full(); from = t; });
    const up = this.prog("up", S.FLAT_VERT, S.UP_FRAG); gl.useProgram(up.p); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE);
    for (let i = this.glows.length - 1; i > 0; i--) { const t = this.glows[i - 1]!; gl.bindFramebuffer(gl.FRAMEBUFFER, t.fb); gl.viewport(0, 0, t.w, t.h); this.bind(up, "uTex", this.glows[i]!.tex, 0); this.full(); }
    gl.disable(gl.BLEND);
    const end = this.prog("final", S.FLAT_VERT, S.FINAL_FRAG); gl.useProgram(end.p);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null); gl.viewport(0, 0, w, h);
    this.bind(end, "uTex", this.scene.tex, 0); this.bind(end, "uGlow", this.glows[0]!.tex, 1);
    this.seed = (this.seed + .137) % 1;
    gl.uniform1f(end.u("uExpose"), f.exposure); gl.uniform1f(end.u("uGlowK"), f.glow); gl.uniform1f(end.u("uSeed"), this.seed); this.full();
  }
  close(): void { this.gl.getExtension("WEBGL_lose_context")?.loseContext(); this.lost = true; }
}
