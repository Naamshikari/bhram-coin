import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { defineConfig, type Plugin } from "vite";
import { downloadsHtml, networkLine, parseRelease, releaseLine, sourceHtml } from "./src/site/release.ts";
import { foldHtml } from "./src/lib/fold.ts";
import { CSP_META } from "./scripts/csp.ts";

const root = import.meta.dirname;
const demo = process.env["BHRAM_DEMO"] === "1";
const read = (f: string): string => readFileSync(resolve(root, f), "utf8");
export const release = parseRelease(JSON.parse(read("release.json")));

// The wallet core, if scripts/core.sh has built it.
const core = resolve(root, "core/bhram_wallet"), wasm = `${core}_bg.wasm`;
const coreHash = existsSync(wasm) ? `sha256-${createHash("sha256").update(readFileSync(wasm)).digest("base64")}` : null;
/** A test network of its own, for the browser tests only. */
const genesis = process.env["BHRAM_TEST_GENESIS"] ?? release.network.genesis;
// The compiler of BHRAM Script, from the same script.
const script = resolve(root, "core/bhram_script_wasm"), scriptWasm = `${script}_bg.wasm`;
const scriptHash = existsSync(scriptWasm) ? `sha256-${createHash("sha256").update(readFileSync(scriptWasm)).digest("base64")}` : null;
const none = resolve(root, "src/wallet/no-core.ts");

/** Shared head, header and footer, and values from release.json, at build time. */
function parts(): Plugin {
  const values: Record<string, () => string> = {
    downloads: () => downloadsHtml(release), releaseLine: () => releaseLine(release),
    networkLine: () => networkLine(release), networkId: () => release.network.id,
    source: () => sourceHtml(release), csp: () => CSP_META, coinsLine: () => release.network.open ? "" : " None exist yet.", fold: foldHtml,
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
  resolve: { alias: [{ find: "#core-js", replacement: coreHash ? `${core}.js` : none }, { find: /^#core-wasm(?=\?|$)/, replacement: coreHash ? wasm : none },
    { find: "#script-js", replacement: scriptHash ? `${script}.js` : none }, { find: /^#script-wasm(?=\?|$)/, replacement: scriptHash ? scriptWasm : none }] },
  define: {
    __CORE_HASH__: JSON.stringify(coreHash), __GENESIS__: JSON.stringify(genesis),
    __SCRIPT_HASH__: JSON.stringify(scriptHash),
    __DEMO__: JSON.stringify(demo),
    __PUBLIC_NODES__: JSON.stringify(release.network.publicNodes),
    __NETWORK_OPEN__: JSON.stringify(process.env["BHRAM_TEST_OPEN"] === "1" || release.network.open),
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
