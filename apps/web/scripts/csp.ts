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
/** As a header: also forbids being framed, which a meta tag cannot. */
export const CSP_HEADER = join({ "frame-ancestors": "'none'" });

export const HEADERS: Record<string, string> = {
  "Content-Security-Policy": CSP_HEADER,
  "X-Content-Type-Options": "nosniff",
  "X-Frame-Options": "DENY",
  "Referrer-Policy": "no-referrer",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Resource-Policy": "same-origin",
  "Permissions-Policy": "camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), hid=(), bluetooth=()",
  "Strict-Transport-Security": "max-age=31536000",
};
