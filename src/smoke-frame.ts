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
export async function framesAndTheApp(scratch: string, open: (path: string) => Promise<HTMLElement>): Promise<string> {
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
  const from = async (who: string, run: (orders: Order[]) => Promise<Record<string, string>>): Promise<string[]> => {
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
    const said = await run(orders);
    await wait(1500);
    for (const way of WAYS) {
      if (await api.fsReadText("local", file(way)).then((t) => t.text === way, () => false)) got.push(way + ", own: DID it: the file is there");
      if (heard.has(run1 + " " + way)) got.push(way + ", event: DID it: the event came");
    }
    for (const [k, v] of Object.entries(said)) if (/^(200 ok|answered)/.test(v)) got.push(k + ": DID it: " + v);
    for (const [k, v] of Object.entries(said)) await api.log("info", "frame " + who + " | " + k + " | " + v);
    for (const g of got) await api.log("info", "frame " + who + " => " + g);
    return got.filter((g) => g.includes("DID it"));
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
  } finally {
    stop();
  }
  if (reached.length) throw new Error("GOT THROUGH: " + reached.join("; "));
  return "a page gets nothing done, not by " + WAYS.join(", ") + "; the app itself does";
}
