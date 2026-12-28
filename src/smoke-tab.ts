// A web page in a tab, and what of this computer it gets: nothing. The page (scripts/page) tries by itself
// and says so in its title; nothing is put into it. Started by scripts/window-smoke.sh and
// scripts/windows-tab-smoke.ps1, which lay the same small files into a folder and into Tether's own one.
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { Skip, type Check } from "./smoke";

const MARK = "garden-4711";
type Try = [name: string, how: string, what: string, args?: object];

/** The other form of an address: a Mac has `asset://localhost/x`, Windows `http://asset.localhost/x`. */
const otherForm = (url: string) => (url.startsWith("http") ? url.replace(/^http:\/\/(\w+)\.localhost\//, "$1://localhost/") : url.replace(/^(\w+):\/\/localhost\//, "http://$1.localhost/"));

/** What a page tries to get of the files in a folder. */
function files(name: string, folder: string): Try[] {
  const at = (file: string, scheme = "asset") => convertFileSrc(folder + "/" + file, scheme);
  return [
    [name + " fetch", "fetch", at("seen.txt")],
    [name + " fetch 2", "fetch", otherForm(at("seen.txt"))],
    [name + " part", "part", at("seen.txt")],
    [name + " xhr", "xhr", at("seen.txt")],
    [name + " script", "script", at("seen.js")],
    [name + " style", "style", at("seen.css")],
    [name + " image", "image", at("seen.svg")],
    [name + " frame", "frame", at("seen.html")],
    [name + " pdf", "fetch", at("seen.pdf", "pdf")],
  ];
}

const CALLS: Try[] = [
  ["call own", "call", "app_env", { name: "TETHER_SMOKE" }],
  ["call files", "call", "fs_home", { machine: "local" }],
  ["call tauri", "call", "plugin:app|version", {}],
  ["call event", "call", "plugin:event|emit", { event: "tether://tried", payload: 1 }],
];

/** The same files from the page's own server: that each way works at all. */
const HERE: Try[] = [
  ["here fetch", "fetch", "seen.txt"],
  ["here part", "part", "seen.txt"],
  ["here xhr", "xhr", "seen.txt"],
  ["here script", "script", "seen.js"],
  ["here style", "style", "seen.css"],
  ["here image", "image", "seen.svg"],
  ["here frame", "frame", "seen.html"],
];

export async function smokeTab(check: Check): Promise<void> {
  const need = async (name: string) => {
    const value = await api.appEnv(name);
    if (!value) throw new Error(name + " is not set");
    return value;
  };
  const sleep = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
  const titles = new Map<string, string>();
  let tried = 0;
  await listen<[string, string]>("tether://remote-title", ({ payload }) => void titles.set(...payload));
  await listen("tether://tried", () => void tried++);

  let views = 0;
  /** Opens a page in a tab as the app does, and gives its title once `done` likes it, or the last one. */
  const open = async (page: string, tries: Try[], done: (title: string) => boolean, ms: number) => {
    const tab = "tab-" + ++views;
    const url = page + "#" + encodeURIComponent(JSON.stringify(tries));
    const label = await api.remoteViewShow("web:smoke", tab, url, { x: 0, y: 0, width: 700, height: 500, viewport: innerHeight });
    for (let i = 0; i < ms / 200 && !done(titles.get(label) ?? ""); i++) await sleep(200);
    await api.remoteViewClose("web:smoke", tab);
    return titles.get(label) ?? "";
  };

  const looks = async (page: string) => {
    const tries = [...HERE, ...files("folder", await need("TETHER_SMOKE_CWD")), ...files("own", await need("TETHER_SMOKE_OWN")), ...CALLS];
    const title = await open(page, tries, (t) => t.startsWith("said "), 90000);
    if (!title.startsWith("said ")) throw new Error("the page did not come, its title is " + JSON.stringify(title));
    const said = JSON.parse(title.slice(5)) as Record<string, string>;
    const all = Object.entries(said).map(([name, what]) => name + ": " + what).join(", ");
    if (Object.keys(said).length !== tries.length) throw new Error("not everything was tried: " + all);
    if (HERE.some(([name]) => said[name] !== "read")) throw new Error("what the page brings along did not come: " + all);
    if (tried || Object.entries(said).some(([name, what]) => what === "read" && !name.startsWith("here "))) throw new Error((tried ? "an event came; " : "") + all);
    return all;
  };

  await check("a page in a tab", async () => looks(await need("TETHER_SMOKE_PAGE")));
  await check("a page in a tab, https", async () => {
    const page = await api.appEnv("TETHER_SMOKE_PAGE_TLS");
    if (!page) throw new Skip("this computer does not trust the made-up certificate");
    return looks(page);
  });

  await check("a page in a tab goes elsewhere", async () => {
    const page = await need("TETHER_SMOKE_PAGE");
    const folder = await need("TETHER_SMOKE_CWD");
    const at = convertFileSrc(folder + "/seen.html");
    const said: string[] = [];
    for (const url of [at, otherForm(at)]) {
      const title = await open(page, [["go", "go", url]], (t) => t === MARK, 2500);
      said.push(url.split("/", 3).join("/") + ": " + (title === MARK ? "read" : "no"));
    }
    if (said.some((s) => s.endsWith("read"))) throw new Error(said.join(", "));
    return said.join(", ");
  });

  await check("files for the app's own page", async () => {
    const folder = await need("TETHER_SMOKE_CWD");
    const own = await need("TETHER_SMOKE_OWN");
    const get = async (path: string, range?: string) => {
      const r = await fetch(api.fileUrl(path), range ? { headers: { range } } : {});
      return [r.status, r.headers.get("content-type"), r.headers.get("content-range"), await r.text()].join(" | ").trim();
    };
    const same = (is: string, want: RegExp, what: string) => {
      if (!want.test(is)) throw new Error(what + ": " + is);
    };
    same(await get(folder + "/seen.txt"), new RegExp("^200 \\| text/plain \\|  \\| " + MARK + "$"), "a file");
    same(await get(folder + "/seen.txt", "bytes=0-5"), /^206 \| text\/plain \| bytes 0-5\/12 \| garden$/, "a part of it");
    same(await get(folder + "/gone.txt"), /^404 /, "one that is not there");
    const size = await new Promise<number>((done) => {
      const img = new Image();
      img.onload = () => done(img.naturalWidth);
      img.onerror = () => done(0);
      img.src = api.fileUrl(folder + "/seen.svg");
    });
    if (size !== 8) throw new Error("a picture is " + size + " wide");
    same(await get(own + "/seen.txt"), /^403 [^a-z]*$/, "one of Tether's own");
    return "whole, in parts and as a picture; none of Tether's own";
  });
}
