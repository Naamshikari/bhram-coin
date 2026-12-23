# BHRAM website, explorer and web wallet

Static files. No server code, no third-party requests.

    npm ci
    scripts/core.sh        # wallet core from crates/bhram-wallet-wasm
    npm run build          # dist/ is the site
    npm test               # quick checks
    npm run test:browser   # Chromium: pages, policy, demo wallet

`tests/browser/core.test.ts` runs the real wallet core in Chromium without a node.
`tests/browser/real.test.ts` pays with the real wallet on the real ledger; its
first lines say how to run it. Without the wallet core, or without a genesis
hash, the wallet page says the wallet is not there. It has no substitute.

## Hosting
Any static host at the root of a domain, over https. Use the headers in
`dist/_headers` (some hosts read that file, others need them copied).
The content policy is also inside each page. `/wallet/` has a narrower one: the
page may ask only this site. Its worker talks to the node the person chose, so
do not send the worker's file with the page's policy. Do not let the host compress
images again, minify or add scripts: changed files fail their integrity check.

## release.json
The one source for downloads and nodes. The build stops if it is wrong.

    { "version": "0.2.0", "date": "2026-12-31", "source": "https://…",
      "network": { "id": "bhram-testnet-4", "open": true, "genesis": "<64 hex>",
                   "publicNodes": ["https://node.example"] },
      "files": [{ "platform": "windows", "name": "…", "url": "https://…", "bytes": 1,
                  "sha256": "<64 hex>", "what": "Installer", "signed": false }] }

`platform` is windows, macos or linux. No file for a platform shows
that its files are listed on release.
