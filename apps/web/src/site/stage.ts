// The coin on the start page: one drawing surface behind the text. The coin
// is tossed in, comes to rest, and then follows the reader: its rings turn
// against each other while the figure stands still. It draws only while
// something moves. Without WebGL 2, or when the reader wants no motion, the
// page keeps its still pictures.

/** One pose of the coin. Lengths in CSS pixels, turns in radians, ring turns in degrees (clockwise). */
interface Pose {
  x: number; y: number; r: number; yaw: number; pitch: number; roll: number;
  words: number; walls: number; sky: number;
  light: number; rim: number; spot: number; spotY: number; spotR: number; law: number; span: number;
}
interface Key { at: number; pose: Pose; linear?: boolean; arc?: number }
const REST: Pose = { x: 0, y: 0, r: 1, yaw: 0, pitch: 0, roll: 0, words: 0, walls: 0, sky: 0, light: 1, rim: 1, spot: 0, spotY: 0, spotR: 1, law: 0, span: 40 };
/** Where each law stands on the outer ring: its middle and half its length, in degrees from the top. */
const LAWS = [[1, 50], [113, 61], [213, 36], [280, 27]] as const;
const TAU = Math.PI * 2, THICK = .05, EDGE = .982, SIDES = 288;

const VERTEX = `#version 300 es
in vec3 p; uniform vec2 view; uniform vec3 put; uniform mat3 turn; uniform float part; out vec3 q; out vec2 uv;
void main() {
  q = p; uv = vec2(part < 0. ? -p.x : p.x, p.y);
  vec3 w = turn * p; float far = (5. - w.z) / 5.;
  vec2 at = (put.xy * far + put.z * vec2(w.x, -w.y)) / view * 2. - far;
  gl_Position = vec4(at.x, -at.y, -w.z * .1 * far, far);
}`;
const PIXEL = `#version 300 es
precision highp float;
in vec3 q; in vec2 uv; out vec4 color;
uniform sampler2D still, rings; uniform mat3 turn; uniform float part, light, rim; uniform vec3 wheels; uniform vec3 spot; uniform vec2 law;
const vec3 L = vec3(-.33, .66, .67), GOLD = vec3(.86, .70, .44);
vec2 at(vec2 p) { return vec2(p.x, -p.y) * .5 + .5; }
float grey(vec2 p) { return dot(textureLod(still, at(p), 2.).rgb, vec3(.33)); }
void main() {
  if (part == 0.) { // the milled edge
    float a = atan(q.y, q.x), teeth = sin(a * 180.), fine = 1. - smoothstep(.35, 1.2, fwidth(a) * 180.);
    vec3 n = normalize(turn * vec3(cos(a) - .55 * teeth * fine * sin(a), sin(a) + .55 * teeth * fine * cos(a), 0.));
    float band = smoothstep(1., .72, abs(q.z) / ${THICK.toFixed(3)});
    float s = .10 + .55 * max(dot(n, L), 0.) + 1.5 * pow(max(dot(n, normalize(L + vec3(0, 0, 1))), 0.), 18.) + .22 * pow(1. - abs(n.z), 3.);
    color = vec4(GOLD * s * mix(1.25, .8, band) * max(light, rim * .8), 1.); return;
  }
  vec2 p = uv; float r = length(p);
  vec4 top = texture(still, at(p));
  float deg = r > .897 ? wheels.x : r > .803 ? wheels.y : wheels.z, c = cos(deg), s = sin(deg);
  mat2 back = mat2(c, s, -s, c); // where this point was before the ring turned
  vec2 o = back * p;
  vec4 ring = textureGrad(rings, at(o), back * dFdx(p) * vec2(.5, -.5), back * dFdy(p) * vec2(.5, -.5));
  float from = degrees(abs(atan(p.x, p.y))), near = 1. - smoothstep(law.y, law.y + 9., from), outer = step(.897, r);
  ring.rgb *= mix(1., mix(.62, mix(.5, 1.55, near), outer), law.x);
  top.rgb *= mix(1., .86, law.x);
  vec4 sum = top + ring * (1. - top.a);
  if (sum.a < .01) discard;
  // At rest this is the coin's own picture. Turning lets light run over the relief.
  vec3 flat_ = turn * vec3(0, 0, part); float away = 1. - abs(flat_.z), moving = smoothstep(.004, .16, away), e = .004;
  vec3 bump = vec3((grey(p - vec2(e, 0)) - grey(p + vec2(e, 0))) * part, grey(p - vec2(0, e)) - grey(p + vec2(0, e)), .32);
  vec3 n = normalize(turn * vec3(bump.xy, bump.z * part)), H = normalize(L + vec3(0, 0, 1));
  float shine = pow(max(dot(n, H), 0.), 22.) * 1.5, day = .30 + .95 * max(dot(flat_, L) / .67 * .72, 0.);
  sum.rgb *= mix(1., day, moving); sum.rgb += sum.rgb * (GOLD + .25) * shine * 1.7 * moving;
  float lit = mix(1., 1. - smoothstep(spot.y * .38, spot.y, distance(p, vec2(0, spot.x))), spot.z);
  sum.rgb *= mix(light, max(light, rim), smoothstep(.945, .965, r)) * lit;
  color = sum;
}`;

