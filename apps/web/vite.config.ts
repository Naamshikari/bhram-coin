import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig, type Plugin } from "vite";
import { downloadsHtml, networkLine, parseRelease, releaseLine, sourceHtml } from "./src/site/release.ts";
import { CSP_META } from "./scripts/csp.ts";

const root = import.meta.dirname;
const demo = process.env["BHRAM_DEMO"] === "1";
const read = (f: string): string => readFileSync(resolve(root, f), "utf8");
export const release = parseRelease(JSON.parse(read("release.json")));

/** Shared head, header and footer, and values from release.json, at build time. */
function parts(): Plugin {
  const values: Record<string, () => string> = {
    downloads: () => downloadsHtml(release), releaseLine: () => releaseLine(release),
    networkLine: () => networkLine(release), networkId: () => release.network.id,
    source: () => sourceHtml(release), csp: () => CSP_META,
  };
  const fill = (html: string, args: Record<string, string>): string =>
    html.replace(/<!--part:(\w+)((?:\s+\w+="[^"]*")*)\s*-->/g, (_, name: string, rest: string) => {
      const own = Object.fromEntries([...rest.matchAll(/(\w+)="([^"]*)"/g)].map((m) => [m[1]!, m[2]!]));
      return fill(read(`parts/${name}.html`), own);
    }).replace(/\{\{(\w+)\}\}/g, (_, k: string) => {
      const v = args[k] ?? values[k]?.();
      if (v === undefined) throw new Error(`page value {{${k}}} is not set`);
      return v;
    });
  return {
    name: "bhram-parts",
    transformIndexHtml: {
      order: "pre",
      handler: (html, ctx) => {
        const here = ctx.path.replace(/index\.html$/, "");
        return fill(html, {}).replaceAll(`<a href="${here}" data-nav`, `<a href="${here}" aria-current="page" data-nav`);
      },
    },
    handleHotUpdate({ file, server }) { if (file.includes("/parts/")) server.ws.send({ type: "full-reload" }); },
  };
}

export default defineConfig({
  root,
  base: "/",
  appType: "mpa",
  plugins: [parts()],
  define: {
    __DEMO__: JSON.stringify(demo),
    __PUBLIC_NODES__: JSON.stringify(release.network.publicNodes),
    __NETWORK_ID__: JSON.stringify(release.network.id),
  },
  worker: { format: "es" },
  build: {
    target: "es2022", assetsInlineLimit: 0, sourcemap: true, modulePreload: { polyfill: false },
    rollupOptions: {
      input: Object.fromEntries([["home", "index.html"], ["lost", "404.html"],
        ...["how", "run", "network", "wallet", "limits", "terms"].map((p) => [p, `${p}/index.html`])]
        .map(([k, f]) => [k!, resolve(root, f!)])),
    },
  },
});
