import { type Settings, call } from "../api.ts";
import { h, show, text } from "../dom.ts";
import { type Ctx, type Screen, button, field, head, onEnter, problem, say, toggle } from "../ui.ts";
import { backupDialog, passwordDialog, revealDialog, splitDialog } from "./start.ts";

const SYSTEM: Record<Settings["platform"], string> = { windows: "Windows", macos: "macOS", linux: "Linux" };

export function settings(ctx: Ctx): Screen {
  const s = ctx.settings();
  const save = async (change: Parameters<typeof call<"settings_save">>[1]["change"]): Promise<void> => {
    ctx.setSettings(await call("settings_save", { change }));
  };
  const line = (title: string, detail: string, b: HTMLElement): HTMLElement =>
    h("div", { class: "row" }, h("div", null, h("strong", null, title), h("p", { class: "hint" }, detail)), b);
  const pick = (id: string, label: string, detail: string, value: string, options: [string, string][],
    change: (v: string) => Promise<void>): HTMLElement => {
    const el = h("select", { id, "aria-describedby": `${id}-d` }, ...options.map(([v, t]) => h("option", { value: v }, t)));
    el.value = value;
    let was = value;
    el.addEventListener("change", () => {
      change(el.value).then(() => { was = el.value; }, (e: unknown) => { el.value = was; say(e instanceof Error ? e.message : String(e)); });
    });
    return h("div", { class: "row" }, h("div", null, h("label", { for: id }, label), h("p", { class: "hint", id: `${id}-d` }, detail)), el);
  };

  const upBad = problem(), bad = problem();
  const remote = field("Node to ask", { placeholder: "https://node.example.org" }, "Someone who runs a public BHRAM node. BHRAM checks its answers here, but it sees which addresses are yours and could hold back news.");
  const proxy = field("Proxy address", { placeholder: "127.0.0.1:1080" }, "A SOCKS5 proxy. If it stops, BHRAM stops too and never connects around it.");
  remote.input.value = s.remote; proxy.input.value = s.proxy;
  let want = s.route;
  const use = button("Use this connection", "primary", async () => {
    await save({ route: want, proxy: proxy.input.value.trim(), remote: remote.input.value.trim() });
    say(want === "proxy" ? "Connecting through the proxy" : `Connecting through ${want === "tor" ? "Tor" : "Nym"}`);
  }, bad);
  const about = h("p", { class: "note" });
  const hidden = h("div", { class: "narrow inset" },
    about, h("p", { class: "note" }, "The network between nodes cannot run this way yet. While this is on, your own node is off and the wallet asks a node you name."),
    proxy.el, remote.el, bad.el, h("div", { class: "actions" }, use));
  onEnter(hidden, () => use);
  const words: Record<Settings["route"], string> = {
    direct: "", proxy: "",
    tor: "Tor hides your internet address from everyone here. It must already be running on this computer.",
    nym: "Nym also hides when you send, against someone who can watch the whole internet. It is slower.",
  };
  const layout = (): void => {
    text(about, words[want]); show(hidden, want !== "direct"); show(proxy.el, want === "proxy"); };
  layout();

  const upText = h("p", { class: "hint", role: "status" });
  const check = button("Check now", "plain", async () => {
    const u = await call("update_check", {});
    text(upText, u.available ? `Version ${u.available} is ready.` : "This is the newest version.");
    show(install, u.available !== null);
  }, upBad, "Checking");
  const install = button("Update and restart", "primary", async () => { await call("update_install", {}); }, upBad, "Updating");
  show(install, false);
  const configured = ctx.view().update.configured;
  text(upText, configured ? "Updates are installed only if they carry the publisher's signature."
    : "This copy has no publisher key, so it cannot check for updates. Get new versions from where you got this one and compare the checksum.");
  show(check, configured);

  return {
    el: h("section", { "aria-label": "Settings" }, head("Settings", undefined, "settings"),
      h("h2", null, "Wallet"),
      line("Password", "Protects the wallet file on this computer.", button("Change", "plain", passwordDialog)),
      line("24 words", "The only way to bring this wallet back.", button("Show", "plain", revealDialog)),
      line("Split backup", "The words cut into parts, so no single place holds them all.", button("Make parts", "plain", splitDialog)),
      line("Recovery", "Take the wallet back with its backup key if the main key is lost or stolen.", button("Open", "plain", () => ctx.go("recovery"))),
      line("Encrypted copy", "A copy of the wallet file. It opens with your password.", button("Save copy", "plain", backupDialog)),
      pick("lock-after", "Lock automatically", "Locks the wallet when you have not used BHRAM for a while.", String(s.lockAfterMinutes),
        [["5", "After 5 minutes"], ["15", "After 15 minutes"], ["60", "After 1 hour"], ["0", "Never"]],
        (v) => save({ lockAfterMinutes: Number(v) })),
      h("h2", null, "This computer"),
      toggle("Start when I sign in", "Opens quietly in the background so your node stays up to date.", s.startAtLogin,
        (on) => save({ startAtLogin: on })).el,
      pick("route", "Connection", "Normal sends your payments through a few other computers first, so it is hard to tell where they began. Tor and Nym also hide your internet address.", s.route,
        [["direct", "Normal"], ["tor", "Tor"], ["nym", "Nym"], ["proxy", "Own proxy"]], async (v) => {
          if (v === "nym" && !ctx.view().ready.nym) throw new Error("This build cannot reach Nym. Your connection was not changed.");
          want = v as Settings["route"];
          layout();
          if (want === "direct") await save({ route: want });
          else (want === "proxy" ? proxy : remote).input.focus();
        }),
      hidden,
      pick("zoom", "Text size", "Makes everything in the window larger.", String(s.zoom),
        [["100", "Normal"], ["125", "125%"], ["150", "150%"], ["200", "200%"]], (v) => save({ zoom: Number(v) })),
      h("h2", null, "Updates"),
      h("div", { class: "row" }, h("div", null, h("strong", null, `Version ${s.version} for ${SYSTEM[s.platform]}`), upText, upBad.el), h("div", { class: "actions tight" }, check, install)),
      h("h2", null, "About"),
      h("p", { class: "quiet" }, `BHRAM keeps your coins on this computer and checks every payment itself. Ordinary payments are public: anyone can see their addresses and amounts. It has not been reviewed by an outside security firm. Network: ${ctx.view().network?.id ?? "not connected"}.`),
      line("Your files", s.dataDir, button("Open folder", "plain", async () => { await call("open_data_dir", {}); }))),
  };
}