const mix = (a: number, b: number, t: number): number => a + (b - a) * t;
const smooth = (t: number): number => t * t * (3 - 2 * t);
function between(a: Pose, b: Pose, t: number): Pose {
  const out = { ...a };
  for (const k of Object.keys(out) as (keyof Pose)[]) out[k] = mix(a[k], b[k], t);
  return out;
}
export function poseAt(keys: readonly Key[], at: number): Pose {
  const next = keys.findIndex((k) => k.at > at);
  if (next === 0) return keys[0]!.pose;
  if (next < 0) return keys[keys.length - 1]!.pose;
  const a = keys[next - 1]!, b = keys[next]!, raw = (at - a.at) / (b.at - a.at), t = b.linear ? raw : smooth(raw), pose = between(a.pose, b.pose, t);
  pose.y -= (b.arc ?? 0) * Math.sin(Math.PI * t);
  return pose;
}

/** Every pose along the page, measured from the page itself. */
function plan(vw: number, vh: number): { keys: Key[]; laws: { top: number; step: number } } {
  const box = (q: string): { x: number; y: number; w: number; h: number } => { const b = document.querySelector(q)!.getBoundingClientRect(); return { x: b.left, y: b.top + scrollY, w: b.width, h: b.height }; };
  const wide = vw > 860, hero = box("#coin"), laws = box("#laws"), dark = box("#dark"), hood = box("#hood"), rest = box("#coin-rest"), end = document.documentElement.scrollHeight - vh;
  const keys: Key[] = [{ at: 0, pose: { ...REST, x: hero.x + hero.w / 2, y: hero.y + hero.h / 2, r: hero.w / 2 } }];

  // The laws: the outer ring brings each one to the top, its neighbours run the other way.
  const r = wide ? Math.min(vh * .55, vw * .33) : Math.min(vw * .66, vh * .42), step = (laws.h - vh) / LAWS.length;
  const near: Pose = { ...REST, x: wide ? vw * .72 : vw / 2, y: wide ? vh * .1 + r : vh * .11 + r, r, yaw: wide ? -.16 : 0, pitch: wide ? .07 : 0, law: 1, spot: wide ? .4 : .94, spotY: wide ? .5 : .8, spotR: wide ? 1.9 : 1.5 };
  LAWS.forEach(([middle, half], i) => {
    const pose = { ...near, words: -middle, walls: middle * .8, sky: -middle * .62, span: half };
    keys.push({ at: laws.y + (i + .12) * step - (i === 0 ? .12 * step : 0), pose }, { at: laws.y + (i + .74) * step, pose });
  });

  // No signal: the coin crosses from one phone to the other in the dark.
  const pinned = (q: string): { x: number; y: number; w: number } => { const b = box(q), pin = box("#dark .pin"); return { x: b.x + b.w / 2, y: b.y - pin.y + b.h / 2, w: b.w }; };
  const a = pinned("#dark .phones .from"), b = pinned("#dark .phones .to"), way = dark.h - vh;
  const small: Pose = { ...REST, r: a.w * .36, light: .5, rim: 1, words: -360, walls: 360 * .8, sky: -360 * .62 };
  keys.push({ at: dark.y - vh * .05, pose: { ...small, x: a.x, y: a.y, yaw: TAU } }, { at: dark.y + way * .22, pose: { ...small, x: a.x, y: a.y, yaw: TAU } },
    { at: dark.y + way * .74, arc: vh * (wide ? .16 : .05), pose: { ...small, x: b.x, y: b.y, yaw: TAU * 2, light: 1 } }, { at: dark.y + way, pose: { ...small, x: b.x, y: b.y, yaw: TAU * 2, light: 1 } });

  // The hood: so close that only its emptiness is left.
  const big = wide ? Math.min(vh * 1.3, vw * .8) : vw * 1.25, close: Pose = { ...REST, x: wide ? vw * .73 : vw / 2, y: (wide ? vh * .5 : vh * .25) + big * .5, r: big, yaw: TAU * 2, words: -400, walls: 330, sky: -260, spot: 1, spotY: .46, spotR: wide ? .56 : .45 };
  const nearer = { ...close, r: big * 1.16, y: close.y + big * .16 * .5, words: -440, walls: 370, sky: -300 }, out = hood.y + hood.h - vh;
  keys.push({ at: hood.y, pose: close }, { at: out, pose: nearer, linear: true }, { at: out + vh * .7, pose: { ...nearer, y: nearer.y - vh * .7, light: 0, rim: 0 }, linear: true });

  // Away while the reader reads. It comes back for the last word.
  const start = Math.min(end - 2, rest.y - vh), home = Math.max(start + 1, Math.min(end - 1, rest.y + rest.h / 2 - vh * .56));
  const last: Pose = { ...REST, x: rest.x + rest.w / 2, y: rest.y + rest.h / 2 - home, r: rest.w / 2 };
  keys.push({ at: out + vh * .7 + 1, pose: { ...last, light: 0, rim: 0 } }, { at: start - 1, pose: { ...last, light: 0, rim: 0 } },
    { at: start, pose: { ...last, y: last.y + home - start, yaw: -TAU, words: 150, walls: -190, sky: 120 } }, { at: home, pose: last, linear: true }, { at: end, pose: { ...last, y: last.y - (end - home) }, linear: true });
  return { keys: keys.sort((m, n) => m.at - n.at), laws: { top: laws.y, step } };
}

