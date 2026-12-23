// One content policy for every page. No inline code, no inline style, no
// third party. connect-src is open to https because people choose their
// own node; plain http is allowed only to this computer.
const RULES: Record<string, string> = {
  "default-src": "'none'",
  "script-src": "'self' 'wasm-unsafe-eval'",
  "script-src-attr": "'none'",
  "style-src": "'self'",
  "style-src-attr": "'none'",
  "img-src": "'self'",
  "font-src": "'self'",
  "connect-src": "'self' https: http://127.0.0.1:* http://localhost:*",
  "worker-src": "'self'",
  "manifest-src": "'self'",
  "form-action": "'none'",
  "base-uri": "'none'",
  "object-src": "'none'",
  "require-trusted-types-for": "'script'",
  "trusted-types": "bhram-url",
};
const join = (extra: Record<string, string>): string =>
  Object.entries({ ...RULES, ...extra }).map(([k, v]) => `${k} ${v}`).join("; ");

/** In the page itself, so it also holds on hosts that cannot send headers. */
export const CSP_META = join({});
/** The wallet's page has no network but this site. Its worker, a file with a
 * policy of its own, talks to the node the person chose and to nothing else. */
export const WALLET_ONLY: Record<string, string> = { "connect-src": "'self'" };
export const CSP_META_WALLET = join(WALLET_ONLY);
/** As a header: also forbids being framed, which a meta tag cannot. */
export const CSP_HEADER = join({ "frame-ancestors": "'none'" });

export const CSP_HEADER_WALLET = join({ ...WALLET_ONLY, "frame-ancestors": "'none'" });

export const HEADERS: Record<string, string> = {
  "Content-Security-Policy": CSP_HEADER,
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "Referrer-Policy": "no-referrer",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Resource-Policy": "same-origin",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), hid=()",
  "Strict-Transport-Security": "max-age=31536000",
};
/** The headers of one path; the wallet's page has the narrower policy. */
export const headersOf = (path: string): Record<string, string> => (path.startsWith("/wallet") ? { ...HEADERS, "Content-Security-Policy": CSP_HEADER_WALLET } : HEADERS);
