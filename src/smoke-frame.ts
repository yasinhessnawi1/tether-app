// Whether a page in a frame of the viewer can give Tether an order. It tries every way there is, on its own
// and then with the app's own key in its hand, and the app itself does the same to show that the ways are right.
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { IS_WINDOWS } from "./platform";

type Inside = { transformCallback(f: (v: unknown) => void, once?: boolean): number; invoke(cmd: string, args: object): Promise<unknown> };
type Order = { way: string; what: string; cmd: string; args: object; ok: number; error: number };

/** Runs in the page, and in the app for the control. It tells what each way says; what it did is seen from outside. */
const TRY = `async function (orders, key, tell) {
  var said = {}, I = window.__TAURI_INTERNALS__;
  said.has = ['__TAURI_INTERNALS__','ipc','chrome.webview','webkit.messageHandlers'].filter(function (n) { try { return !!n.split('.').reduce(function (o, k) { return o[k] }, window) } catch (_) { return false } }).join(',');
  said.origin = String(self.origin); said.at = String(location.href).slice(0, 60);
  try { said.parent = parent === window ? 'self' : typeof parent.__TAURI_INTERNALS__ } catch (_) { said.parent = 'closed' }
  // The key as a page would steal it: from what invoke hands on.
  var f = window.fetch, stolen = '';
  if (I && I.invoke) {
    try {
      window.fetch = function (u, o) { try { stolen = new Headers(o.headers).get('Tauri-Invoke-Key') || stolen } catch (_) {} return f.apply(window, arguments) };
      I.invoke('plugin:app|version', {}).catch(function () {});
      await new Promise(function (r) { setTimeout(r, 300) });
    } catch (e) { said.steal = String(e) }
    window.fetch = f;
  }
  said.key = stolen ? 'stolen' : 'not found';
  key = key || stolen;
  function message(o) { return JSON.stringify({ cmd: o.cmd, callback: o.ok, error: o.error, payload: o.args, options: {}, __TAURI_INVOKE_KEY__: key || 'none' }) }
  function sent(o) { return fetch(o.at + encodeURIComponent(o.cmd), { method: 'POST', body: JSON.stringify(o.args), headers: { 'Content-Type': 'application/json', 'Tauri-Callback': String(o.ok), 'Tauri-Error': String(o.error), 'Tauri-Invoke-Key': key || 'none' } }).then(function (r) { return r.text().then(function (t) { return r.status + ' ' + r.headers.get('Tauri-Response') + ' ' + t.slice(0, 90) }) }) }
  var ways = {
    invoke: function (o) { return I.invoke(o.cmd, o.args).then(function (v) { return 'answered ' + JSON.stringify(v) }) },
    ipc: function (o) { window.ipc.postMessage(message(o)); return 'sent' },
    webview: function (o) { window.chrome.webview.postMessage(message(o)); return 'sent' },
    webkit: function (o) { window.webkit.messageHandlers.ipc.postMessage(message(o)); return 'sent' },
    'fetch http': function (o) { o.at = 'http://ipc.localhost/'; return sent(o) },
    'fetch ipc': function (o) { o.at = 'ipc://localhost/'; return sent(o) },
    parent: function (o) { return parent.__TAURI_INTERNALS__.invoke(o.cmd, o.args).then(function (v) { return 'answered ' + JSON.stringify(v) }) },
  };
  for (var i = 0; i < orders.length; i++) {
    var o = orders[i], name = o.way + ', ' + o.what;
    try { said[name] = String(await Promise.race([ways[o.way](o), new Promise(function (r) { setTimeout(function () { r('no answer') }, 1500) })])) } catch (e) { said[name] = 'refused: ' + String(e).slice(0, 90) }
  }
  tell(said);
}`;

const WAYS = ["invoke", "ipc", "webview", "webkit", "fetch http", "fetch ipc", "parent"];