function turned(yaw: number, pitch: number, roll: number): Float32Array {
  const [cy, sy, cx, sx, cz, sz] = [Math.cos(yaw), Math.sin(yaw), Math.cos(pitch), Math.sin(pitch), Math.cos(roll), Math.sin(roll)] as [number, number, number, number, number, number];
  return new Float32Array([cy * cz + sy * sx * sz, cx * sz, -sy * cz + cy * sx * sz, -cy * sz + sy * sx * cz, cx * cz, sy * sz + cy * sx * cz, sy * cx, -sx, cy * cx]);
}
/** Both faces and the edge, as triangles. */
function shape(): { points: Float32Array; face: number; edge: number } {
  const quad = (z: number): number[] => [-1, -1, z, 1, -1, z, 1, 1, z, -1, -1, z, 1, 1, z, -1, 1, z], edge: number[] = [];
  for (let i = 0; i < SIDES; i++) {
    const [a, b] = [i / SIDES * TAU, (i + 1) / SIDES * TAU] as const, p = (t: number, z: number): number[] => [Math.cos(t) * EDGE, Math.sin(t) * EDGE, z];
    edge.push(...p(a, -THICK), ...p(b, -THICK), ...p(b, THICK), ...p(a, -THICK), ...p(b, THICK), ...p(a, THICK));
  }
  return { points: new Float32Array([...quad(THICK), ...quad(-THICK), ...edge]), face: 6, edge: SIDES * 6 };
}

