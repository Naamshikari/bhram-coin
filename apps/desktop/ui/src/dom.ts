// Small helpers for building the page. Text always goes in as text.
type Child = Node | string | null | undefined | false;
type Props = Record<string, unknown>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K, props?: Props | null, ...kids: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  apply(el, props);
  put(el, ...kids);
  return el;
}

const NS = "http://www.w3.org/2000/svg";
export function s(tag: string, props?: Props | null, ...kids: Child[]): SVGElement {
  const el = document.createElementNS(NS, tag);
  apply(el, props);
  put(el, ...kids);
  return el;
}

function apply(el: Element, props?: Props | null): void {
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on") && typeof v === "function")
      el.addEventListener(k.slice(2), v as EventListener);
    else el.setAttribute(k === "class" ? "class" : k, v === true ? "" : String(v));
  }
}

export function put(el: Element, ...kids: Child[]): void {
  el.replaceChildren(...kids.filter((k): k is Node | string => k !== null && k !== undefined && k !== false));
}

/** Set text only when it changed, so screen readers are not re-triggered. */
export function text(el: Element, value: string): void {
  if (el.textContent !== value) el.textContent = value;
}
export function show(el: HTMLElement, on: boolean): void {
  if (el.hidden === on) el.hidden = !on;
}

let ids = 0;
export const uid = (p: string): string => `${p}-${++ids}`;

const PATHS: Record<string, string> = {
  home: "M4 10.5 12 4l8 6.5V20h-5.5v-5h-5v5H4z",
  send: "M7 17 17 7M9 7h8v8",
  receive: "M17 7 7 17M15 17H7V9",
  history: "M12 7v5l3 2M4.5 12a7.5 7.5 0 1 0 2.4-5.5M4.5 4.5v3h3",
  earn: "M5 19V11M12 19V5M19 19v-6",
  node: "M12 9V5M9.4 13.5 6 15.5M14.6 13.5 18 15.5M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 5.2a1.6 1.6 0 1 0 0-3.2 1.6 1.6 0 0 0 0 3.2ZM4.7 18a1.6 1.6 0 1 0 0-3.2 1.6 1.6 0 0 0 0 3.2ZM19.3 18a1.6 1.6 0 1 0 0-3.2 1.6 1.6 0 0 0 0 3.2Z",
  private: "M4 12s3-5.5 8-5.5c1.3 0 2.5.4 3.5.9M20 12s-3 5.500-8 5.500c-1.300 0-2.500-.4-3.500-.9M5 19 19 5",
  offline: "M4 8.500h16v9H4zM12 15.300a2.300 2.300 0 1 0 0-4.600 2.300 2.300 0 0 0 0 4.600ZM7 11v.01M17 15v.01",
  budgets: "M12 4a8 8 0 1 0 8 8h-8zM15 3.600A8 8 0 0 1 20.400 9H15z",
  zones: "M8 13.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9ZM16 19.500a4.500 4.500 0 1 0 0-9 4.500 4.500 0 0 0 0 9Z",
  safe: "M4.500 5h15v13h-15zM7 18v2M17 18v2M12 14.500a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 8.500v-1",
  programs: "M4 7h9M17 7h3M4 17h3M11 17h9M15 9.2a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4ZM9 19.2a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4Z",
  settings: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6ZM12 3v2.2M12 18.8V21M3 12h2.2M18.8 12H21M5.6 5.6l1.6 1.6M16.8 16.8l1.6 1.6M5.6 18.4l1.6-1.6M16.8 7.2l1.6-1.6",
  lock: "M6.5 11h11v8.5h-11zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
  check: "m5 12.5 4.5 4.5L19 7.5",
  close: "M6 6l12 12M18 6 6 18",
  coin: "M12 20a8 8 0 1 0 0-16 8 8 0 0 0 0 16ZM12 12h.01",
  sun: "M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8ZM12 2.5V5M12 19v2.500M2.500 12H5M19 12h2.500M5.300 5.300 7 7M17 17l1.700 1.700M5.300 18.700 7 17M17 7l1.700-1.700",
  pillar: "M5.500 20.500h13M5.500 3.500h13M7 6h10M8.500 6v14.500M15.500 6v14.500M12 8.500v9.500",
  back: "M14 6l-6 6 6 6",
};
export function icon(name: string): SVGElement {
  return s("svg", { class: "icon", viewBox: "0 0 24 24", "aria-hidden": "true" },
    s("path", { d: PATHS[name] ?? "" }));
}

/**
 * The coin's milled edge, used everywhere the app reports progress.
 * Ticks turn gold as history is checked or a payment is approved.
 */
export interface Edge { el: SVGElement; set(progress: number | null, state?: string): void }
export function edge(size: number, ticks: number, label: string): Edge {
  const c = size / 2, outer = c - 1, inner = outer - Math.max(4, size * 0.028);
  const marks: SVGElement[] = [];
  for (let i = 0; i < ticks; i++) {
    const a = (i / ticks) * Math.PI * 2 - Math.PI / 2;
    marks.push(s("line", {
      x1: (c + Math.cos(a) * inner).toFixed(2), y1: (c + Math.sin(a) * inner).toFixed(2),
      x2: (c + Math.cos(a) * outer).toFixed(2), y2: (c + Math.sin(a) * outer).toFixed(2),
      style: `--i:${(i / ticks).toFixed(3)}`,
    }));
  }
  const el = s("svg", { class: "edge", viewBox: `0 0 ${size} ${size}`, role: "img", "aria-label": label }, ...marks);
  return {
    el,
    set(progress, state = "") {
      const lit = progress === null ? 0 : Math.floor(progress * ticks + 1e-9);
      marks.forEach((m, i) => m.classList.toggle("on", i < lit));
      el.classList.toggle("waiting", progress === null);
      el.dataset["state"] = state;
    },
  };
}
