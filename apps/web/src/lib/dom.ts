// Page building without HTML strings. Text only ever goes in as text, so
// nothing a node or another person sends can become markup.
export type Child = Node | string | null | undefined | false;
type Props = Record<string, unknown>;
const ALLOWED_URL = /^(https:\/\/|\/(?!\/)|#|bhram:|blob:)/;

function apply(el: Element, props?: Props | null): void {
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on")) {
      if (typeof v !== "function") throw new Error("event handlers must be functions");
      el.addEventListener(k.slice(2), v as EventListener);
    } else if (k === "css") for (const [n, x] of Object.entries(v as Record<string, string>)) (el as HTMLElement).style.setProperty(n, x);
    else if (k === "style") throw new Error("no inline style");
    else if ((k === "href" || k === "src") && !ALLOWED_URL.test(String(v))) continue; // javascript: and friends
    else if (k === "value" && "value" in el) (el as HTMLInputElement).value = String(v);
    else el.setAttribute(k, v === true ? "" : String(v));
  }
}

export function put(el: Element, ...kids: Child[]): void {
  el.replaceChildren(...kids.filter((k): k is Node | string => k !== null && k !== undefined && k !== false && k !== ""));
}

export function h<K extends keyof HTMLElementTagNameMap>(tag: K, props?: Props | null, ...kids: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  apply(el, props);
  put(el, ...kids);
  return el;
}

const NS = "http://www.w3.org/2000/svg";
export function svg(tag: string, props?: Props | null, ...kids: Child[]): SVGElement {
  const el = document.createElementNS(NS, tag);
  apply(el, props);
  put(el, ...kids);
  return el;
}

export function byId(id: string): HTMLElement {
  const el = document.getElementById(id);
  if (!el) throw new Error(`#${id} is missing`);
  return el;
}

/** Changes a text only when it is another one, so nothing is read out twice. */
export function text(el: Element, value: string): void { if (el.textContent !== value) el.textContent = value; }
export function show(el: HTMLElement, on: boolean): void { el.hidden = !on; }

let n = 0;
export const uid = (): string => `f${++n}`;

declare global {
  interface Window { trustedTypes?: { createPolicy(name: string, rules: { createScriptURL(u: string): string }): { createScriptURL(u: string): string } } }
}
let policy: { createScriptURL(u: string): string } | null = null;
/** The only way this site turns an address into code: own origin, .js only. */
export function ownScript(url: string | URL): string {
  policy ??= window.trustedTypes?.createPolicy("bhram-url", { createScriptURL: check }) ?? { createScriptURL: check };
  return policy.createScriptURL(String(url));
}
function check(u: string): string {
  const url = new URL(u, location.href);
  if (url.origin !== location.origin || !/\.(js|ts)$/.test(url.pathname)) throw new Error("not our own script");
  return url.href;
}