const picture = async (url: string): Promise<ImageBitmap> => { const r = await fetch(url); if (!r.ok) throw new Error(`${url}: ${r.status}`); return createImageBitmap(await r.blob(), { premultiplyAlpha: "premultiply" }); };

/** Starts the stage. False: this browser cannot, or the reader wants no motion. `lost` runs if it stops later. */
export function startStage(canvas: HTMLCanvasElement, onLaw: (i: number) => void, lost: () => void): boolean {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return false;
  const gl = canvas.getContext("webgl2", { alpha: true, antialias: true, premultipliedAlpha: true, powerPreference: "low-power" });
  if (!gl) return false;
  const compile = (type: number, source: string): WebGLShader => { const s = gl.createShader(type)!; gl.shaderSource(s, source); gl.compileShader(s); return s; };
  const program = gl.createProgram()!;
  gl.attachShader(program, compile(gl.VERTEX_SHADER, VERTEX)); gl.attachShader(program, compile(gl.FRAGMENT_SHADER, PIXEL)); gl.bindAttribLocation(program, 0, "p"); gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return false;
  gl.useProgram(program);
  const at = (n: string): WebGLUniformLocation | null => gl.getUniformLocation(program, n);
  const u = { view: at("view"), put: at("put"), turn: at("turn"), part: at("part"), light: at("light"), rim: at("rim"), wheels: at("wheels"), spot: at("spot"), law: at("law") };
  gl.uniform1i(at("still"), 0); gl.uniform1i(at("rings"), 1);
  const { points, face, edge } = shape();
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, points, gl.STATIC_DRAW); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  gl.enable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  let vw = 1, vh = 1, scene: ReturnType<typeof plan> | null = null, shown = scrollY, before = 0, tossed = -1, law = -1, asked = 0, stopped = false;
  const hand = { yaw: 0, pitch: 0, speed: 0, held: false, lookX: 0, lookY: 0, x: 0, y: 0 };
  const measure = (): void => {
    vw = canvas.clientWidth; vh = canvas.clientHeight;
    const dpr = Math.min(devicePixelRatio, 2, Math.sqrt(3.2e6 / (vw * vh)));
    canvas.width = Math.round(vw * dpr); canvas.height = Math.round(vh * dpr); gl.viewport(0, 0, canvas.width, canvas.height);
    scene = plan(vw, vh); wake();
  };
  const wake = (): void => { if (!asked && !stopped) { before = performance.now(); asked = requestAnimationFrame(draw); } };

  function draw(now: number): void {
    asked = 0;
    if (!scene || stopped) return;
    const dt = Math.min(.05, (now - before) / 1000); before = now;
    shown += (scrollY - shown) * (1 - Math.exp(-dt * 13));
    if (Math.abs(scrollY - shown) < .3) shown = scrollY;
    const pose = poseAt(scene.keys, shown), here = Math.max(0, Math.min(LAWS.length - 1, Math.floor((shown - scene.laws.top) / scene.laws.step)));
    if (here !== law) onLaw(law = here);

    // The toss: up from below, tumbling, slower and slower, a last small wobble, still.
    let busy = shown !== scrollY || hand.held;
    if (tossed < 0) tossed = now;
    const t = (now - tossed) / 2900;
    if (t < 1) {
      busy = true;
      const left = (1 - t) ** 3, high = Math.sin(Math.min(1, t * 1.5) * Math.PI) * .16, wobble = Math.sin(t * 26) * .2 * Math.max(0, 1 - t) ** 2 * smooth(Math.min(1, t * 2));
      pose.y += vh * (left * 1.05 - high * (1 - t)); pose.r *= mix(1, .62, left); pose.pitch += left * TAU * 3.5 + wobble; pose.yaw += left * 1.1 + wobble * .7; pose.roll -= left * .5;
      pose.words += 78 * left; pose.walls -= 104 * left; pose.sky += 62 * left;
    }
    // In the reader's hand it turns with weight, then finds its face again.
    if (!hand.held) {
      const home = Math.round(hand.yaw / Math.PI) * Math.PI;
      hand.speed += ((home - hand.yaw) * 16 * (Math.abs(hand.speed) < 7 ? 1 : 0) - hand.speed * 1.9) * dt; hand.yaw += hand.speed * dt;
      if (Math.abs(hand.speed) > .004 || Math.abs(home - hand.yaw) > .002) busy = true; else { hand.yaw = home % TAU; hand.speed = 0; }
    }
    const follow = 1 - Math.exp(-dt * 5), dx = hand.lookX * .11 - hand.x, dy = hand.lookY * .08 - hand.y;
    hand.x += dx * follow; hand.y += dy * follow; if (Math.abs(dx) + Math.abs(dy) > .0008) busy = true;

    gl!.clearColor(0, 0, 0, 0); gl!.clear(gl!.COLOR_BUFFER_BIT | gl!.DEPTH_BUFFER_BIT);
    const reach = pose.r * 1.2;
    if (pose.light + pose.rim > .01 && pose.y > -reach && pose.y < vh + reach) {
      const rad = Math.PI / 180;
      gl!.uniform2f(u.view, vw, vh); gl!.uniform3f(u.put, pose.x, pose.y, pose.r);
      const turn = turned(pose.yaw + hand.yaw + hand.x, pose.pitch + hand.y, pose.roll);
      gl!.uniformMatrix3fv(u.turn, false, turn); gl!.uniform1f(u.light, pose.light); gl!.uniform1f(u.rim, pose.rim);
      gl!.uniform3f(u.wheels, pose.words * rad, pose.walls * rad, pose.sky * rad); gl!.uniform3f(u.spot, pose.spotY, pose.spotR, pose.spot); gl!.uniform2f(u.law, pose.law, pose.span);
      gl!.uniform1f(u.part, 0); gl!.drawArrays(gl!.TRIANGLES, 2 * face, edge);
      // Only the face that looks at the reader.
      const front = turn[8]! * 5 > THICK ? 1 : -1;
      gl!.uniform1f(u.part, front); gl!.drawArrays(gl!.TRIANGLES, front > 0 ? 0 : face, face);
    }
    if (busy) wake();
  }

  const size = innerWidth * Math.min(devicePixelRatio, 2) > 1000 ? 1920 : 1024;
  const stop = (): void => { if (stopped) return; stopped = true; cancelAnimationFrame(asked); sizes.disconnect(); lost(); };
  const sizes = new ResizeObserver(measure);
  canvas.addEventListener("webglcontextlost", stop);
  void Promise.all(["still", "rings"].map((n) => picture(`/coin-${n}-${size}.webp`))).then((pictures) => {
    const soft = gl.getExtension("EXT_texture_filter_anisotropic");
    pictures.forEach((bitmap, i) => {
      gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, bitmap); gl.generateMipmap(gl.TEXTURE_2D); bitmap.close();
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      if (soft) gl.texParameterf(gl.TEXTURE_2D, soft.TEXTURE_MAX_ANISOTROPY_EXT, 8);
    });
    if (scrollY > innerHeight / 2) tossed = -1e6; // a reader who returns to the middle of the page
    sizes.observe(canvas); sizes.observe(document.body);
    addEventListener("scroll", wake, { passive: true });
    addEventListener("pointermove", (e: PointerEvent) => {
      if (hand.held) { const move = e.movementX / 170; hand.yaw += move; hand.speed = mix(hand.speed, move * 60, .5); wake(); }
      else if (e.pointerType === "mouse") { hand.lookX = e.clientX / vw * 2 - 1; hand.lookY = e.clientY / vh * 2 - 1; wake(); }
    }, { passive: true });
    for (const f of document.querySelectorAll<HTMLElement>("figure.coin")) f.addEventListener("pointerdown", (e) => { if (e.button === 0) { hand.held = true; hand.speed = 0; f.setPointerCapture(e.pointerId); wake(); } });
    for (const n of ["pointerup", "pointercancel"]) addEventListener(n, () => { hand.held = false; wake(); });
  }).catch(stop);
  return true;
}