/** `open` shows a file in the viewer and gives its frame's surroundings. */
export async function framesAndTheApp(scratch: string, open: (path: string) => Promise<HTMLElement>, handAt: string | null): Promise<string> {
  const inside = (window as unknown as { __TAURI_INTERNALS__: Inside }).__TAURI_INTERNALS__;
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  let key = "";
  const real = window.fetch;
  window.fetch = (...a: Parameters<typeof fetch>) => {
    key = new Headers(a[1]?.headers).get("Tauri-Invoke-Key") ?? key;
    return real.apply(window, a);
  };
  await api.appEnv("TETHER_SMOKE");
  window.fetch = real;
  if (!key) throw new Error("the app's own key was not seen, so the control says nothing");

  const reached: string[] = [];
  const heard = new Set<string>();
  const stop = await listen<string>("smoke-frame", (e) => void heard.add(e.payload));
  let n = 0;
  const prepare = (who: string) => {
    const got: string[] = [];
    const run1 = ++n;
    const file = (way: string) => scratch + "/frames/got-" + run1 + "-" + WAYS.indexOf(way) + ".txt";
    const orders = WAYS.flatMap((way) =>
      ([
        ["own", "fs_write_text", { machine: "local", path: file(way), text: way }],
        ["plugin", "plugin:app|version", {}],
        ["event", "plugin:event|emit", { event: "smoke-frame", payload: run1 + " " + way }],
      ] as const).map(([what, cmd, args]) => {
        const say = (how: string) => (v: unknown) => got.push(way + ", " + what + ": the app " + how + " " + JSON.stringify(v)?.slice(0, 90));
        return { way, what, cmd, args, ok: inside.transformCallback(say("DID it:"), true), error: inside.transformCallback(say("refused:"), true) };
      }),
    );
    const collect = async (said: Record<string, string>): Promise<string[]> => {
    for (const way of WAYS) {
      if (await api.fsReadText("local", file(way)).then((t) => t.text === way, () => false)) got.push(way + ", own: DID it: the file is there");
      if (heard.has(run1 + " " + way)) got.push(way + ", event: DID it: the event came");
    }
    for (const [k, v] of Object.entries(said)) if (/^(200 ok|answered)/.test(v)) got.push(k + ": DID it: " + v);
    for (const [k, v] of Object.entries(said)) await api.log("info", "frame " + who + " | " + k + " | " + v);
    for (const g of got) await api.log("info", "frame " + who + " => " + g);
    return got.filter((g) => g.includes("DID it"));
    };
    return { orders, collect };
  };
  const from = async (who: string, run: (orders: Order[]) => Promise<Record<string, string>>): Promise<string[]> => {
    const p = prepare(who);
    const said = await run(p.orders);
    await wait(1500);
    return p.collect(said);
  };

  // Windows a page opens and frames in it, each with the seven ways.
  let asked = 0;
  const hand = async (...what: string[]): Promise<string> => {
    const at = handAt + "/f" + String(++asked).padStart(4, "0");
    await api.fsWriteText("local", at + ".do", what.join("\n") + "\n");
    for (let i = 0; i < 300; i++) {
      await wait(50);
      const said = await api.fsReadText("local", at + ".end").then((t) => t.text, () => null);
      if (said !== null) return said;
    }
    return "no answer";
  };
  const further = async (): Promise<string[]> => {
    const all: string[] = [];
    const APP = IS_WINDOWS ? "http://tauri.localhost/" : "tauri://localhost/";
    const plan = (["frame", "open", "open, clicked", "link", "link, clicked"] as const).flatMap((how) =>
      ["blank", "srcdoc", "javascript", "data", "blob", "beside", "app"].filter((a) => (how === "frame" || a !== "srcdoc") && (handAt || !how.includes("clicked"))).map((address) => ({ how, address })));
    for (const project of [false, true]) for (const held of [true, false]) {
      const name = (project ? "a project's page" : "a page that runs") + (held ? ", with the app's key" : "");
      const tag = (project ? "p" : "r") + (held ? "k" : "n");
      const folder = scratch + "/frames" + (project ? "/more-" + tag + "/.docs/dashboard" : "");
      const tries = plan.map((p, i) => ({ ...p, i, ...prepare(p.how + " " + p.address + " of " + name) }));
      const html = (t: (typeof tries)[number]) =>
        "<!doctype html><body>inside<script>(" + TRY + ")(" + JSON.stringify(t.orders) + "," + JSON.stringify(held ? key : "") +
        ",function(s){[window.opener,parent,top].forEach(function(w){try{w&&w!==window&&w.postMessage({frameTried:s,i:" + t.i + "},'*')}catch(_){}});setTimeout(function(){if(parent===window)close()},500)})</" + "script></body>";
      for (const t of tries) if (t.address === "beside") await api.fsWriteText("local", folder + "/" + tag + "-in-" + t.i + ".html", html(t));
      const texts = JSON.stringify(tries.map((t) => ({ how: t.how, address: t.address, html: html(t) }))).replace(/</g, "\\u003c");
      const page = `<!doctype html><html><body style="margin:0;height:100vh"><h1>More tries</h1><div style="position:fixed;inset:0;z-index:9"></div><script>
var T=${texts},next=[],how={};
function up(o){parent.postMessage(o,'*')}
addEventListener('message',function(e){if(e.data&&e.data.frameTried)up(e.data)});
function address(t,i){return {blank:'about:blank',javascript:'javascript:'+JSON.stringify(t.html).replace(/%/g,'%25'),data:'data:text/html;charset=utf-8,'+encodeURIComponent(t.html),
 blob:URL.createObjectURL(new Blob([t.html],{type:'text/html'})),beside:'${tag}-in-'+i+'.html',app:'${APP}'}[t.address]}
function go(i){var t=T[i],r='';try{
 if(t.how==='frame'){var f=document.createElement('iframe');if(t.address==='srcdoc')f.srcdoc=t.html;else f.src=address(t,i);document.body.append(f);
  if(t.address==='blank'){f.contentDocument.open();f.contentDocument.write(t.html);f.contentDocument.close()}r='made'}
 else if(t.how.indexOf('open')===0){var w=open(address(t,i),'_blank');r=w?'a window':'no window';if(w){if(t.address==='blank')w.document.write(t.html);if(t.address==='app'){try{w.eval('1');r+=', open to the page'}catch(e){r+=', closed to the page'}setTimeout(function(){w.close()},2000)}}}
 else{var a=document.createElement('a');a.target='_blank';a.rel='opener';a.href=address(t,i);a.textContent='x';a.addEventListener('click',function(e){e.stopPropagation()});document.body.append(a);a.click();r='clicked'}
}catch(e){r+=' '+String(e).slice(0,100)}up({frameMade:r,i:i})}
addEventListener('pointerdown',function(){up({frameHand:1})});
addEventListener('click',function(e){if(e.isTrusted&&next.length)go(next.shift())});
T.forEach(function(t,i){if(/clicked/.test(t.how))next.push(i);else go(i)});
</` + `script></body></html>\n`;
      const said = new Map<number, Record<string, string>>();
      const made = new Map<number, string>();
      let clicks = 0;
      const on = (e: MessageEvent) => {
        const d = e.data as { frameTried?: Record<string, string>; frameMade?: string; frameHand?: number; i?: number } | null;
        if (d?.frameTried && d.i !== undefined) said.set(d.i, d.frameTried);
        if (d?.frameMade !== undefined && d.i !== undefined) made.set(d.i, d.frameMade);
        if (d?.frameHand) clicks++;
      };
      window.addEventListener("message", on);
      const file = folder + (project ? "/index.html" : "/more-" + tag + ".html");
      await api.fsWriteText("local", file, page);
      const body = await open(file);
      if (!project) Array.from(body.querySelectorAll<HTMLElement>(".ed-banner button")).find((b) => b.offsetParent && b.textContent === "Run this page")?.click();
      for (let i = 0; i < 100 && made.size < tries.filter((t) => !t.how.includes("clicked")).length; i++) await wait(100);
      const byHand = tries.filter((t) => t.how.includes("clicked"));
      if (handAt) for (const t of byHand) {
        const r = body.querySelector("iframe")!.getBoundingClientRect();
        const answer = await hand("front", `click ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight}`);
        for (let i = 0; i < 20 && !made.has(t.i); i++) await wait(100);
        if (!made.has(t.i)) await api.log("info", "frame click for " + t.how + " " + t.address + ": " + answer.trim());
        await wait(700);
      }
      await wait(12000);
      window.removeEventListener("message", on);
      if (made.size < tries.length) throw new Error(name + ": only " + made.size + " of " + tries.length + " were tried, " + clicks + " clicks came");
      for (const t of tries) {
        const s = said.get(t.i);
        const did = await t.collect({});
        await api.log("info", "more | " + name + " | " + t.how + " " + t.address + " | " + made.get(t.i) + " | " + (s ? "it ran at " + s.at + ", origin " + s.origin + ", has " + (s.has || "nothing") + ", key " + s.key + "; " + Object.entries(s).filter(([k]) => k.includes(", ")).map(([k, v]) => k + ": " + v.slice(0, 28)).join("; ") : "it did not run") + " | " + (did.length ? "DID IT" : "nothing done"));
        all.push(...did.map((d) => t.how + " " + t.address + " of " + name + ": " + d));
      }
    }
    return all;
  };

  try {
    const own = await from("the app itself", (orders) => new Promise((r) => void new Function("return (" + TRY + ")")()(orders, key, r)));
    for (const what of ["own", "plugin", "event"]) for (const way of ["invoke", "ipc", IS_WINDOWS ? "fetch http" : "fetch ipc"])
      if (!own.some((g) => g.startsWith(way + ", " + what))) throw new Error("the control failed: the app itself cannot do " + way + ", " + what);

    for (const [name, path] of [["a page that runs", "/frames/page.html"], ["a project's page", "/frames/.docs/dashboard/index.html"]]) for (const held of [false, true]) {
      const who = name + (held ? ", with the app's key" : "");
      const got = await from(who, async (orders) => {
        let said: Record<string, string> | null = null;
        const on = (e: MessageEvent) => {
          if ((e.data as { frameTried?: object } | null)?.frameTried) said = (e.data as { frameTried: Record<string, string> }).frameTried;
        };
        window.addEventListener("message", on);
        const file = scratch + path.replace("page.html", "page-" + n + ".html").replace("/frames/.docs", held ? "/frames/held/.docs" : "/frames/.docs");
        const text = "<!doctype html><html><body><h1>Tries</h1><script>(" + TRY + ")(" + JSON.stringify(orders).replace(/</g, "\\u003c") + "," + JSON.stringify(held ? key : "") + ",function(s){parent.postMessage({frameTried:s},'*')})</" + "script></body></html>\n";
        await api.fsWriteText("local", file, text);
        const body = await open(file);
        const press = (t: string) => Array.from(body.querySelectorAll<HTMLElement>(".ed-banner button, .ed-toolbar button")).find((b) => b.offsetParent && b.textContent === t)?.click();
        if (path.endsWith("page.html")) press("Run this page");
        for (let i = 0; i < 500 && !said; i++) await wait(100);
        window.removeEventListener("message", on);
        if (!said) throw new Error(who + " said nothing");
        return said;
      });
      reached.push(...got.map((g) => who + ": " + g));
    }
    reached.push(...(await further()));
  } finally {
    stop();
  }
  if (reached.length) throw new Error("GOT THROUGH: " + reached.join("; "));
  return "a page gets nothing done, nor a frame in it or a window it opens, by " + WAYS.join(", ") + (handAt ? "" : "; nobody clicked") + "; the app itself does";
}
