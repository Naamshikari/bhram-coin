import { type Settings, type UpdateView, call } from "../api.ts";
import { h, show, text } from "../dom.ts";
import { type Ctx, type Screen, button, dialog, field, head, onEnter, problem, say, toggle } from "../ui.ts";
import { askInstall, rulesPart } from "./rules.ts";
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

  const rules = rulesPart(ctx, false);
  let found: UpdateView | null = null;
  const upBad = problem(), bad = problem();
  const trust = "BHRAM checks its answers here, but it sees which addresses are yours and could hold back news.";
  const remote = field("Node to ask", { placeholder: "https://node.example.org" }, `Someone who runs a public BHRAM node. ${trust}`);
  const inside = field("Address of the node", {}, `The onion or Nym address of a BHRAM node, your own or someone else's. ${trust}`);
  const proxy = field("Proxy address", { placeholder: "127.0.0.1:1080" }, "A SOCKS5 proxy. If it stops, BHRAM stops too and never connects around it.");
  (s.route === "proxy" ? remote : inside).input.value = s.remote; proxy.input.value = s.proxy;
  let want = s.route;
  const use = button("Use this connection", "primary", async () => {
    await save({ route: want, proxy: proxy.input.value.trim(), remote: (want === "proxy" ? remote : inside).input.value.trim() });
    say(want === "proxy" ? "Connecting through the proxy" : `Connecting through ${want === "tor" ? "Tor" : "Nym"}`);
  }, bad);
  const about = h("p", { class: "note" });
  const hidden = h("div", { class: "narrow inset" },
    about, h("p", { class: "note" }, "While this is on, your own node is off, because it would show this computer's address to other nodes. The wallet asks a node you name. If the connection fails, payments wait; BHRAM never takes another way by itself."),
    proxy.el, remote.el, inside.el, bad.el, h("div", { class: "actions" }, use));
  onEnter(hidden, () => use);
  const words: Record<Settings["route"], string> = {
    direct: "", proxy: "",
    tor: "Tor is part of BHRAM. The node does not see your internet address, and your internet provider sees Tor but not BHRAM. Someone who watches both ends can match them by time. Each payment takes some seconds longer.",
    nym: "Nym also mixes, delays and hides your messages among others, so matching by time is much harder than with Tor. It is slower and sends filler all the time, up to 8 MB a minute: avoid it on mobile data.",
  };
  const layout = (): void => {
    text(about, words[want]); show(hidden, want !== "direct"); show(proxy.el, want === "proxy"); show(remote.el, want === "proxy"); show(inside.el, want !== "proxy");
    inside.input.placeholder = want === "nym" ? "address@gateway" : "….onion"; };
  layout();
  /** From Tor or Nym back into the open: never without a yes. */
  const leave = (from: string): Promise<void> => new Promise((done, stay) => {
    let yes = false;
    dialog("Use the normal connection?", (close) => {
      const waits = ctx.view().payments.some((p) => p.state === "pending");
      let open = false;
      const no = problem();
      return [h("p", null, `Your own node starts again, and other nodes see this computer's internet address. Payments still find their way quietly.`),
        ...(waits ? [toggle("Send waiting payments openly too", `Otherwise a payment first sent through ${from} waits until you use ${from} again.`, false, async (on) => { open = on; }).el] : []),
        no.el, h("div", { class: "actions" }, button("Use normal", "primary", async () => { await save({ route: "direct", openWaiting: open }); yes = true; close(); }, no),
          button("Keep " + from, "quiet", async () => close()))];
    }, () => (yes ? done() : stay(new Error("Your connection was not changed."))));
  });

  const upText = h("p", { class: "hint", role: "status" });
  const check = button("Check now", "plain", async () => {
    const u = found = await call("update_check", {});
    text(upText, u.available ? `Version ${u.available} is ready.` : "This is the newest version.");
    show(install, u.available !== null);
  }, upBad, "Checking");
  const install = button("Install", "primary", () => { if (found) askInstall(found, ctx.view()); }, upBad);
  show(install, false);
  const configured = ctx.view().update.configured;
  text(upText, configured ? `Updates are installed only if they carry the signature of this key: ${ctx.view().update.key ?? "unknown"}`
    : "This copy has no publisher key, so it cannot check for updates. Get new versions from where you got this one and compare the checksum.");
  show(check, configured);

  return {
    update: rules.set,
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
          if ((v === "nym" || v === "tor") && !ctx.view().ready.nym) throw new Error(`This build cannot reach ${v === "tor" ? "Tor" : "Nym"}. Your connection was not changed.`);
          const now = ctx.settings().route;
          if (v === "direct" && (now === "tor" || now === "nym")) await leave(now === "tor" ? "Tor" : "Nym");
          else if (v === "direct" && now !== "direct") await save({ route: "direct" });
          want = v as Settings["route"];
          layout();
          if (want !== "direct") (want === "proxy" ? proxy : inside).input.focus();
        }),
      hidden,
      pick("zoom", "Text size", "Makes everything in the window larger.", String(s.zoom),
        [["100", "Normal"], ["125", "125%"], ["150", "150%"], ["200", "200%"]], (v) => save({ zoom: Number(v) })),
      h("h2", null, "Updates"),
      h("div", { class: "row" }, h("div", null, h("strong", null, `Version ${s.version} for ${SYSTEM[s.platform]}`), upText, upBad.el), h("div", { class: "actions tight" }, check, install)),
      rules.el,
      h("h2", null, "About"),
      h("p", { class: "quiet" }, `BHRAM keeps your coins on this computer and checks every payment itself. Ordinary payments are public: anyone can see their addresses and amounts. It has not been reviewed by an outside security firm. Network: ${ctx.view().networkNumber ?? "none chosen"}.`),
      line("Your files", s.dataDir, button("Open folder", "plain", async () => { await call("open_data_dir", {}); }))),
  };
}
