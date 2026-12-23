// Which node this browser talks to. Nothing is contacted until the person
// has chosen one, or the site itself is served by a node.
const KEY = "bhram-node";
export const LOCAL_NODE = "http://127.0.0.1:8645";

export function savedNode(): string | null { try { return localStorage.getItem(KEY); } catch { return null; } }
export function saveNode(url: string | null): void {
  try { if (url === null) localStorage.removeItem(KEY); else localStorage.setItem(KEY, url); } catch { /* kept for this visit only */ }
}
/** Saved choice, else the project's first public node, else none. */
export const startNode = (): string | null => savedNode() ?? __PUBLIC_NODES__[0] ?? null;
/** A node on this computer answers only web addresses its owner allowed. */
export const localHelp = (): string => `Is the BHRAM app or node running here? It must also allow this website: add ${location.origin} to the web addresses it accepts.`;
