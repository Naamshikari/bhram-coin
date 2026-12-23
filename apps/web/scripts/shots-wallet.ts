// Pictures of every part of the wallet and of the network page, from the demo
// build: node scripts/shots-wallet.ts [folder] [1280x860]. Also says what is
// too wide or in error.
import { mkdirSync } from "node:fs";
import { chromium } from "playwright";
import { mockAddress } from "../mock/node.ts";
import { serve } from "../mock/serve.ts";

const out = process.argv[2] ?? "shots";
mkdirSync(out, { recursive: true });
const site = await serve("dist-demo"), b = await chromium.launch();
site.node.local = true;
const [w,h]=(process.argv[3]??"1280x860").split("x").map(Number) as [number, number];
const ctx=await b.newContext({viewport:{width:w,height:h},serviceWorkers:"block"}), p=await ctx.newPage(); p.setDefaultTimeout(20000);
p.on("console",m=>{ if(m.type()==="error") console.log("ERR",m.text().slice(0,300)); }); p.on("pageerror",e=>console.log("PAGE",e.message)); 
await p.addInitScript(u=>localStorage.setItem("bhram-node",u),site.nodeUrl);
const btn = (n: string) => p.getByRole("button",{name:n,exact:true}), nav=async (n: string): Promise<void> => { const x=p.getByRole("navigation",{name:"Wallet"}).getByRole("button",{name:n,exact:true}); if(await x.count()) await x.click(); else { await p.getByRole("navigation",{name:"Wallet"}).getByRole("button",{name:"More"}).click(); await p.getByRole("button",{name:new RegExp("^"+n)}).first().click(); } };
const shot=async (n: string): Promise<void> => { await p.waitForTimeout(350); const x=await p.evaluate(()=>document.documentElement.scrollWidth-innerWidth); if(x>0) console.log("WIDE",n,x); await p.screenshot({path:`${out}/${w}-${n}.png`,fullPage:true}); };
try {
await p.goto(site.url+"/wallet/"); await btn("Create a wallet").waitFor(); await shot("enter"); await btn("What a browser cannot protect").click(); await shot("browser"); await btn("Back").click();
await btn("Create a wallet").click(); await p.getByLabel("Password for this browser").fill("correct horse"); await p.getByLabel("Password again").fill("correct horse"); await btn("Create wallet").click(); await btn("Do this later").click();
await btn("Get first coins").click(); await p.locator(".total",{hasText:"100"}).waitFor(); await shot("home");
await nav("Send"); await p.getByLabel("To").fill(mockAddress("person-1")); await p.getByLabel("Amount").fill("12.5"); await shot("send"); await btn("Review payment").click(); await btn("Send now").waitFor(); await shot("review"); await btn("Send now").click(); await p.waitForTimeout(250); await shot("way1"); await p.getByRole("heading",{name:"Final"}).waitFor(); await p.waitForTimeout(3000); await shot("way2");
for (const n of ["Receive","Ledger","Shielded","Offline","Zones","Limits","Vault","Contracts","Staking","Nodes","Settings"]) { await nav(n); await p.waitForTimeout(500); await shot(n.toLowerCase()); }
await p.goto(site.url+"/network/"); await p.locator(".seals li").first().waitFor(); await shot("network"); await p.locator(".seals a").first().click(); await p.getByText("Who signed it").waitFor(); await shot("block");
} catch (e) { if (!(e instanceof Error)) throw e; console.log("FAIL",e.message.slice(0,600)); await p.screenshot({path:`${out}/fail.png`,fullPage:true}); console.log((await p.locator("main").innerText()).slice(0,800)); }
await b.close(); site.close();
