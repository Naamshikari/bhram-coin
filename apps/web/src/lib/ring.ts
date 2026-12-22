import { svg } from "./dom.ts";

/** 369 marks, one per million coins. The first `lit` are gold. */
export function ring(lit: number, total = 369): SVGElement {
  const g: SVGElement[] = [];
  for (let i = 0; i < total; i++) {
    const a = (i / total) * Math.PI * 2 - Math.PI / 2, c = Math.cos(a), s = Math.sin(a);
    g.push(svg("line", { x1: (500 + c * 484).toFixed(2), y1: (500 + s * 484).toFixed(2), x2: (500 + c * 498).toFixed(2), y2: (500 + s * 498).toFixed(2), class: i < lit ? "lit" : null }));
  }
  return svg("svg", { viewBox: "0 0 1000 1000" }, ...g);
}
