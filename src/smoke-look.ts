// The window run's second half: what a person does with the window today, and a picture of each
// main screen in light and dark. A new look must keep all of it.
//
// Keys and clicks are real ones: scripts/window-smoke.sh sends them through macOS, and this file
// only asks for them (TETHER_SMOKE_HAND, a folder). Only for a made-up home: it opens and closes
// sessions with the stand-in claude. The Remote view is not opened, because it loads claude.ai.
import { emit } from "@tauri-apps/api/event";
import { api } from "./api";
import { keyText } from "./commands";
import { tell as tellDisk } from "./disk";
import { warning } from "./disk/pure";
import { isField, tier } from "./drive/screen";
import { mine } from "./own";
import { HERE, IS_MAC, IS_WINDOWS } from "./platform";
import { STAYS_MS } from "./ui/messages-pure";
import { PARTS, PART_IDS, entries } from "./settings/pure";
import * as source from "./source";
import { offer } from "./source/pure";
import { type Check, type SmokeHandles, Skip, sleep, until } from "./smoke";
import { checkNotch } from "./smoke-notch";
import { type Box, gist, leftOf, type LookPart } from "./smoke-rules";
import { learnNames } from "./names";
import type { NotesShare } from "./notes/pure";
import type { Row } from "./talk/pure";
import { CAREFUL_MS } from "./terminal/gate";
import { as } from "./ui/who";


export interface LookEnv { hand: string | null; pictures: string | null; cwd: string; page: string | null; /** null: all of it */ part: LookPart | null; /** The rest of the screen may be shown: nobody works at it. */ screen: boolean }

const all = (sel: string): HTMLElement[] => Array.from(document.querySelectorAll<HTMLElement>(sel));
const seen = (el: Element): boolean => el.getClientRects().length > 0;
const shown = (sel: string): HTMLElement[] => all(sel).filter(seen);
const one = (sel: string, text?: string): HTMLElement => {
  const el = shown(sel).find((e) => text === undefined || (e.textContent ?? "").includes(text));
  if (!el) throw new Error("not on screen: " + sel + (text === undefined ? "" : ' with "' + text + '"'));
  return el;
};
const must = async (what: () => boolean, why: string | (() => string), ms = 5000): Promise<void> => {
  if (!(await until(what, ms))) throw new Error(typeof why === "string" ? why : why());
};
/** Where the parts of the cards stand, for a failure that a picture taken later does not show. */
const cardsAt = (): string => {
  const at = (e: HTMLElement) => { const r = e.getBoundingClientRect(); return Math.round(r.top) + "-" + Math.round(r.bottom); };
  const parts = [".tk", ".tk-body", ".tk-foot", ".tk-cards", ".tk-card", ".tk-pre", ".tk-more", ".tk-own", ".tk-acts", ".tk-box"].map((s) => s + " " + shown(s).map(at).join());
  const c = shown(".tk-cards")[0];
  return [...parts, c ? "scroll " + [c.scrollTop, c.clientHeight, c.scrollHeight].join("/") : "", ...shown(".tk-card button, .tk-card input").map((b) => gist(b.textContent || (b as HTMLInputElement).value) + " " + at(b) + (b.matches(".is-moving") ? " moving" : "") + (b.matches(":disabled") ? " off" : ""))].join("; ");
};
const named = (el: Element | null): string => (el ? el.tagName.toLowerCase() + (el.className ? "." + String(el.className).split(" ").join(".") : "") : "nothing");

// Key codes of a Mac.
const KEY = { a: "0", tab: "48", escape: "53", enter: "36", backquote: "50", b: "11", y: "16", e: "14", l: "37", t: "17", one: "18", two: "19", nine: "25", n: "45", w: "13", j: "38", equal: "24", minus: "27", zero: "29", down: "125", up: "126", home: "115", end: "119", q: "12", f: "3", p: "35", del: "51", comma: "43", left: "123", right: "124", f10: "109" };

export async function look(hd: SmokeHandles, run: Check, env: LookEnv): Promise<void> {
  const claude = hd.claude!;
  let asked = 0;
  let clicks = false;
  let trying = false;
  /** Presses by the page itself, which leave the keyboard where it is, as a key of the app does. */
  let still = false;

  /** Real keys and clicks, done when this returns. */
  const hand = async (...what: string[]): Promise<string> => {
    if (!env.hand) throw new Skip("nobody types and clicks here (TETHER_SMOKE_HAND)");
    const at = env.hand + "/" + String(++asked).padStart(4, "0");
    await api.fsWriteText("local", at + ".do", what.join("\n") + "\n");
    let said: string | null = null;
    for (const end = Date.now() + 15000; said === null && Date.now() < end; ) {
      await sleep(40);
      said = await api.fsReadText("local", at + ".end").then((t) => t.text, () => null);
    }
    if (said === null) throw new Error("the hand did not answer to " + what.join(", "));
    if (!said.startsWith("ok")) throw new Error("the hand could not " + what.join(", ") + ": " + said.trim());
    await sleep(80);
    return said.slice(2).trim();
  };
  /** Written as on a Mac. Elsewhere Tether's keys have Ctrl+Shift, and those for the size of text Ctrl. */
  const held = (code: string, mods: string[]) => {
    if (IS_MAC || !mods.includes("command")) return mods;
    return ([KEY.equal, KEY.minus, KEY.zero, KEY.a] as string[]).includes(code) ? ["control"] : ["control", "shift"];
  };
  const key = (code: string, ...mods: string[]) => hand("key " + code + (mods.length ? " " + held(code, mods).join(",") : ""));
  const inSight = (r: DOMRect) => {
    const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
    return r.width > 0 && r.height > 0 && x >= 0 && y >= 0 && x < innerWidth && y < innerHeight;
  };
  const click = async (el: HTMLElement, button = "left"): Promise<void> => {
    let r = el.getBoundingClientRect();
    // What was out of sight has no place before it is drawn (content-visibility), and then another one.
    for (let i = 0; i < 10; i++) {
      el.scrollIntoView({ block: "nearest", inline: "nearest" });
      await sleep(60);
      const was = r;
      r = el.getBoundingClientRect();
      if (inSight(r) && (i > 0 || (r.top === was.top && r.left === was.left))) break;
    }
    // The pictures are made also where nobody can click.
    if (still || (!clicks && !trying)) return void (button === "left" ? el.click() : el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 })));
    // A click on the desktop would send every window away.
    if (!inSight(r)) throw new Error(`${named(el)} is not in sight, at ${Math.round(r.left)},${Math.round(r.top)}`);
    await hand(`click ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight} ${button}`);
  };

  const inFront = () => one(".lay-claude .term-tab-active").querySelector(".term-tab-title")?.textContent ?? "";
  const typesInto = (part: string) => !!document.activeElement?.matches(part + " .xterm-helper-textarea");
  const keyboardIn = (part: string, when: string) => must(() => typesInto(part), () => when + " the keyboard is not in " + part + " but in " + named(document.activeElement));
  /** What is typed now reaches the session in front. */
  const reaches = async (word: string) => {
    // Enter does not count at once in a session that has just come to the front.
    await sleep(CAREFUL_MS + 100);
    await hand("type " + word);
    await key(KEY.enter);
    await must(() => claude.screenText().includes("GOT:" + word), () => word + " did not reach the session; screen: " + gist(claude.screenText().trimEnd().split("\n").slice(-6).join("\n")));
  };
  const open = async (title: string) => {
    const n = claude.count();
    await click(one(".ses-row", title));
    await must(() => claude.count() === n + 1 && claude.screenText().includes("FAKE CLAUDE ready"), () => title + " did not open; " + claude.count() + " tabs", 10000);
  };
  const dialog = () => shown(".ses-modal").pop() ?? null;
  const dialogTitle = () => dialog()?.querySelector(".ses-modal-title")?.textContent ?? null;
  const noDialog = () => must(() => dialog() === null, () => "the dialog stayed: " + dialogTitle());

  let pictures = 0;
  const picture = async (name: string): Promise<void> => {
    hd.hush();
    await pictureAsIs(name);
  };
  const pictureAsIs = async (name: string): Promise<void> => {
    await sleep(500); // what slides or fades has arrived
    await api.fsWriteText("local", env.pictures + "/" + name + ".b64", await api.drivePicture());
    pictures++;
  };

  const LARGE = [1440, 920], SMALL = [900, 592];
  await run("the hand", async () => {
    trying = true;
    const where = await hand("front", "size " + LARGE.join(" "));
    await sleep(700);
    const said = [where, "inside " + innerWidth + " x " + innerHeight, "page " + document.visibilityState, document.hasFocus() ? "has the keyboard" : "without the keyboard before the first click"];
    const heard: string[] = [];
    const hear = (e: MouseEvent) => e.isTrusted && heard.push(e.type + " " + e.clientX + "," + e.clientY);
    const kinds = ["mousedown", "contextmenu"] as const;
    for (const t of kinds) window.addEventListener(t, hear, true);
    try {
      const at = one(".top-title");
      await click(at);
      await click(at, "right");
      await until(() => heard.some((h) => h.startsWith("contextmenu")), 1000);
      const r = at.getBoundingClientRect();
      said.push("clicked " + Math.round(r.left + r.width / 2) + "," + Math.round(r.top + r.height / 2) + ", heard " + (heard.join(" ") || "nothing"));
    } finally {
      for (const t of kinds) window.removeEventListener(t, hear, true);
    }
    if (!kinds.every((k) => heard.some((h) => h.startsWith(k)))) throw new Error("no click reaches the page; " + said.join("; "));
    clicks = true;
    await must(() => document.hasFocus(), "the window did not take the keyboard; " + said.join("; "));
    return said.join("; ");
  });

  const resize = async (to: number[]) => {
    const was = innerWidth;
    await hand("size " + to.join(" "));
    await must(() => innerWidth !== was, () => "the window kept " + innerWidth + " x " + innerHeight);
    await sleep(700);
  };
  const closeFiles = async () => {
    for (let n = hd.editor!.count(); n; n = hd.editor!.count()) {
      document.querySelector<HTMLElement>(".ed-tab.is-active .ed-tab-close")!.click(); // also where Claude hides it
      await must(() => hd.editor!.count() < n, "a file did not close");
    }
  };

  let part: LookPart = "hands";
  /** What follows belongs to this part. Each stands alone, as if the others had not been. */
  const from = (next: LookPart) => void (part = next);
  const began = performance.now();
  /** One check, from the same start, whatever the one before left: a large window, no dialog, the
   *  sidebar with the accounts, no terminal panel, no file. */
  const check: Check = async (name, fn) =>
    (env.part && env.part !== part) ? undefined : run(name, async () => {
      trying = still = false;
      if (!clicks && !/^pictures/.test(name)) throw new Error("not tried, no click reaches the page");
      for (let i = 0; i < 3 && dialog(); i++) dialog()!.querySelector<HTMLElement>(".ses-modal-head button")?.click();
      if (!shown(".lay-sidebar").length) one(".lay-top [title^='Toggle sidebar']").click();
      if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();
      shown("[data-action=search-end]")[0]?.click();
      one(".ses-toggle button", "Accounts").click();
      await closeFiles();
      if (innerWidth < LARGE[0]) await resize(LARGE);
      await sleep(150);
      const said = await fn();
      return (said ? said + "; " : "") + "after " + Math.round((performance.now() - began) / 1000) + " s";
    });

  await check("views of the list", async () => {
    const views = shown(".ses-toggle button").map((b) => b.textContent);
    if (views.join() !== "Accounts,Projects,Recent,Devices,Remote") throw new Error("the views are " + views.join());
    const each: [string, () => boolean][] = [
      ["Projects", () => shown(".ses-head").some((e) => /garden-map/.test(e.textContent ?? ""))],
      ["Recent", () => shown(".ses-row").length > 8 && shown(".ses-account").length === 0],
      ["Devices", () => shown(".dev-root").length === 1],
      ["Accounts", () => shown(".ses-account").length === 3 && shown(".ses-row").length > 8],
    ];
    for (const [name, there] of each) {
      await click(one(".ses-toggle button", name));
      await must(there, name + " did not show");
      const on = shown(".ses-toggle .ses-on").map((e) => e.textContent).join();
      if (on !== name) throw new Error("marked as chosen: " + on + ", not " + name);
    }
    const head = one(".ses-account", "Studio");
    const rows = shown(".ses-row").length;
    await click(head);
    await must(() => shown(".ses-row").length < rows, "the account did not fold");
    await click(one(".ses-account", "Studio"));
    await must(() => shown(".ses-row").length === rows, "the account did not unfold");
    return "4 views, and an account folds";
  });

  await check("search", async () => {
    const rows = shown(".ses-row").length;
    if (shown(".ses-search").length) throw new Error("the field stands there before anybody looks for something");
    await click(one("[data-action=search]"));
    await must(() => !!document.activeElement?.matches(".ses-search"), () => "the field has no keyboard: " + named(document.activeElement));
    await hand("type tide");
    await must(() => shown(".ses-row").length > 0 && shown(".ses-row").length < rows, () => shown(".ses-row").length + " rows for tide");
    const found = shown(".ses-row").length;
    const field = one(".ses-search") as HTMLInputElement;
    if (field.value !== "tide") throw new Error("the field holds " + JSON.stringify(field.value));
    if (env.pictures) await picture(hd.ctx.theme() + "-search");
    await key(KEY.escape);
    await must(() => shown(".ses-row").length === rows && !shown(".ses-search").length, "Escape did not end the search");
    await must(() => !!document.activeElement?.matches("[data-action=search]"), () => "after Escape the keyboard is on " + named(document.activeElement));
    // Letters typed in the list are a search too.
    one(".ses-row").focus();
    await hand("type harb");
    await must(() => (shown(".ses-search")[0] as HTMLInputElement | undefined)?.value === "harb", () => "typed in the list, the field holds " + JSON.stringify((shown(".ses-search")[0] as HTMLInputElement | undefined)?.value));
    await must(() => shown(".ses-row").length === 1, () => shown(".ses-row").length + " rows for harb");
    await key(KEY.down);
    await must(() => !!document.activeElement?.matches("[data-line]"), () => "the arrow down led to " + named(document.activeElement));
    // Words that nothing matches can be used for something new.
    await click(one(".ses-search"));
    await hand("type xyz");
    await must(() => shown(".ses-empty button").length > 0, "nothing found, and nothing offered");
    await click(one(".ses-empty button", "New with these words"));
    await must(() => /xyz/.test(dialog()?.querySelector("textarea")?.value ?? ""), () => "the words did not come along; there is " + dialogTitle());
    await key(KEY.escape);
    await noDialog();
    return found + " found, by the button and by typing in the list";
  });

  await check("the list by keyboard", async () => {
    const on = (e: () => HTMLElement, how: string) => must(() => document.activeElement === e(), () => how + ": the keyboard is on " + gist(document.activeElement?.textContent ?? "") + " " + named(document.activeElement));
    const row = () => one(".ses-row", "Draw the garden map");
    // The heading that stands above it.
    const head = () => shown(".ses-list [data-line]").filter((e) => e.matches(".ses-head") && e.compareDocumentPosition(row()) & Node.DOCUMENT_POSITION_FOLLOWING).pop()!;
    row().focus();
    const name = head().dataset.line!;
    const again = () => shown(".ses-head").find((e) => e.dataset.line === name)!;
    await key(KEY.right);
    await must(() => shown(".ses-menu").length === 1, "the arrow right opened no menu");
    await key(KEY.escape);
    await on(row, "after the menu");
    await key(KEY.left);
    await on(again, "the arrow left");
    const rows = shown(".ses-row").length;
    await key(KEY.left);
    await must(() => shown(".ses-row").length < rows, "the arrow left did not fold");
    await on(again, "after folding");
    await key(KEY.right);
    await must(() => shown(".ses-row").length === rows, "the arrow right did not open");
    await key(KEY.right);
    await must(() => !!document.activeElement?.matches(".ses-row"), "the arrow right did not go in");
    await key(KEY.end);
    await on(() => one(".ses-foot"), "End");
    await key(KEY.enter);
    await must(() => shown(".ses-arch-set").length > 0 && /Back/.test(one(".ses-foot").textContent ?? ""), "Enter did not open the archive");
    await on(() => one(".ses-foot"), "in the archive");
    await key(KEY.enter);
    await must(() => /Archive/.test(one(".ses-foot").textContent ?? ""), "Enter did not lead back");
    return "arrows, End, Enter, and the keyboard stays where it was after each redraw";
  });

  await check("something new", async () => {
    // An empty session is two keys away, and the dialog gives the keyboard back.
    await click(one(".idea-open"));
    await must(() => dialogTitle() === "New idea or task" && !!document.activeElement?.matches("textarea"), () => "no dialog; there is " + dialogTitle());
    const text = dialog()!.querySelector("textarea")!;
    if (text.value) throw new Error("the field holds " + JSON.stringify(text.value));
    await key(KEY.tab);
    await must(() => document.activeElement?.textContent === "Empty session…", () => "Tab led to " + named(document.activeElement));
    await key(KEY.enter);
    await must(() => dialogTitle() === "New Claude session", () => "Enter opened " + dialogTitle());
    await key(KEY.escape);
    await noDialog();
    // What else belongs to the sidebar, and what of it a session may use.
    await click(one("[data-action=more]"));
    const lines = shown(".ses-menu-item").map((e) => e.textContent + " " + e.dataset.agent);
    const want = ["Refresh free", "Accounts & machines... free", "Messages never", ...(IS_MAC ? ["Your phone... never"] : []), "Agents never", "Memory map... never"];
    if (lines.join() !== want.join()) throw new Error("under More: " + lines.join());
    if (env.pictures) await picture(hd.ctx.theme() + "-more");
    await key(KEY.escape);
    return "by New, Tab, Enter; More has " + lines.length + " lines";
  });

  await check("needs you", async () => {
    const sign = () => one(".ses-row", "Read the tide table").querySelector<HTMLElement>(".sign")?.dataset.sign;
    const rows = () => shown(".wts-row");
    await must(() => rows().length === 1 && /Read the tide table/.test(rows()[0].textContent ?? ""), () => "the queue has " + gist(rows().map((r) => r.textContent).join("; ")));
    if (one(".wts").dataset.agent !== "never") throw new Error("a session may press in it");
    if (env.pictures) await picture(hd.ctx.theme() + "-needs-you");
    // By keyboard from the list, and aside with one letter.
    one(".ses-list [data-line]").focus();
    await key(KEY.home);
    await key(KEY.up);
    await must(() => !!document.activeElement?.matches(".wts-go"), () => "the arrow up from the list led to " + named(document.activeElement));
    await hand("type l");
    await must(() => !rows().length && sign() === "later", () => "after Later: " + rows().length + " rows, and the sign in the list is " + sign());
    await must(() => !!document.activeElement?.matches(".ses-list [data-line]"), () => "the keyboard went to " + named(document.activeElement));
    if (env.pictures) await picture(hd.ctx.theme() + "-later");
    await click(one(".wts-more", "1 later"));
    await must(() => rows().length === 1 && sign() === "needs", () => "it did not come back: " + rows().length + " rows, " + sign());
    // Folding is not a wish to lose it: it stands in every view.
    for (const v of ["Projects", "Recent", "Devices", "Accounts"]) {
      one(".ses-toggle button", v).click();
      await must(() => rows().length === 1, "it is not there in " + v);
    }
    return "one, put aside and brought back";
  });

  await check("one entry for each project", async () => {
    // A second computer, made up: the same repository in another folder there, one that is only called the same, and one of its own.
    const real = { machines: api.listMachines, sessions: api.listSessions, profiles: api.listProfiles, notes: api.sessionScanNotes, about: api.notesAbout, set: api.notesSet, carried: api.notesCarried, own: api.ownAbout };
    const far = "peer:made-up";
    const back = one(".ses-toggle .ses-on").textContent!;
    const mine = (await real.sessions("local")).find((s) => /garden-map/.test(s.cwd))!;
    const there = (id: string, title: string, cwd: string, more: object) => ({ ...mine, machine: far, sessionId: `cccccccc-0000-4000-8000-00000000000${id}`, title, ownTitle: undefined, cwd, project: undefined, repo: undefined, live: null, limit: null, cwdMissing: false, updatedAt: Date.now() - Number(id) * 60_000, ...more });
    const repo = "github.com/somebody/garden-map";
    const heads = () => shown(".ses-project").map((e) => (e.querySelector(".ses-head-label")?.textContent ?? "") + ": " + (e.querySelector(".ses-head-sub")?.textContent ?? ""));
    const wake = () => window.dispatchEvent(new Event("focus"));
    learnNames([{ id: far, label: "Shed PC" }]);
    api.listMachines = async () => [...(await real.machines()).filter((m) => m.kind === "local"), { id: far, label: "Shed PC", kind: "peer" }];
    api.listSessions = async (m) => (m === far ? [there("1", "Water the map", "C:\\src\\plants", { repo }), there("2", "Copy the map", "D:\\garden-map", {}), there("3", "Mend the shed", "C:\\src\\shed", {})] : (await real.sessions(m)).map((s) => (/garden-map/.test(s.cwd) ? { ...s, repo } : s)));
    api.listProfiles = async (m) => (m === far ? [] : real.profiles(m));
    api.sessionScanNotes = async (m) => (m === far ? [] : real.notes(m));
    try {
      one(".ses-toggle button", "Projects").click();
      wake();
      const one2 = () => heads().filter((t) => /Shed PC/.test(t));
      await must(() => one2().length === 2 && heads().some((t) => /^(garden-map|plants): .+/.test(t) && t.includes(", ")), () => "the projects are " + heads().join("; "), 40000);
      if (heads().filter((t) => /garden-map|plants/.test(t)).length !== 1) throw new Error("the garden is there more than once: " + heads().join("; "));
      await must(() => !!one(".ses-row", "Water the map") && /Shed PC/.test(one(".ses-row", "Water the map").textContent ?? ""), "the session does not say where it is");
      if (env.pictures) await picture("dark-projects-of-all");
      // Joined by hand, and apart again.
      await click(shown(".ses-project").find((e) => /^shed/.test(e.querySelector(".ses-head-label")?.textContent ?? ""))!, "right");
      if (env.pictures) await picture("dark-projects-menu");
      await click(one(".ses-menu-item", "Join with another project"));
      await click(shown(".ses-menu-item").find((e) => /^(garden-map|plants)/.test(e.textContent ?? ""))!);
      await must(() => one2().length === 1, () => "after the join there is " + heads().join("; "));
      await click(shown(".ses-project").find((e) => /Shed PC/.test(e.textContent ?? ""))!, "right");
      await click(one(".ses-menu-item", "Separate shed again"));
      await must(() => one2().length === 2, () => "after Separate there is " + heads().join("; "));
      // Its notes on both: switched on here, then as it stands with something to decide.
      let asked: unknown = null;
      let on: NotesShare[] = [];
      api.ownAbout = async () => ({ ...(await real.own()), machines: [{ machine: far, name: "Shed PC", state: "together", why: "", at: 0 }] });
      api.notesCarried = async () => "no";
      api.notesAbout = async () => on;
      api.notesSet = async (key, name, members) => {
        asked = { key, name, members };
        const device = { machine: far, name: "Shed PC", folder: members[far], can: true, met: { state: "coming" as const, why: "", at: Date.now(), left: 3, leftBytes: 2_400_000 } };
        on = [{ id: "a", name, folder: members.local, notes: 41, bytes: 3_100_000, devices: [device], gone: ["specs/beds.md", "specs/pond.md", "STATE.md"], stay: [".env"], both: ["STATE (also changed on Shed PC, 2027-01-02, 1f3a).md"], stuck: [], wrong: "" }];
      };
      await click(shown(".ses-project").find((e) => /^(garden-map|plants)/.test(e.querySelector(".ses-head-label")?.textContent ?? ""))!, "right");
      await click(one(".ses-menu-item", "Notes on all devices"));
      await must(() => shown(".nts-device").length === 2 && !(one(".nts .ses-primary", "Switch on") as HTMLButtonElement).disabled, "the notes cannot be switched on");
      if (env.pictures) await picture("dark-notes-off");
      await click(one(".nts .ses-primary", "Switch on"));
      await must(() => shown(".nts-ask").length === 1 && /3 files on the way here, 2.4 MB/.test(one(".nts").textContent ?? ""), () => "after Switch on it says " + gist(one(".nts").textContent ?? ""));
      if (!/github.com\/somebody\/garden-map/.test(JSON.stringify(asked)) || !/"local":/.test(JSON.stringify(asked))) throw new Error("it was switched on for " + JSON.stringify(asked));
      if (one(".ses-modal").dataset.agent !== "never") throw new Error("a session may press in it");
      if (env.pictures) await picture("dark-notes-on");
      await key(KEY.escape);
      await must(() => !shown(".nts").length, "the notes stay open");
    } finally {
      Object.assign(api, { listMachines: real.machines, listSessions: real.sessions, listProfiles: real.profiles, sessionScanNotes: real.notes, notesAbout: real.about, notesSet: real.set, notesCarried: real.carried, ownAbout: real.own });
      one(".ses-toggle button", back).click();
      wake();
      await must(() => !shown(".ses-row").some((e) => /Water the map/.test(e.textContent ?? "")), "the made-up computer stays", 40000);
    }
    return "one for the garden, with the sessions of both computers";
  });

  await check("lower part", async () => {
    hd.ctx.setWorkspace({ machine: "local", root: env.cwd });
    const each: [string, () => boolean][] = [
      ["Pull requests", () => shown(".prs-row").length === 3],
      ["Questions", () => /Nothing waits for you/.test(one("[data-part=side]").textContent ?? "")],
      ["Files", () => shown(".ft-row").length > 3],
    ];
    for (const [name, there] of each) {
      await click(one(".lay-tab", name));
      await must(there, () => name + " did not show: " + gist(one("[data-part=side]").innerText), 10000);
      if (!one(".lay-tab.is-on").textContent?.startsWith(name)) throw new Error(name + " is not marked");
    }
    // The open one folds the part, and so does the arrow. The links stay in sight.
    const body = () => shown("[data-part=side] .ft-row").length > 0;
    await click(one(".lay-tab", "Files"));
    await must(() => !body(), "the open tab did not fold the part");
    if (!shown(".docs-links button").length || !shown(".apps-row button").length) throw new Error("the links are gone with it");
    if (env.pictures) await picture(hd.ctx.theme() + "-folded");
    await click(one(".lay-tab", "Files"));
    await must(body, "the tab did not open the part");
    await click(one(".lay-fold"));
    await must(() => !body(), "the arrow did not fold the part");
    await click(one(".lay-fold"));
    await must(body, "the arrow did not open the part");
    const n = hd.editor!.count();
    await click(one(".ft-row", "README.md"));
    await must(() => hd.editor!.count() === n + 1, "the file did not open");
    await click(one(".ed-tab.is-active .ed-tab-close"));
    await must(() => hd.editor!.count() === n, "the file did not close");
  });

  await check("tabs", async () => {
    await open("Draw the garden map");
    await keyboardIn(".lay-claude", "after a click on a session");
    await reaches("first");
    await open("Give every plant its colour");
    await reaches("second");
    await open("Name the beds");
    if (!inFront().includes("Name the beds")) throw new Error("in front is " + inFront());
    await click(one(".lay-claude .term-tab", "Draw the garden map"));
    await must(() => inFront().includes("Draw the garden map"), "the click did not bring the tab to the front");
    if (shown(".lay-claude .term-tab-active").length !== 1) throw new Error("more than one tab is in front");
    if (shown(".lay-claude .term-pane").length !== 1) throw new Error("more than one terminal shows");
    if (!claude.screenText().includes("GOT:first")) throw new Error("the wrong terminal shows");
    await keyboardIn(".lay-claude", "after a click on a tab");
    await reaches("third");
    // The same session again: its tab, and no second one.
    await click(one(".ses-row", "Give every plant its colour"));
    await must(() => inFront().includes("Give every plant"), "the row did not bring its tab to the front");
    if (claude.count() !== 3) throw new Error(claude.count() + " tabs");
    const row = one(".ses-row.ses-active");
    if (!row.textContent?.includes("Give every plant")) throw new Error("the list marks " + row.textContent);
    return "3 tabs, the keyboard follows the click";
  });

  /** What the stand-in says of itself, as the real one does. */
  const says = async (state: string, mark: string | null) => {
    claude.sendText("/state " + state + ":app=x\r");
    await must(() => mark === null || one(".lay-claude .term-tab-active").classList.contains(mark), () => "no mark for " + state + ": " + one(".lay-claude .term-tab-active").className);
    await sleep(100);
  };
  /** `tether app` in the shell of this system: all it says, or only the lines with `more`, and then `end`. */
  const appSays = (app: string, what: string, end: string, more?: string) =>
    IS_WINDOWS
      ? "clear; & '" + app + "' app '" + what + "' 2>&1" + (more ? " | Select-String -CaseSensitive '" + more + "' | % Line" : "") + "; echo " + end + "\r"
      : "clear; '" + app + "' app '" + what + "'" + (more ? " 2>&1 | grep -E '" + more + "'" : "") + "; echo " + end + "\r";
  const line = () => shown(".term-line")[0]?.textContent ?? "";
  const noKeyboard = () => must(() => !document.activeElement?.closest(".lay-claude, .lay-shell"), () => "the keyboard is in " + named(document.activeElement), 1000);

  const BACK = keyText("back", IS_MAC);
  await check("who has the keyboard", async () => {
    // Three ways in which a session brings a tab to the front. Then the person types, and nothing arrives.
    const s = (await api.listSessions("local")).find((x) => x.title === "Draw the garden map")!;
    const ways: [string, string, () => void][] = [
      ["a step that opens a session", 'Opened by "Tests". Click here to type, or go back with ' + BACK + ".", () => as({ person: false, name: "Tests" }, () => hd.ctx.openSession(s))],
      ["a step that presses a tab", 'Opened by "Tests". Click here to type, or go back with ' + BACK + ".", () => as({ person: false, name: "Tests" }, () => one(".lay-claude .term-tab", "Draw the garden map").click())],
      ["one that comes by itself", "Click here to type, or go back with " + BACK + ".", () => hd.ctx.openSession(s)],
    ];
    for (const [what, says, go] of ways) {
      await click(one(".lay-claude .term-tab", "Name the beds"));
      await reaches("typing");
      go();
      await must(() => inFront().includes("Draw the garden map"), what + ": the tab did not come to the front");
      await sleep(CAREFUL_MS + 100);
      await noKeyboard();
      if (line() !== says) throw new Error(what + ": the line says " + JSON.stringify(line()));
      await hand("type lost");
      await key(KEY.enter);
      await sleep(200);
      if (claude.screenText().includes("lost")) throw new Error(what + ": what was typed arrived there");
      if (env.pictures && go === ways[0][2]) await picture(hd.ctx.theme() + "-opened-by-a-session");
      if (go === ways[1][2]) {
        await key(KEY.l, "command");
        await must(() => inFront().includes("Name the beds"), what + ": Cmd+L did not go back; in front is " + inFront());
        await keyboardIn(".lay-claude", "after Cmd+L");
        await key(KEY.l, "command");
        await must(() => inFront().includes("Draw the garden map") && !line(), "Cmd+L again did not lead there and to the keyboard");
        await keyboardIn(".lay-claude", "after Cmd+L again");
        continue;
      }
      await click(one(".term-line"));
      await keyboardIn(".lay-claude", what + ": after a click on the line");
      if (line()) throw new Error(what + ": the line stayed: " + line());
      await reaches("found");
    }
    return ways.length + " ways";
  });

  await check("a tab over ssh that is not back yet", async () => {
    const { notBack, ptyKill } = api;
    const ended: string[] = [];
    const before = inFront();
    let why = "Its computer cannot be reached. It goes on by itself when it can.";
    let [asks, starts] = [false, true];
    const far = "aaaaaaaa-0000-4000-8000-0000000000fa";
    const note = JSON.stringify({
      v: 1, pane: "claude", key: "far-garden", title: "Water the far beds",
      extra: { machine: "farbox", cwd: "/srv/garden", session: null, keepWorkspace: false, far: { id: far } },
      spec: { machine: "farbox", kind: "claude", cwd: "/srv/garden", args: ["--resume", far] },
    });
    api.notBack = async () => ({ lines: [], stands: [{ tab: "pty-far-1", note, why, asks, starts, works: true }] });
    api.ptyKill = async (id) => void ended.push(id);
    const tabs = () => shown(".lay-claude .term-tab").filter((t) => /Water the far beds/.test(t.textContent ?? ""));
    const queued = () => shown(".wts-row").some((r) => /Water the far beds/.test(r.textContent ?? ""));
    try {
      await emit("tether://not-back");
      await must(() => tabs().length === 1, "it has no tab");
      if (inFront() !== before) throw new Error("it came to the front: " + inFront());
      await click(tabs()[0]);
      await must(() => line() === why + " Click here to go on with it now.", () => "the line says " + JSON.stringify(line()));
      if (queued()) throw new Error("it asks for the person although it goes on by itself");
      [why, starts] = ["Its old Claude still runs there. It goes on here when that one has ended.", false];
      await emit("tether://not-back");
      await must(() => line() === why, () => "beside an old one the line says " + JSON.stringify(line()));
      await key(KEY.enter);
      await sleep(200);
      if (line() !== why) throw new Error("Enter started a second one beside it");
      starts = true;
      [why, asks] = ["Its computer asks for a sign-in, or is not known here yet.", true];
      await emit("tether://not-back");
      await must(() => line().startsWith(why) && queued(), () => "then the line says " + JSON.stringify(line()) + (queued() ? "" : ", and it is not in Needs you"));
      if (env.pictures) await picture(hd.ctx.theme() + "-not-back");
      if (tabs().length !== 1) throw new Error("it has " + tabs().length + " tabs");
      await click(tabs()[0].querySelector<HTMLElement>(".term-tab-close")!);
      await must(() => ended.join() === "pty-far-1" && !queued(), () => "closed, and ended was " + JSON.stringify(ended));
    } finally {
      tabs()[0]?.querySelector<HTMLElement>(".term-tab-close")?.click();
      Object.assign(api, { notBack, ptyKill });
    }
    return "it says why, asks only when it must, and is waited for no more once closed";
  });

  await check("the moment after a change", async () => {
    // A click, and at once a letter and Enter. Tried again when the Mac was too slow for it.
    const at: { key: string; ms: number }[] = [];
    let from = 0;
    const hear = (e: KeyboardEvent) => e.isTrusted && from && at.push({ key: e.key, ms: performance.now() - from });
    const begin = (e: MouseEvent) => e.isTrusted && (from = performance.now());
    window.addEventListener("keydown", hear, true);
    window.addEventListener("click", begin, true);
    try {
      const said: string[] = [];
      for (const [title, state, mark] of [["Name the beds", "idle", null], ["Draw the garden map", "blocked", "term-tab-waits"]] as const) {
        for (let i = 0; ; i++) {
          await click(one(".lay-claude .term-tab", title));
          await sleep(CAREFUL_MS + 100);
          await says(state, mark);
          await click(one(".lay-claude .term-tab", "Give every plant its colour"));
          await sleep(CAREFUL_MS + 100);
          from = at.length = 0;
          const lines: string[] = [];
          const watch = window.setInterval(() => line() && !lines.includes(line()) && lines.push(line()), 20);
          const r = one(".lay-claude .term-tab", title).getBoundingClientRect();
          await hand(`click ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight}`, "type z", "key " + KEY.enter);
          window.clearInterval(watch);
          const enter = at.find((k) => k.key === "Enter");
          if (!inFront().includes(title) || !enter) throw new Error("the click or the keys did not come: " + JSON.stringify(at));
          if (enter.ms >= CAREFUL_MS - 30) {
            if (i < 6) continue;
            throw new Error("never typed fast enough to try it: " + JSON.stringify(at));
          }
          const typed = performance.now();
          const lastLine = () => claude.screenText().split("\n").map((l) => l.trim()).filter(Boolean).pop() ?? "";
          await sleep(300);
          // A slow terminal is not a lost letter.
          if (state === "idle") for (let w = 0; w < 54 && lastLine() !== "z"; w++) await sleep(50);
          const last = lastLine();
          const after = Math.round(performance.now() - typed);
          if (last === "GOT:z") throw new Error(state + ": Enter counted after " + Math.round(enter.ms) + " ms");
          if (state === "idle" ? last !== "z" : last === "z") throw new Error(state + ": the letter " + (last === "z" ? "arrived" : "was lost") + " after " + after + " ms; the last line is " + JSON.stringify(last));
          if (state === "blocked" && !lines.includes("Listens in a moment")) throw new Error("the line said " + JSON.stringify(lines));
          await sleep(CAREFUL_MS + 100);
          await hand("type later", "key " + KEY.enter);
          // The letter that arrived is still in its line, the Enter that did not count is not.
          const whole = "GOT:" + (state === "idle" ? "z" : "") + "later";
          await must(() => claude.screenText().split("\n").some((l) => l.trim() === whole), () => state + ": no " + whole + " a moment later; the screen: " + gist(claude.screenText().trim(), 20));
          said.push(state + ", Enter after " + Math.round(enter.ms) + " ms");
          break;
        }
        await says("idle", null);
      }
      return said.join("; ");
    } finally {
      window.removeEventListener("keydown", hear, true);
      window.removeEventListener("click", begin, true);
    }
  });

  await check("a session's request", async () => {
    // The real way: a program in a terminal asks for the window, and the person is asked.
    const app = await api.appEnv("TETHER_SMOKE_APP");
    if (!app) throw new Error("TETHER_SMOKE_APP is not set");
    await click(one("[data-action=more]"));
    await click(one(".ses-menu-item", "Accounts & machines"));
    await must(() => dialogTitle() === "Settings", "the dialog did not open");
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    let round = 40;
    const steps = async (what: string) => {
      hd.shell!.sendText(appSays(app, what, "steps-$((" + ++round + "+1))-"));
    };
    const done = () => must(() => hd.shell!.screenText().includes("steps-" + (round + 1) + "-"), () => "the steps did not end; screen: " + gist(hd.shell!.screenText(), 12), 20000);
    await steps('[{"do":"look","part":"dialog"}]');
    await done();
    const told = hd.shell!.screenText().replace(/\s+/g, " ");
    if (!told.includes("# dialog: Settings") || !told.includes("not opened by you") || /example\.test/.test(told)) throw new Error("look says of the person's dialog: " + gist(told));
    await key(KEY.escape);
    await noDialog();
    // The menu of a session, as another session finds it: its lines, without what the person wrote, and it closes.
    await steps('[{"do":"menu","name":"Pick a font for the legend"},{"do":"close"}]');
    await done();
    const read = hd.shell!.screenText().replace(/\s+/g, " ");
    if (!read.includes("Copy session id") || !read.includes("Closed.") || /Last prompt/.test(read)) throw new Error("of a menu a session reads: " + gist(read, 12));
    if (shown(".ses-menu").length) throw new Error("the menu stayed");

    const card = () => shown(".drv-ask")[0];
    // A dialog that a session opens is its own, also when it comes after a wait.
    const screen = () => hd.shell!.screenText().replace(/\s+/g, " ");
    await steps('[{"do":"press","name":"New"},{"do":"wait","ms":1000},{"do":"look","part":"dialog"},{"do":"fill","name":"What do you want?","text":"tide"},{"do":"close"}]');
    await done();
    if (!screen().includes("Find its place") || !screen().includes("Filled") || dialogTitle()) throw new Error("its own dialog says: " + gist(screen(), 12));
    // The session presses something, and then the person opens a dialog from the menu of the Mac, of which no
    // key and no click reaches the page. It stays theirs, whether it opens at once or after a wait.
    for (const [command, title, button] of [["new-session", "New Claude session", "Start"], ["new", "New idea or task", "Find its place"]]) {
      await steps(`[{"do":"press","name":"Recent"},{"do":"wait","ms":2500},{"do":"look","part":"dialog"},{"do":"press","name":"${button}"}]`);
      await must(() => /Recent/.test(shown(".ses-toggle [aria-pressed=true], .ses-toggle .ses-on")[0]?.textContent ?? ""), "the session did not press", 10000);
      await emit("tether://command", command);
      await must(() => dialogTitle() === title, title + " did not open from the menu");
      await must(() => !!card(), () => "nobody was asked before it pressed there: " + gist(screen(), 12), 10000);
      await sleep(CAREFUL_MS + 300);
      await click(one(".drv-ask button", "No"));
      await done();
      if (!screen().includes("not opened by you") || !screen().includes("said no")) throw new Error("of the person's dialog a session reads: " + gist(screen(), 12));
      await key(KEY.escape);
      await noDialog();
      one(".ses-toggle button", "Accounts").click();
    }

    await steps('[{"do":"give","session":"Draw the garden map","text":"tide"}]');
    await must(() => !!card(), "nobody was asked", 10000);
    const yes = () => one(".drv-ask .ses-primary", "Yes");
    if (!yes().classList.contains("is-moving")) throw new Error("Yes counts at once");
    // It moves a little all the time, as when cards come and go: a click is not for it.
    let n = 0;
    const move = window.setInterval(() => (card() ? (card().style.marginLeft = (n++ % 2) * 3 + "px") : undefined), 100);
    await click(yes());
    await sleep(300);
    window.clearInterval(move);
    if (!card()) throw new Error("a click on a moving Yes counted");
    await sleep(CAREFUL_MS + 200);
    if (yes().classList.contains("is-moving")) throw new Error("Yes stands and is still dimmed");
    if (env.pictures) await picture(hd.ctx.theme() + "-request");
    await click(yes());
    await must(() => !card(), "the click on Yes did not count");
    // The stand-in is in no list of what runs, so its text goes to the clipboard and not to its prompt.
    await must(() => hd.said().some((t) => t.includes("The task is copied")), () => "after Yes nothing was done; " + gist(hd.shell!.screenText(), 12), 10000);
    await done();
    await click(one(".lay-claude .term-tab", "Draw the garden map"));
    await keyboardIn(".lay-claude", "after a click on the tab");
    // A press that is not the person's hides the panel, and they type on where they were.
    one(".lay-top [title^='Toggle shell']").click();
    await must(() => !shown(".lay-shell").length, "the panel stayed");
    await keyboardIn(".lay-claude", "with the panel hidden by somebody else");
    hd.shell!.closeAll();
    return "look keeps the person's dialog to itself, and a moving Yes does not count";
  });

  await check("keys of the app", async () => {
    const side = () => shown(".lay-sidebar").length === 1;
    await key(KEY.b, "command");
    await must(() => !side(), "Cmd+B did not hide the sidebar");
    await keyboardIn(".lay-claude", "without the sidebar");
    await key(KEY.b, "command");
    await must(side, "Cmd+B did not bring the sidebar back");
    await key(KEY.backquote, "control");
    await must(() => shown(".lay-shell").length === 1 && hd.shell!.count() === 1, "Ctrl+` did not open the terminal panel");
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    await keyboardIn(".lay-shell", "after Ctrl+`");
    await sleep(CAREFUL_MS + 100);
    await hand("type echo panel-$((40+2))");
    await key(KEY.enter);
    await must(() => hd.shell!.screenText().includes("panel-42"), () => "what was typed did not reach the shell: " + gist(hd.shell!.screenText()));
    await key(KEY.backquote, "control");
    await must(() => shown(".lay-shell").length === 0, "Ctrl+` did not hide the panel");
    await keyboardIn(".lay-claude", "with the panel hidden again");

    // Each press counts once, although the menu has the same key.
    const tabs = () => all(".lay-claude .term-tabs .term-tab");
    const front = () => tabs().findIndex((t) => t.classList.contains("term-tab-active"));
    const at = async (n: number, what: string) => {
      await must(() => front() === n, () => what + " led to tab " + (front() + 1) + ", not " + (n + 1));
      await sleep(300);
      if (front() !== n) throw new Error(what + " counted twice: tab " + (front() + 1));
      await keyboardIn(".lay-claude", "after " + what);
    };
    if (tabs().length !== 3) throw new Error(tabs().length + " tabs");
    await key(KEY.one, "command");
    await at(0, "Cmd+1");
    await key(KEY.two, "command");
    await at(1, "Cmd+2");
    await key(KEY.nine, "command");
    await at(1, "Cmd+9 without a ninth tab");
    await key(KEY.tab, "control");
    await at(2, "Ctrl+Tab");
    await key(KEY.tab, "control");
    await at(0, "Ctrl+Tab from the last");
    await key(KEY.tab, "control", "shift");
    await at(2, "Ctrl+Shift+Tab");
    await key(KEY.l, "command");
    await at(0, "Cmd+L");
    // Two quick ones are two.
    const twice = "key " + KEY.l + " " + held(KEY.l, ["command"]).join();
    await hand(twice, twice);
    await at(0, "Cmd+L twice");

    await key(KEY.t, "command");
    await must(() => shown(".lay-shell").length === 1, "Cmd+T did not open the panel");
    await keyboardIn(".lay-shell", "after Cmd+T");
    for (const [where, what] of [[".lay-claude", "the panel"], [".lay-sidebar", "Claude"], [".lay-shell", "the sidebar"]]) {
      await key(KEY.e, "command");
      await must(() => !!document.activeElement?.closest(where), () => "Cmd+E from " + what + " led to " + named(document.activeElement));
    }
    await key(KEY.e, "command");
    await key(KEY.e, "command");
    await must(() => getComputedStyle(document.activeElement!).outlineStyle === "solid", "nobody sees where the keyboard is in the list");
    if (env.pictures) {
      await picture(hd.ctx.theme() + "-keyboard-in-the-list");
      await key(KEY.e, "command");
    }
    await key(KEY.t, "command");
    await must(() => !shown(".lay-shell").length, "Cmd+T did not hide the panel");
    await key(KEY.n, "command");
    await must(() => dialogTitle() === (IS_MAC ? "New idea or task" : "New Claude session"), () => "Cmd+N opened " + dialogTitle());
    // A dialog has the keyboard: neither the key nor the menu does anything behind it.
    await key(KEY.b, "command");
    await key(KEY.two, "command");
    await sleep(300);
    if (!side() || front() !== 0) throw new Error("a key of the app worked behind a dialog");
    await key(KEY.escape);
    await noDialog();
    await click(tabs()[2]);
  });

  await check("focus after a dialog", async () => {
    const n = claude.count();
    await key(KEY.n, "command", "shift");
    await must(() => dialogTitle() === "New Claude session", "Cmd+Shift+N opened no dialog");
    const box = dialog()!;
    if (box.getAttribute("role") !== "dialog" || box.getAttribute("aria-modal") !== "true") throw new Error("it does not say that it is a dialog");
    // Tab goes through everything in it, from the last back to the first, and Shift+Tab the other way.
    // GitHub's Mac lets Tab go to buttons. On another one "Keyboard navigation" may have to be on for that.
    const places = Array.from(box.querySelectorAll<HTMLElement>("button, input, select, textarea")).filter((e) => seen(e) && !(e as HTMLButtonElement).disabled);
    const called = (e: Element | null) => named(e) + ' "' + gist(e?.textContent || (e as HTMLElement | null)?.title || "").slice(0, 20) + '"';
    const tab = async (...mods: string[]) => {
      await key(KEY.tab, ...mods);
      const at = document.activeElement as HTMLElement;
      if (!box.contains(at)) throw new Error("Tab left the dialog, to " + named(at));
      return at;
    };
    const way: HTMLElement[] = [];
    for (let i = 0; i <= places.length; i++) way.push(await tab());
    const missed = places.filter((p) => !way.includes(p));
    if (missed.length) throw new Error("Tab does not reach " + missed.map(called).join(", ") + "; it went to " + way.map(called).join(", "));
    if (way[places.length] !== way[0]) throw new Error("Tab does not come round, it went to " + way.map(called).join(", "));
    const back = await tab("shift");
    if (back !== way[places.length - 1]) throw new Error("Shift+Tab went to " + called(back) + ", not to " + called(way[places.length - 1]));
    await key(KEY.b, "command");
    if (shown(".lay-sidebar").length !== 1) throw new Error("a key of the app worked behind the dialog");
    await key(KEY.escape);
    await noDialog();
    if (claude.count() !== n) throw new Error("Escape started a session");
    await keyboardIn(".lay-claude", "after the dialog");
    await reaches("after");
    return "Tab goes through " + places.length + " places and round, Escape gives the keyboard back";
  });

  await check("the line for messages", async () => {
    hd.hush();
    const said = () => one(".msg .msg-text").textContent ?? "";
    const line = () => one(".msg");
    const spot = () => JSON.stringify(line().getBoundingClientRect());
    const where = spot();
    if (said() !== "Messages") throw new Error("the empty line says " + said());
    hd.ctx.toast("A note of the test");
    if (said() !== "A note of the test" || shown(".msg-do").length) throw new Error("a note stands there as " + line().textContent);
    hd.ctx.notice("test", { text: "Something waits", button: "Look", act: () => {} });
    hd.ctx.toast("The beds could not be saved", "error");
    hd.ctx.toast("The rows could not be counted", "error");
    for (const t of ["one", "two"]) hd.ctx.toast("Note " + t);
    for (let i = 0; i < 3; i++) hd.ctx.heard("page garden.example", 'garden.example: not opened: "http://' + i + '.example"');
    const heardAt = Date.now();
    if (said() !== "The rows could not be counted" || one(".msg-more").textContent !== "4") throw new Error("with two errors and three others the line says " + line().textContent);
    if (spot() !== where) throw new Error("the line moved from " + where + " to " + spot());
    // A cross that has just come takes no click that was meant for what stood there.
    one(".msg-x").click();
    if (said() !== "The rows could not be counted") throw new Error("the cross counted at once");
    for (const theme of ["dark", "light"]) {
      document.documentElement.dataset.theme = theme;
      if (env.pictures) await pictureAsIs(theme + "-message-error");
    }
    await keyboardIn(".lay-claude", "with messages in the line");
    await click(one(".msg-open"));
    await must(() => dialogTitle() === "Messages", "the list did not open");
    const rows = shown(".msg-row").map((r) => r.textContent ?? "");
    if (rows.length !== 7 || !rows[1].includes("2.example") || !rows[1].includes("3 times") || !rows[5].includes("The beds")) throw new Error("the list has " + JSON.stringify(rows));
    for (const theme of ["light", "dark"]) {
      document.documentElement.dataset.theme = theme;
      if (env.pictures) await pictureAsIs(theme + "-messages");
    }
    document.documentElement.dataset.theme = hd.ctx.theme();
    await key(KEY.escape);
    await noDialog();
    await keyboardIn(".lay-claude", "after the list of messages");
    if (shown(".msg-more")[0]?.textContent !== "1") throw new Error("after the list the line counts " + line().textContent);
    await sleep(CAREFUL_MS + 200);
    await click(one(".msg-x"));
    await must(() => said() === "The beds could not be saved", () => "after the first error comes " + said());

    // Without the sidebar it stands in the top bar, and says the same.
    await key(KEY.b, "command");
    await must(() => shown(".lay-top .msg").length === 1 && said() === "The beds could not be saved", "without the sidebar the line is not in the top bar");
    if (env.pictures) await pictureAsIs(hd.ctx.theme() + "-message-without-sidebar");
    // What the page said stays so long too, behind the errors.
    await sleep(Math.max(CAREFUL_MS + 200, heardAt + STAYS_MS + 200 - Date.now()));
    await click(one(".msg-x"));
    await must(() => said() === "Something waits" && one(".msg-do").textContent === "Look", () => "without errors the line says " + line().textContent);
    if (env.pictures) await pictureAsIs(hd.ctx.theme() + "-message-that-lasts");
    hd.ctx.notice("test", null);
    if (said() !== "Messages") throw new Error("at last the line says " + said());
    await key(KEY.b, "command");
    await must(() => shown(".lay-sidebar .msg").length === 1 && spot() === where, "the line did not come back to its place");

    // In a dialog a hint stands above its buttons.
    await key(KEY.n, "command", "shift");
    await must(() => dialogTitle() === "New Claude session", "no dialog");
    const folder = one('.ses-modal input[type="text"]') as HTMLInputElement;
    folder.value = "";
    await click(one(".ses-modal .ses-primary"));
    await must(() => /Choose a folder/.test(shown(".ses-modal-said")[0]?.textContent ?? ""), "the dialog does not say what is missing");
    if (env.pictures) await pictureAsIs(hd.ctx.theme() + "-message-in-a-dialog");
    await key(KEY.escape);
    await noDialog();
    hd.hush();

    // A session that waits for a word finds it, also when an error stood in the line the whole time.
    const app = await api.appEnv("TETHER_SMOKE_APP");
    if (!app) throw new Error("TETHER_SMOKE_APP is not set");
    hd.ctx.toast("The beds could not be saved", "error");
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    // Only what the check needs is printed: all that look tells is longer than the panel.
    let turn = 60;
    const steps = (what: string, more: string) => hd.shell!.sendText(appSays(app, what, "waited-$((" + ++turn + "+1))-", more));
    const done = () => must(() => hd.shell!.screenText().includes("waited-" + (turn + 1) + "-"), () => "the steps did not end; screen: " + gist(hd.shell!.screenText(), 12), 20000);
    steps('[{"do":"toast","text":"I begin"},{"do":"wait","for":"Moved to the attic"}]', "It is|did not");
    await must(() => shown(".msg-more").length === 1, "the words of the session are not counted", 15000);
    hd.ctx.toast("Moved to the attic");
    await done();
    if (!hd.shell!.screenText().includes("It is there.")) throw new Error("it was not found: " + gist(hd.shell!.screenText(), 12));
    // What stands in the line is told as a note, and its buttons are the person's.
    steps('[{"do":"look"}]', "beds could|Close this|in the line");
    await done();
    const read = hd.shell!.screenText().split("\n").filter((l) => !/grep|Select-String/.test(l)).join(" ");
    if (!read.includes("beds could not be saved") || /Close this message|button "The beds/.test(read)) throw new Error("of the line a session reads: " + gist(read, 12));
    hd.shell!.closeAll();
    if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();
    hd.hush();
    await click(one(".lay-claude .term-tab", "Draw the garden map"));
    return "an error keeps the line, a page has one place in the list, and a step finds what the line did not show";
  });

  const menuEntry = (text: string) => one(".ses-menu-item", text);
  /** How the lines of the menu bar stand, once the page has told it. */
  const menuBar = async () => (await sleep(250), api.menuShow([]));
  const inMenuBar = async (words: string) => {
    const all = await menuBar();
    const line = all.find((l) => l.label.toLowerCase() === words.toLowerCase()) ?? all.find((l) => l.label.toLowerCase().startsWith(words.toLowerCase()));
    if (!line) throw new Error("the menu bar has no " + words + ": " + all.map((l) => l.label).join(", "));
    return line;
  };
  /** One line of the menu bar. Nobody can open that here: this is what a press in it sends. */
  const wants = async (words: string) => {
    const line = await inMenuBar(words);
    if (!line.can) throw new Error(words + " is grey in the menu bar");
    await emit("tether://command", line.id);
    await sleep(100);
  };
  const viaMenu = (words: string) => () => wants(words);
  // The real one asks the network, and the system may ask the person about that, in front of this window.
  api.peerCheck = async () => [{ ok: true, text: "This Tether runs", help: "" }, { ok: null, text: "No machine is paired with this one", help: "Add one under Devices." }];
  const dialogs: [string, string, () => Promise<void>][] = [
    ["new-session", "New Claude session", async () => {
      await click(one(".idea-open"));
      await must(() => dialogTitle() === "New idea or task", "New opened no dialog");
      await click(one(".ses-modal button", "Empty session"));
    }],
    ["accounts-and-machines", "Settings", async () => {
      await click(one("[data-action=more]"));
      await click(menuEntry("Accounts & machines"));
    }],
    ["new-idea", "New idea or task", () => click(one(".idea-open"))],
    ["rename", "Rename session", async () => {
      await click(one(".ses-row", "Draw the garden map"), "right");
      await must(() => shown(".ses-menu").length === 1, "the right click opened no menu");
      await click(menuEntry("Rename"));
    }],
    ["add-a-machine", "Add a machine", async () => {
      await click(one(".ses-toggle button", "Devices"));
      await click(one(".dev-root button", "Add a machine"));
    }],
    ...(IS_MAC ? ([["phone", "Claude on your phone", viaMenu("Your Phone…")]] as [string, string, () => Promise<void>][]) : []),
    ["memory-map", "Memory map", viaMenu("Memory Map…")],
    ["check-the-connections", "Check the connections", viaMenu("Check the Connections…")],
    ["same-settings", "Same settings on my machines", viaMenu("Same Settings…")],
  ];
  await check("dialogs", async () => {
    const afterClick = new Set<string>();
    for (const [, title, go] of dialogs) {
      try {
        await go();
        await must(() => dialogTitle() === title, () => title + " did not open; there is " + dialogTitle());
        const box = dialog()!;
        await must(() => box.contains(document.activeElement), () => title + ": the keyboard is in " + named(document.activeElement));
        const r = box.getBoundingClientRect();
        if (r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight) throw new Error(title + " does not fit the window");
        await key(KEY.escape);
        await noDialog();
        afterClick.add(named(document.activeElement));
        // Opened while the session has the keyboard, it gives it back.
        one(".ses-toggle button", "Accounts").click();
        one(".lay-claude .term-pane .xterm-helper-textarea").focus();
        await keyboardIn(".lay-claude", "before " + title);
        still = true;
        await go();
        await must(() => dialogTitle() === title && dialog()!.contains(document.activeElement), () => title + " did not open again, or without the keyboard; there is " + dialogTitle());
        await key(KEY.escape);
        await noDialog();
        await keyboardIn(".lay-claude", "after " + title);
      } finally {
        still = false;
        if (dialog()) dialog()!.querySelector<HTMLElement>(".ses-modal-head button")?.click();
        one(".ses-toggle button", "Accounts").click();
      }
    }
    return dialogs.length + " dialogs open by click, close with Escape and give the keyboard back to the session; after a click on their button it is in " + [...afterClick].join(", ");
  });

  await check("menus", async () => {
    const files = hd.editor!.count();
    // What, where, an entry it must have, an entry to press and what that opens.
    const places: [string, () => HTMLElement, string, string, () => boolean][] = [
      ["a session", () => one(".ses-row", "Draw the garden map"), "Copy session id", "Rename", () => dialogTitle() === "Rename session"],
      ["an account", () => one(".ses-account", "Main"), "Log in", "Accounts & machines", () => dialogTitle() === "Settings"],
      ["a tab", () => one(".lay-claude .term-tab-active"), "Move to the start", "Rename", () => dialogTitle() === "Rename session"],
      ["a file", () => one(".ft-row", "README.md"), "Copy path", "Open", () => hd.editor!.count() === files + 1],
    ];
    const menus = () => shown(".ses-menu");
    for (const [what, el, entry, press, opened] of places) {
      const start = [inFront(), claude.count(), hd.editor!.count()].join();
      const openMenu = async () => {
        await click(el(), "right");
        await must(() => menus().length === 1, "no menu on " + what);
      };
      const closed = async (by: string) => {
        await must(() => menus().length === 0, by + " did not close the menu of " + what);
        await sleep(150);
        if (dialog()) throw new Error(by + " in the menu of " + what + " opened " + dialogTitle());
        const now = [inFront(), claude.count(), hd.editor!.count()].join();
        if (now !== start) throw new Error(by + " in the menu of " + what + " did something: " + start + " became " + now);
      };
      await openMenu();
      menuEntry(entry);
      const r = menus()[0].getBoundingClientRect();
      if (r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight) throw new Error("the menu of " + what + " leaves the window");
      await key(KEY.escape);
      await closed("Escape");
      // On the name in the top bar, where a click does nothing of its own.
      await openMenu();
      await click(one(".top-title"));
      await closed("a click beside it");
      // By keyboard alone: the first line that can be used, the last, back to the first, and a letter.
      await openMenu();
      const lines = shown(".ses-menu-item").filter((e) => !(e as HTMLButtonElement).disabled);
      const at = (e: HTMLElement, how: string) => must(() => document.activeElement === e, () => what + ", " + how + ": the keyboard is on " + gist(document.activeElement?.textContent ?? ""));
      await key(KEY.down);
      await at(lines[0], "the arrow down");
      await key(KEY.end);
      await at(lines[lines.length - 1], "End");
      await key(KEY.down);
      await at(lines[0], "round from the end");
      await key(KEY.up);
      await at(lines[lines.length - 1], "the arrow up");
      await key(KEY.home);
      await at(lines[0], "Home");
      const letter = press[0].toLowerCase();
      for (let i = 0; i < lines.length && document.activeElement !== menuEntry(press); i++) {
        await hand("type " + letter);
        if (!document.activeElement?.textContent?.toLowerCase().startsWith(letter)) throw new Error(what + ": " + letter + " led to " + document.activeElement?.textContent);
        await sleep(750); // a letter for itself, not the next one of a word
      }
      await key(KEY.enter);
      await must(() => opened() && menus().length === 0, "Enter did not press " + press + " in the menu of " + what);
      if (dialog()) await key(KEY.escape);
      await noDialog();
      await closeFiles();
    }
    return places.length + " menus, each: Escape, a click beside it, arrows, Home, End, a letter and Enter";
  });

  await check("signs", async () => {
    // The same sign for the same state, in the list and on the tab, and its time is true.
    const signIn = (el: HTMLElement) => el.querySelector<HTMLElement>(".sign")?.dataset.sign;
    const word = (el: HTMLElement) => el.querySelector(".ses-time")?.textContent ?? "";
    const tide = one(".ses-row", "Read the tide table");
    if (signIn(tide) !== "needs" || !/^asks, \d+m$/.test(word(tide))) throw new Error("the one that waits: " + signIn(tide) + ", " + word(tide));
    const times = one(".ses-row", "Check the harbour times");
    // Its registry does not say since when, so no number is made up.
    if (signIn(times) !== "work" || word(times) !== "working") throw new Error("the one that works: " + signIn(times) + ", " + word(times));
    const drawn = tide.querySelector(".sign")!.getBoundingClientRect();
    if (Math.round(drawn.width) !== 12 || Math.round(drawn.height) !== 12) throw new Error("the sign is " + drawn.width + " x " + drawn.height);

    const row = () => one(".ses-row", "Draw the garden map");
    const tab = () => one(".lay-claude .term-tab", "Draw the garden map");
    const both = (want: string, said: RegExp) =>
      must(() => signIn(tab()) === want && signIn(row()) === want && said.test(word(row())), () => "not " + want + ": the tab has " + signIn(tab()) + ", the row " + signIn(row()) + " and " + JSON.stringify(word(row())), 20000);
    await click(tab());
    await says("working", "term-tab-busy");
    await both("work", /^working$/);
    await says("blocked", "term-tab-waits");
    await both("needs", /^asks$/);
    if (env.pictures) await picture(hd.ctx.theme() + "-signs");
    // The queue leads to the tab that asks.
    one(".lay-claude .term-tab", "Give every plant its colour").click();
    await must(() => shown(".wts-row").some((r) => /Draw the garden map/.test(r.textContent ?? "")), "the queue does not have it");
    await click(one(".wts-row", "Draw the garden map").querySelector<HTMLElement>(".wts-go")!);
    await must(() => inFront().includes("Draw the garden map"), () => "the row led to " + inFront());
    // It stops while another tab is in front: that is news until somebody looks.
    claude.sendText("/state done:app=x\r");
    one(".lay-claude .term-tab", "Give every plant its colour").click();
    await both("done", /^finished$/);
    await click(tab());
    await both("ready", /^(now|\d+[mhd])$/);
    await says("idle", null);
    return "asks, working, finished, and ready again";
  });

  await check("the top bar", async () => {
    const text = (sel: string) => shown(sel)[0]?.textContent ?? "";
    const high = (sel: string, px: number) => {
      const h = one(sel).getBoundingClientRect().height;
      if (Math.round(h) !== px) throw new Error(sel + " is " + h + " high, not " + px);
    };
    high(".lay-top", 40);
    high(".lay-claude .term-strip", 36);
    const tab = (title: string) => one(".lay-claude .term-tab", title);
    await click(tab("Give every plant its colour"));
    await click(tab("Draw the garden map"));
    await says("idle", null);
    await must(() => /Draw the garden map/.test(text(".top-title")) && text(".top-state") === "ready", () => "it says " + text(".top-here"));
    const about = shown(".top-about > *").map((e) => e.textContent ?? "");
    if (about.length !== 3 || about.some((t) => !t) || !/garden-map$/.test(about[2])) throw new Error("account, machine and folder are " + about.join(" | "));
    for (const [sel, level] of [[".top-go", "never"], [".lay-top > [title^='Toggle sidebar']", "free"], [".lay-top > [title^='Toggle shell']", "free"], [".lay-top > [title^='Settings']", "free"], [".top-back", "ask"], [".top-folder", "each"]] as const)
      if (one(sel).dataset.agent !== level) throw new Error(sel + " is " + one(sel).dataset.agent);

    // Back leads to what was in front, and names it before.
    if (!/^Back to .*Give every plant/.test(one(".top-back").title)) throw new Error("Back says " + one(".top-back").title);
    await click(one(".top-back"));
    await must(() => inFront().includes("Give every plant"), () => "Back led to " + inFront());
    await keyboardIn(".lay-claude", "after Back");

    // Somebody else asks: the number comes, and no button moves.
    await click(tab("Draw the garden map"));
    const need = () => Number(shown(".top-needs-you .top-n")[0]?.textContent ?? 0);
    await sleep(300);
    const before = need();
    const places = () => shown(".lay-top > .icon-btn, .top-back").map((e) => Math.round(e.getBoundingClientRect().left)).join();
    const stood = places();
    await says("blocked", "term-tab-waits");
    // The one in front is in sight, so it is not counted.
    await sleep(300);
    if (need() !== before) throw new Error("the session in front is counted: " + need());
    await click(tab("Give every plant its colour"));
    await must(() => need() === before + 1, () => need() + " need you, before it were " + before);
    if (places() !== stood) throw new Error("the buttons moved from " + stood + " to " + places());
    // The terminals hear of it too.
    const put = (theme: "light" | "dark") => {
      document.documentElement.dataset.theme = theme;
      hd.ctx.emit("theme", theme);
    };
    if (env.pictures) for (const theme of ["light", "dark"] as const) {
      put(theme);
      await picture(theme + "-top-bar");
    }
    put(hd.ctx.theme());
    // Round and round, until it is this one's turn. One that has no tab yet gets one.
    const had = all(".lay-claude .term-tabs .term-tab");
    for (let i = 0; i <= before && !inFront().includes("Draw the garden map"); i++) {
      // One that runs elsewhere is asked about first, and nobody says yes here: the next press goes on.
      await (i % 2 ? click(one(".top-needs-you")) : key(KEY.y, "command"));
      await sleep(600);
    }
    if (!inFront().includes("Draw the garden map")) throw new Error("the number never led to the one that asks");
    if (need() !== before) throw new Error("the one in front is counted: " + need() + ", not " + before);
    for (const t of all(".lay-claude .term-tabs .term-tab").filter((x) => !had.includes(x))) {
      hd.ctx.scriptDialogs({ confirm: () => true });
      t.querySelector<HTMLElement>(".term-tab-close")!.click();
      await must(() => !t.isConnected, "a tab that the number opened did not close");
      hd.ctx.scriptDialogs({});
    }
    await click(tab("Draw the garden map"));
    // It stops out of sight: that is news, in grey.
    claude.sendText("/state done:app=x\r");
    tab("Give every plant its colour").click();
    await must(() => text(".top-finished") === "1 finished", () => "after it stopped the bar says " + JSON.stringify(text(".top-counts")));
    await click(one(".top-finished"));
    await must(() => inFront().includes("Draw the garden map") && !shown(".top-finished").length, "the finished one did not come to the front");
    await says("idle", null);

    // What is larger or smaller leaves the title and the buttons.
    const whole = (when: string) => {
      for (const sel of [".lay-top > .icon-btn", ".top-back"]) for (const el of shown(sel)) {
        const r = el.getBoundingClientRect();
        if (r.right > innerWidth || r.width < 24) throw new Error(when + " a button of the top bar is cut");
      }
      if (one(".top-title").getBoundingClientRect().width < 60) throw new Error(when + " the title has " + one(".top-title").getBoundingClientRect().width + " points");
    };
    await resize(SMALL);
    whole("in a small window");
    await key(KEY.b, "command");
    await sleep(400);
    whole("in a small window with the other part");
    if (env.pictures) await picture(hd.ctx.theme() + "-small-without-sidebar");
    await wants("150%");
    await sleep(400);
    whole("small, at 150%");
    if (env.pictures) await picture(hd.ctx.theme() + "-small-text-150");
    await wants("100%");
    await key(KEY.b, "command");
    await resize(LARGE);
    return "says " + about.join(", ");
  });

  await check("go to anything", async () => {
    const tab = (title: string) => one(".lay-claude .term-tab", title);
    const field = () => one(".go-field") as HTMLInputElement;
    const chosen = () => one('.go-row[aria-selected="true"]').textContent ?? "";
    const heads = () => shown(".go-list h3").map((e) => e.firstChild?.textContent).join();
    const opens = async () => {
      await key(KEY.p, "command");
      await must(() => dialogTitle() === "Go to anything" && document.activeElement === field(), () => "Cmd+P opened " + dialogTitle() + ", the keyboard is in " + named(document.activeElement));
    };
    const looksFor = async (words: string) => {
      field().select();
      await hand("type " + words);
    };
    await click(tab("Give every plant its colour"));
    await click(tab("Draw the garden map"));
    await opens();
    if (dialog()!.dataset.agent !== "never") throw new Error("a session may press in it");
    if (field().value) throw new Error("the field holds " + field().value);
    // Nothing typed: who needs the person comes first, then where they came from.
    if (!/^Needs you,Before this,Open/.test(heads()) || !chosen().includes("Read the tide table")) throw new Error("at first it has " + heads() + ", chosen is " + chosen());
    if (new Set(shown(".go-row").map((r) => r.querySelector(".go-title")?.textContent)).size !== shown(".go-row").length) throw new Error("something stands there twice");
    if (env.pictures) {
      const usual = hd.ctx.theme();
      for (const theme of [usual === "dark" ? "light" : "dark", usual] as const) {
        document.documentElement.dataset.theme = theme;
        hd.ctx.emit("theme", theme);
        await picture(theme + "-go");
      }
    }
    await key(KEY.down);
    if (!chosen().includes("Give every plant")) throw new Error("the arrow down led to " + chosen());
    await key(KEY.enter);
    await must(() => !dialog() && inFront().includes("Give every plant"), () => "Enter led to " + inFront());
    await keyboardIn(".lay-claude", "after Enter");

    // By some letters, in any order, of the title and of what stands beside it.
    await opens();
    await looksFor("map draw");
    await must(() => shown(".go-row").length === 1 && chosen().includes("Draw the garden map"), () => "for 'map draw' there is " + gist(shown(".go-row").map((r) => r.textContent).join("; ")));
    // What can be done with it, and back to the field.
    await key(KEY.right);
    await must(() => shown(".ses-menu").length === 1 && !!document.activeElement?.closest(".ses-menu"), "the arrow right opened no menu");
    if (shown(".ses-menu-item").some((e) => e.dataset.agent !== "never")) throw new Error("a session may press in the menu");
    if (env.pictures) await picture(hd.ctx.theme() + "-go-menu");
    await key(KEY.escape);
    await must(() => !shown(".ses-menu").length && document.activeElement === field(), () => "after the menu the keyboard is in " + named(document.activeElement) + ", the dialog is " + dialogTitle());
    // It asks what its own line asks.
    await key(KEY.right);
    await click(one(".ses-menu-item", "Rename"));
    await must(() => dialogTitle() === "Rename session", () => "Rename opened " + dialogTitle());
    await key(KEY.escape);
    await noDialog();

    // A command, a file of the list, a project.
    await opens();
    await looksFor("contrast");
    await key(KEY.enter);
    await must(() => document.documentElement.dataset.contrast === "more", "no more contrast");
    await opens();
    await looksFor("contrast");
    await must(() => /on$/.test(chosen()), () => "it does not say that it is on: " + chosen());
    await key(KEY.enter);
    await must(() => !document.documentElement.dataset.contrast, "more contrast stayed");
    await opens();
    await looksFor("readme");
    await must(() => heads() === "Files", () => "for a file there is " + heads());
    await key(KEY.enter);
    await must(() => hd.editor!.count() === 1, "the file did not open");
    await closeFiles();
    await opens();
    await looksFor("garden");
    await must(() => shown(".go-row").length > 1, () => "for 'garden' there is " + heads());
    if (env.pictures) await picture(hd.ctx.theme() + "-go-letters");
    // Words that fit nothing begin something new.
    await looksFor("water the kale");
    await must(() => !shown(".go-row").length && /Nothing fits/.test(one(".go-none").textContent ?? ""), "it does not say that nothing fits");
    if (env.pictures) await picture(hd.ctx.theme() + "-go-nothing");
    await key(KEY.enter);
    await must(() => dialogTitle() === "New idea or task" && dialog()!.querySelector("textarea")!.value === "water the kale", () => "Enter opened " + dialogTitle());
    dialog()!.querySelector("textarea")!.select();
    await key(KEY.del);
    await key(KEY.escape);
    await noDialog();

    // By its button, in a small window and with large text; and a click beside it closes it.
    await wants("150%");
    await resize(SMALL);
    await click(one(".top-go"));
    await must(() => dialogTitle() === "Go to anything", "its button opened nothing");
    const r = dialog()!.getBoundingClientRect();
    if (r.left < 0 || r.right > innerWidth || r.bottom > innerHeight) throw new Error("it does not fit a small window");
    if (env.pictures) await picture(hd.ctx.theme() + "-go-small-text-150");
    await hand(`click 12 ${innerHeight - 12} ${innerHeight}`);
    await noDialog();
    await wants("100%");
    await resize(LARGE);
    return "by letters, arrows, Enter and its menu";
  });

  await check("settings", async () => {
    const names = () => shown(".set nav button");
    const part = async (name: string) => {
      await click(names().find((b) => b.textContent === name)!);
      await must(() => shown(".set nav [aria-current]")[0]?.textContent === name && !!shown(".set [data-setting]").length, () => name + " showed nothing");
    };
    const of = (id: string) => one(`.set [data-setting="${id}"]`);
    const opens = async () => {
      await key(KEY.comma, "command");
      await must(() => dialogTitle() === "Settings" && !!document.activeElement?.closest(".set nav"), () => "Cmd+, opened " + dialogTitle() + ", the keyboard is in " + named(document.activeElement));
    };
    const theme = hd.ctx.theme();
    /** Everything a session could fill in without being asked: it saves nothing by itself, only its button does. */
    let fields = 0;
    const untouched = async (where: string) => {
      for (const el of shown(".set section input, .set section select, .set section textarea, .set section button")) {
        const t = tier(el);
        if (t === "never") continue; // refused, whatever is filled in
        if (t !== "each") throw new Error(where + ": nobody is asked about " + named(el));
        if (!isField(el)) continue; // it can only be pressed, and each press is asked about
        fields++;
        const kept = () => JSON.stringify(Object.entries(localStorage).sort());
        const calls: string[] = [];
        const was = { ...api };
        for (const [name, f] of Object.entries(was)) if (/^(set|add|remove|own(?!About|Open)|peer(?!List|Check)|rename|write)/.test(name)) Object.assign(api, { [name]: (...a: unknown[]) => (calls.push(name), (f as (...a: unknown[]) => unknown)(...a)) });
        const field = el as HTMLInputElement | HTMLSelectElement;
        const [value, before] = [field.value, kept()];
        try {
          if (field instanceof HTMLSelectElement) field.selectedIndex = field.options.length - 1;
          else field.value = "smoke";
          for (const type of ["input", "change"]) field.dispatchEvent(new Event(type, { bubbles: true }));
          await sleep(300);
          if (calls.length || kept() !== before) throw new Error(where + ": " + named(el) + " saves by itself: " + (calls.join() || "on this device"));
        } finally {
          Object.assign(api, was);
          field.value = value;
          field.dispatchEvent(new Event("input", { bubbles: true }));
        }
      }
    };
    await click(one(".lay-claude .term-tab", "Draw the garden map"));
    await opens();
    // Every entry of the list stands in its part, for no more than what a session may do with it, and nothing else does.
    let n = 0;
    for (const id of PART_IDS) {
      await part(PARTS[id]);
      const want = entries(IS_MAC, id);
      await must(() => shown(".set [data-setting]").length === want.length, () => PARTS[id] + " has " + shown(".set [data-setting]").map((e) => e.dataset.setting));
      await sleep(400); // the accounts have come
      await untouched(PARTS[id]);
      for (const e of want) if (tier(of(e.id)) !== e.level) throw new Error(e.name + " is " + tier(of(e.id)) + ", not " + e.level);
      const pane = one(".set section");
      if (pane.scrollWidth > pane.clientWidth) throw new Error(PARTS[id] + " is wider than its place");
      n += want.length;
      if (env.pictures) await picture(theme + "-settings-" + id);
    }
    // What only stood in the old dialog of accounts and machines.
    await part("Accounts");
    await must(() => [/Remote Control/, /Log in/, /Config folder/, /Add account/].every((w) => w.test(one(".set section").textContent ?? "")), () => "the accounts say " + gist(one(".set section").textContent ?? "", 12));
    await click(one(".set section button", "Switch at a limit"));
    await must(() => /worst case an account/.test(of("switch").textContent ?? "") && /Add a combination|It takes two/.test(of("switch").textContent ?? ""), () => "switching says " + gist(of("switch").textContent ?? "", 12));
    await part("Machines");
    if (![/Pair with a code/, /over ssh/, /Add machine/].every((w) => w.test(one(".set section").textContent ?? ""))) throw new Error("the machines say " + gist(one(".set section").textContent ?? "", 12));

    // By arrows; and each choice does what its line in the menu bar does, is kept, and shows here.
    await key(KEY.home);
    await must(() => names()[0].getAttribute("aria-current") === "true" && document.activeElement === names()[0], () => "Home led to " + named(document.activeElement));
    await key(KEY.down);
    await must(() => names()[1].getAttribute("aria-current") === "true", "the arrow down did not go to the keys");
    await key(KEY.up);
    const root = document.documentElement.dataset;
    const other = theme === "dark" ? "Light" : "Dark";
    const on = (id: string, text: string) => one(`.set [data-setting="${id}"] button`, text).getAttribute("aria-pressed") === "true";
    await click(one('.set [data-setting="theme"] button', other));
    await must(() => hd.ctx.theme() === other.toLowerCase() && on("theme", other), () => "the theme is " + hd.ctx.theme());
    if (localStorage.getItem("tether.own.theme") !== other.toLowerCase()) throw new Error("the theme is not kept");
    if (env.pictures) await picture(other.toLowerCase() + "-settings-look");
    await click(one('.set [data-setting="theme"] button', other === "Light" ? "Dark" : "Light"));
    const box = (id: string) => of(id).querySelector<HTMLInputElement>("input")!;
    await click(box("contrast"));
    await must(() => root.contrast === "more" && box("contrast").checked && mine().here.contrast, "no more contrast");
    await click(box("contrast"));
    await must(() => !root.contrast && !box("contrast").checked, "more contrast stayed");
    await click(one('.set [data-setting="apart"] button', "Larger"));
    await must(() => /1 step larger/.test(of("apart").textContent ?? ""), () => "terminal and files say " + of("apart").textContent);
    await click(one('.set [data-setting="apart"] button', "Smaller"));
    await must(() => /as the rest/.test(of("apart").textContent ?? "") && mine().here.apart === 0, "terminal and files did not come back");
    await part("Sessions");
    const days = of("archive").querySelector("select")!;
    const had = days.value;
    for (const v of [had === "30" ? "7" : "30", had]) {
      days.value = v;
      days.dispatchEvent(new Event("change", { bubbles: true }));
      await sleep(150);
      if (String(mine().archiveDays) !== v) throw new Error("the archive takes " + mine().archiveDays + " days, not " + v);
    }
    await click(box("sorted"));
    await must(() => mine().here["sorted-claude"], "the tabs do not sort themselves");
    await click(box("sorted"));
    await must(() => !mine().here["sorted-claude"], "the tabs still sort themselves");
    // What has a dialog of its own opens over it, and leads back.
    await part("Machines");
    await click(one('.set [data-setting="same-settings"] button'));
    await must(() => dialogTitle() === "Same settings on my machines", () => "Same settings opened " + dialogTitle());
    await key(KEY.escape);
    await must(() => dialogTitle() === "Settings" && dialog()!.contains(document.activeElement), () => "after it there is " + dialogTitle() + ", the keyboard is in " + named(document.activeElement));
    await part("Apps");
    const apps = () => of("apps").querySelectorAll(".set-line").length;
    const many = apps();
    await click(one('.set [data-setting="apps"] .set-line button'));
    await click(one(".ses-menu-item", "Remove button"));
    await must(() => apps() === many - 1, "the app stayed");
    await click(one('.set [data-setting="apps"] button', "Add…"));
    await click(shown(".ses-menu-item")[0]);
    await must(() => apps() === many, "the app did not come back");
    await key(KEY.escape);
    await noDialog();
    await keyboardIn(".lay-claude", "after the settings");

    // From "Go to anything", at the entry.
    await key(KEY.p, "command");
    await must(() => !!document.activeElement?.matches(".go-field"), "Cmd+P opened nothing");
    await hand("type archive inactive");
    await key(KEY.enter);
    await must(() => dialogTitle() === "Settings" && !!document.activeElement?.closest('[data-setting="archive"]'), () => "it led to " + dialogTitle() + ", " + named(document.activeElement));
    await key(KEY.escape);
    await noDialog();

    // Large text in a small window.
    await wants("150%");
    await resize(SMALL);
    await click(one(".lay-top > [title^='Settings']"));
    await must(() => dialogTitle() === "Settings", "its button opened nothing");
    await part("Look");
    const r = dialog()!.getBoundingClientRect();
    if (r.left < 0 || r.right > innerWidth || r.bottom > innerHeight) throw new Error("it does not fit a small window");
    if (one(".set section").scrollWidth > one(".set section").clientWidth) throw new Error("in a small window the look is cut");
    if (env.pictures) await picture(theme + "-settings-small-text-150");
    await key(KEY.escape);
    await noDialog();
    await wants("100%");
    await resize(LARGE);

    // A session that opens them reads what stands there, and what was the person's alone in the menu bar still is.
    const app = await api.appEnv("TETHER_SMOKE_APP");
    if (!app) throw new Error("TETHER_SMOKE_APP is not set");
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    const said = async (what: string, more: string, round: number) => {
      hd.shell!.sendText(appSays(app, what, "set-$((" + round + "+1))-", more));
      await must(() => hd.shell!.screenText().includes("set-" + (round + 1) + "-"), () => "the steps did not end; screen: " + gist(hd.shell!.screenText(), 12), 20000);
      return hd.shell!.screenText().split("\n").filter((l) => !/grep|Select-String/.test(l)).join(" ");
    };
    const look = await said('[{"do":"press","name":"More of the sidebar"},{"do":"press","name":"Accounts & machines..."},{"do":"press","name":"Look"},{"do":"look","part":"dialog"}]', "More contrast|Dark", 80);
    if (!/More contrast.*alone/.test(look) || !/"Dark".*alone/.test(look)) throw new Error("of the look a session reads: " + gist(look, 12));
    const no = await said('[{"do":"press","name":"Sessions"},{"do":"fill","name":"Archive inactive sessions","text":"Never"}]', "alone|Filled", 90);
    if (!/alone/.test(no) || /Filled/.test(no) || String(mine().archiveDays) !== had) throw new Error("a session changed the archive to " + mine().archiveDays + ": " + gist(no, 12));
    dialog()?.querySelector<HTMLElement>(".ses-modal-head button")?.click();
    await noDialog();
    hd.shell!.closeAll();
    if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();
    if (fields < 3) throw new Error("only " + fields + " fields were filled in");
    return n + " entries in " + PART_IDS.length + " parts; of " + fields + " fields that a session may fill in none saves by itself";
  });

  await check("splitters", async () => {
    const side = one(".lay-body > .lay-split");
    const width = () => Math.round(one(".lay-sidebar").getBoundingClientRect().width);
    if (Math.round(side.getBoundingClientRect().width) !== 1) throw new Error("the line is " + side.getBoundingClientRect().width + " wide");
    // It is caught beside the line too.
    const r = side.getBoundingClientRect();
    for (const by of [-3, 2]) if (document.elementFromPoint(r.left + by, r.top + 200) !== side) throw new Error("not caught " + by + " beside the line");
    side.focus();
    const start = width();
    await key(KEY.right);
    await must(() => width() === start + 16, () => "the arrow made " + start + " to " + width());
    await key(KEY.left);
    await key(KEY.left);
    await must(() => width() === start - 16, () => "the arrow back made it " + width());
    await key(KEY.enter);
    await must(() => width() === 300, () => "Enter made it " + width());
    if (document.activeElement !== side) throw new Error("the splitter lost the keyboard");
    const share = one(".lay-sidebar > .lay-split");
    share.focus();
    const high = () => Math.round(one(".lay-section-sessions").getBoundingClientRect().height);
    const was = high();
    await key(KEY.down);
    await must(() => Math.abs(high() - was - 16) <= 1, () => "the arrow down made " + was + " to " + high());
    if (env.pictures) await picture(hd.ctx.theme() + "-splitter");
    await key(KEY.enter);
    await must(() => Math.abs(high() - was) <= 1, () => "Enter made " + was + " to " + high());
    return "by 16 points, and back with Enter";
  });

  await check("questions of Tether", async () => {
    // Yes and no in its own dialog: the person's alone, Escape is no, and typed words are not lost by a click beside it.
    hd.ctx.scriptDialogs(null);
    try {
      await open("Count the rows");
      const n = claude.count();
      const asks = async (title: string) => {
        await must(() => dialogTitle() === title, () => title + " did not open; there is " + dialogTitle());
        const box = dialog()!;
        if (box.dataset.agent !== "never") throw new Error("a session may answer " + title);
        await must(() => box.contains(document.activeElement), () => title + ": the keyboard is in " + named(document.activeElement));
      };
      await sleep(400);
      await key(KEY.w, "command");
      await asks("Close tab");
      if (env.pictures) await picture(hd.ctx.theme() + "-question");
      await key(KEY.escape);
      await noDialog();
      if (claude.count() !== n) throw new Error("Escape closed the tab");
      await keyboardIn(".lay-claude", "after Escape");
      await sleep(400);
      await key(KEY.w, "command");
      await asks("Close tab");
      await key(KEY.enter);
      await must(() => claude.count() === n - 1, "Enter did not close the tab");

      await click(one(".idea-open"));
      await must(() => dialogTitle() === "New idea or task", "no dialog");
      const beside = () => hand(`click 12 ${Math.round(innerHeight / 2)} ${innerHeight}`);
      await must(() => !!document.activeElement?.matches("textarea"), () => "the keyboard is in " + named(document.activeElement));
      await hand("type beans");
      await beside();
      await sleep(300);
      const field = dialog()?.querySelector<HTMLTextAreaElement>("textarea");
      if (!/beans/i.test(field?.value ?? "")) throw new Error("after a click beside the dialog: " + JSON.stringify(field?.value) + ", in front " + dialogTitle());
      if (document.activeElement !== field) throw new Error("the field lost the keyboard to " + named(document.activeElement));
      await key(KEY.escape);
      await noDialog();
      await click(one(".idea-open"));
      await must(() => dialogTitle() === "New idea or task", "no dialog again");
      await beside();
      await noDialog();
      return "Close tab by keyboard, and a click beside a dialog with and without words in it";
    } finally {
      hd.ctx.scriptDialogs({});
    }
  });

  await check("closing a tab", async () => {
    const texts: string[] = [];
    let answer = false;
    hd.ctx.scriptDialogs({ confirm: (text) => (texts.push(text), answer) });
    try {
      await click(one(".lay-claude .term-tab", "Name the beds"));
      const n = claude.count();
      await key(KEY.w, "command");
      await must(() => texts.length === 1, "Cmd+W asked nothing");
      await sleep(400);
      if (claude.count() !== n || texts.length !== 1) throw new Error(claude.count() + " tabs and " + texts.length + " questions after Cancel");
      await keyboardIn(".lay-claude", "after Cancel");
      answer = true;
      await key(KEY.w, "command");
      await must(() => claude.count() === n - 1, "the tab did not close");
      await keyboardIn(".lay-claude", "in the next tab");
      return JSON.stringify(texts[0]) + ", then " + inFront() + " is in front";
    } finally {
      hd.ctx.scriptDialogs({});
    }
  });

  /** What can cut an element: the window, and everything around it that hides what sticks out. */
  const holders = (el: Element) => {
    const all: Box[] = [{ left: 0, top: 0, right: innerWidth, bottom: innerHeight }];
    for (let p = el.parentElement; p; p = p.parentElement) if (getComputedStyle(p).overflow !== "visible") all.push(p.getBoundingClientRect());
    return all;
  };
  /** Which of the two show beside the sidebar. */
  const sides = () => (hd.editor!.count() && shown(".lay-editor").length ? "file " : "") + (shown(".lay-claude").length ? "claude" : "");
  /** Everything that must be there in any window can be seen and is not covered. */
  const reachable = (): string => {
    const cut: string[] = [];
    const need = [".lay-top > .icon-btn", ".top-back", ".idea-open", ".ses-toolbar button", ".lay-tab", ".lay-fold", ".docs-links button", ".apps-row button"];
    if (/claude/.test(sides())) need.push(".lay-claude .term-tab-active", ".lay-claude .term-plus");
    if (/file/.test(sides())) need.push(".ed-tab.is-active");
    if (sides() === "file " || (hd.editor!.count() && sides() === "claude")) need.push(".lay-room button");
    for (const sel of need) {
      if (!shown(sel).length) throw new Error("gone: " + sel);
      for (const el of shown(sel)) {
        const r = el.getBoundingClientRect();
        const what = sel + ' "' + (el.textContent || el.title).trim() + '"';
        const left = leftOf(r, holders(el));
        const wide = left ? left.right - left.left : 0, high = left ? left.bottom - left.top : 0;
        const whole = wide >= r.width - 2 && high >= r.height - 2;
        // A window made smaller cuts the tab in front today, and leaves enough to know it by.
        const tab = !!el.closest(".term-tabs") && wide >= 60 && high >= r.height - 2;
        if (!left || !(whole || tab)) throw new Error(what + " is cut: " + Math.round(wide) + " x " + Math.round(high) + " of " + Math.round(r.width) + " x " + Math.round(r.height) + " points show");
        if (!whole) cut.push(Math.round(wide) + " of " + Math.round(r.width) + " points of the tab in front show");
        const top = document.elementFromPoint((left.left + left.right) / 2, (left.top + left.bottom) / 2);
        if (!el.contains(top)) throw new Error(what + " is covered by " + named(top));
      }
    }
    if (document.documentElement.scrollWidth > innerWidth) throw new Error("the page is wider than the window");
    if (!/claude/.test(sides())) return innerWidth + " x " + innerHeight + ": the file alone";
    const screen = one(".lay-claude .xterm-screen").getBoundingClientRect();
    const pane = one(".lay-claude .term-pane").getBoundingClientRect();
    if (screen.right > pane.right + 1 || screen.bottom > pane.bottom + 1) throw new Error("the terminal is larger than its place");
    const cell = one(".lay-claude .xterm-rows > div").getBoundingClientRect().height;
    if (pane.height - screen.height > 3 * cell) throw new Error("the terminal did not grow with its place");
    return innerWidth + " x " + innerHeight + ": terminal " + Math.round(screen.width) + " x " + Math.round(screen.height) + ", " + shown(".ses-row").filter((e) => e.getBoundingClientRect().bottom <= one(".ses-list").getBoundingClientRect().bottom).length + " sessions in sight" + cut.map((c) => ", " + c).join("");
  };
  await check("small and large window", async () => {
    const said = [reachable()];
    await resize(SMALL);
    said.push(reachable());
    hd.ctx.openFile("local", env.cwd + "/README.md");
    await must(() => hd.editor!.count() === 1 && shown(".ed-tab.is-active").length === 1, "the file did not open");
    // One at a time: the one asked for last, by opening it, on the switch, or by going to a session.
    const shows = (want: string, when: string) => must(() => sides() === want, () => when + " " + (sides() || "nothing") + " shows, not " + want);
    const pressed = () => shown(".lay-room button").filter((b) => b.getAttribute("aria-pressed") === "true").map((b) => b.textContent).join();
    await shows("file ", "after opening a file");
    await sleep(600);
    said.push("with a file " + reachable());
    await click(one(".ses-row", "Draw the garden map"));
    await shows("claude", "after a click on a session");
    await keyboardIn(".lay-claude", "after a click on a session");
    await sleep(600);
    said.push("with Claude " + reachable());
    await click(one(".lay-room button", "File"));
    await shows("file ", "after File");
    if (document.activeElement?.closest(".lay-claude")) throw new Error("the hidden terminal kept the keyboard");
    await click(one(".lay-room button", "Claude"));
    await shows("claude", "after Claude");
    await keyboardIn(".lay-claude", "after Claude");
    await click(one(".lay-room button", "Both"));
    await shows("file claude", "after Both");
    if (pressed() !== "Both") throw new Error("marked on the switch: " + pressed());
    if (env.pictures) await picture(hd.ctx.theme() + "-small-side-by-side");
    // A double click on the splitter gives the rule back.
    one(".lay-row > .lay-split").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    await must(() => !/ claude/.test(sides()), "the rule did not come back");
    await resize(LARGE);
    await shows("file claude", "in the large window");
    if (shown(".lay-room").length) throw new Error("the switch stands there although both fit");
    said.push("with a file " + reachable());
    await click(one(".ed-tab.is-active .ed-tab-close"));
    await must(() => hd.editor!.count() === 0, "the file did not close");
    return said.join("; ");
  });

  await check("a full disk and a new Claude Code", async () => {
    hd.hush();
    const said = () => one(".msg .msg-text").textContent ?? "";
    const themes = async (name: string) => {
      for (const theme of ["light", "dark"]) {
        document.documentElement.dataset.theme = theme;
        if (env.pictures) await pictureAsIs(theme + "-" + name);
      }
      document.documentElement.dataset.theme = hd.ctx.theme();
    };
    const whole = () => {
      const el = one(".msg .msg-text");
      if (el.scrollWidth > el.clientWidth) throw new Error("the line is too narrow for: " + said());
    };
    const GB = 1024 ** 3;
    let pressed = 0;
    for (const [level, free, name] of [[1, 4.2, "disk-low"], [2, 0.6, "disk-nearly-full"]] as const) {
      // Not "local": the real watch looks at that once a minute, and would take this away.
      tellDisk(hd.ctx, "smoke", warning({ free: free * GB, total: 500 * GB, level }, HERE), () => {
        pressed++;
        tellDisk(hd.ctx, "smoke", null, () => {});
      });
      if (!/^Disk .*: (4\.2 GB|614 MB) /.test(said())) throw new Error("the line says " + said());
      whole();
      await themes(name);
      await sleep(CAREFUL_MS + 200);
      await click(one(".msg-do"));
      await must(() => pressed === level && said() === "Messages", () => "after OK the line says " + said());
    }

    const lines = ["Added the command /beds, which draws a map of the garden", "The key Ctrl+G now opens the list of tools", 'The tool "Rake" takes a second folder', "Fixed a session that stopped at the third row"];
    const news = { from: "2.1.9", to: "2.1.10", new: ["command:/beds", "tool:Rake"], gone: ["setting:oldBeds"], lines, bench: "passed" };
    const found = { folder: env.cwd, repository: "example-org/tether", known: "2.1.8", begun: false, text: JSON.stringify(news) };
    const n = offer(found, null)!;
    let answer: string | null | undefined;
    hd.ctx.scriptDialogs(null);
    source.tell(hd.ctx, n, found, () => void source.choose(hd.ctx, n, found, "Main").then((a) => (answer = a)));
    try {
      if (said() !== "Claude Code 2.1.10 is out") throw new Error("the line says " + said());
      whole();
      await themes("claude-code-is-new");
      await sleep(CAREFUL_MS + 200);
      await click(one(".msg-do"));
      await must(() => dialogTitle() === "Claude Code 2.1.10", "no question came");
      await themes("dialog-claude-code");
      await key(KEY.escape);
      await noDialog();
      await must(() => answer === null, "Escape was taken for " + answer);
    } finally {
      source.untell(hd.ctx);
      hd.ctx.scriptDialogs({});
    }
  });

  // ---------------------------------------------------------------- pictures
  from("pictures");
  const view = async (name: string) => (one(".ses-toggle button", name).click(), sleep(300));
  const lower = async (name: string, sel: string) => {
    // One that is open would fold.
    if (!shown(sel).length) one(".lay-tab", name).click();
    await must(() => shown(sel).length > 0, name + " did not show", 10000);
  };
  const press = (k: string) => document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  const files: [string, string][] = [["file-markdown", "README.md"], ["file-code", "src/beds.js"], ["file-table", "beds.csv"]];

  /** Every colour a program can choose, and dimmed text, in the terminal panel. */
  const paint = async () => {
    if (IS_WINDOWS) {
      hd.shell!.sendText("clear; $e = [char]27; 0..7 | % { \"$e[3${_}m colour $_ $e[9${_}mbright $_ $e[0m$e[4${_}m ground $e[0m\" }; \"$e[2mdimmed text$e[0m usual $e[2;31mdimmed red$e[0m $e[38;5;255mnearly white$e[0m $e[38;2;255;255;150mpale$e[0m\"\r");
    } else hd.shell!.sendText("clear; for i in 0 1 2 3 4 5 6 7; do printf '\\033[3%dm colour %d \\033[9%dmbright %d \\033[0m\\033[4%dm ground \\033[0m\\n' $i $i $i $i $i; done; printf '\\033[2mdimmed text\\033[0m usual \\033[2;31mdimmed red\\033[0m \\033[38;5;255mnearly white\\033[0m \\033[38;2;255;255;150mpale\\033[0m\\n'\r");
    await must(() => all(".lay-shell .xterm-dim").length > 0, "nothing was painted");
    await sleep(300);
  };

  for (const theme of ["light", "dark"]) {
    await check("pictures, " + theme, async () => {
      if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
      if (!claude.count()) await open("Draw the garden map");
      if (hd.ctx.theme() !== theme) await wants(theme === "light" ? "Light" : "Dark");
      await must(() => document.documentElement.dataset.theme === theme && hd.ctx.theme() === theme, "the theme did not change");
      const ground = getComputedStyle(one(".lay-claude .xterm-scrollable-element")).backgroundColor;
      const dark = Number(/\d+/.exec(ground)?.[0]) < 128;
      if (dark !== (theme === "dark")) throw new Error("the terminal kept its colours: " + ground);
      let n = 0;
      const save = async (name: string) => (n++, picture(theme + "-" + name));

      await view("Accounts");
      await lower("Files", ".ft-row");
      await save("accounts");
      for (const v of ["Projects", "Recent", "Devices"]) {
        await view(v);
        await save(v.toLowerCase());
      }
      await view("Accounts");
      one(".ses-foot").click();
      await save("archive");
      one(".ses-foot").click();
      await lower("Pull requests", ".prs-row");
      await save("pull-requests");
      await lower("Questions", ".shf-root");
      await save("questions");
      await lower("Files", ".ft-row");

      for (const [name, title, go] of dialogs) {
        await go();
        await must(() => dialogTitle() === title, title + " did not open");
        await sleep(600);
        await save("dialog-" + name);
        press("Escape");
        await noDialog();
        await view("Accounts");
      }
      one(".ses-row", "Draw the garden map").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 160, clientY: 220 }));
      await save("menu");
      press("Escape");

      hd.ctx.openShell("local", env.cwd);
      await must(() => shown(".lay-shell").length === 1, "no terminal panel");
      await sleep(800);
      await paint();
      const dim = all(".lay-shell .xterm-dim").find((e) => /dimmed text/.test(e.textContent ?? ""));
      const probe = document.body.appendChild(document.createElement("i"));
      probe.style.color = "var(--t-dim)";
      const [is, wanted] = [dim && getComputedStyle(dim).color, getComputedStyle(probe).color];
      probe.remove();
      if (is !== wanted) throw new Error("dimmed text is " + is + ", not " + wanted);
      await save("terminal-panel");
      hd.shell!.closeAll();
      if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();

      for (const [name, path] of files) {
        const had = hd.editor!.count();
        hd.ctx.openFile("local", env.cwd + "/" + path);
        await must(() => hd.editor!.count() === had + 1 && !shown(".ed-loading").length, path + " did not open");
        await sleep(400);
        await save(name);
      }
      await resize(SMALL);
      await save("small-with-file");
      await closeFiles();
      await save("small");
      // A low window folds the lower part by itself, so that the sessions stay in sight.
      const box = one(".lay-section-sessions").getBoundingClientRect();
      const seen = shown(".ses-row").filter((r) => r.getBoundingClientRect().bottom <= box.bottom).length;
      if (seen < 3) throw new Error("only " + seen + " sessions are in sight in a small window");
      await resize(LARGE);
      return n + " pictures";
    });
  }

  await check("the choices of the menu bar", async () => {
    // Two choices beside light and dark. Both are kept, and both can be taken back.
    const root = document.documentElement.dataset;
    const ground = () => getComputedStyle(document.body).backgroundColor;
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    await paint();
    hd.ctx.openFile("local", env.cwd + "/" + files[1][1]);
    await must(() => hd.editor!.count() === 1 && !shown(".ed-loading").length, "no file");
    const usual = ground();
    for (const theme of ["dark", "light"]) {
      if (hd.ctx.theme() !== theme) await wants("Light");
      await wants("Colours of before");
      if (root.colours !== "before") throw new Error("the colours of before did not come");
      if (theme === "dark" && ground() === usual) throw new Error("the ground stayed " + usual);
      if (env.pictures) await picture(theme + "-colours-of-before");
      await wants("Colours of before");
      if (root.colours) throw new Error("the colours of before stayed");
      await wants("More contrast");
      if (root.contrast !== "more") throw new Error("no more contrast");
      if (env.pictures) await picture(theme + "-more-contrast");
      const ticks = (await menuBar()).filter((l) => l.on && l.id !== "calm").map((l) => l.label);
      if (String(ticks) !== [theme === "dark" ? "Dark" : "Light", "More Contrast", "100%"].join()) throw new Error("ticks at " + ticks);
      await wants("More contrast");
      if (root.contrast) throw new Error("more contrast stayed");
    }
    await wants("Dark");
    hd.shell!.closeAll();
    await closeFiles();
    return "there and back, in light and dark";
  });

  /** What the terminals are told about their size while something is done. */
  const sizes = async (what: () => Promise<unknown>): Promise<[number, number][]> => {
    const told: [number, number][] = [];
    const was = api.ptyResize;
    api.ptyResize = (id, cols, rows) => (told.push([cols, rows]), was(id, cols, rows));
    try {
      await what();
      await sleep(600);
    } finally {
      api.ptyResize = was;
    }
    return told;
  };
  const fileText = () => getComputedStyle(one(".cm-content")).fontSize;

  await check("text size", async () => {
    if (!claude.count()) await open("Draw the garden map");
    hd.ctx.openFile("local", env.cwd + "/" + files[1][1]);
    await must(() => hd.editor!.count() === 1 && shown(".cm-content").length === 1, "no file");
    await click(one(".lay-claude .term-tab-active"));
    await sleep(500);
    const start = one(".lay-claude .xterm-screen").getBoundingClientRect().width;
    const said: string[] = [];
    // One press is one change for the program, also where Claude's place changes with it, and also when the menu
    // of the Mac hears the key as well.
    for (const [what, press, px] of [
      ["Cmd+=", () => key(KEY.equal, "command"), "14px"],
      ["Cmd+=, again", () => key(KEY.equal, "command"), "16px"],
      ["Cmd+-", () => key(KEY.minus, "command"), "14px"],
      ["Cmd+0", () => key(KEY.zero, "command"), "13px"],
    ] as const) {
      const told = await sizes(press);
      if (told.length !== 1) throw new Error(what + ": the terminal was fitted " + told.length + " times: " + JSON.stringify(told));
      if (fileText() !== px) throw new Error(what + ": the file has " + fileText() + ", not " + px);
      said.push(what + " " + px + " " + told[0][0] + " x " + told[0][1]);
    }
    const now = one(".lay-claude .xterm-screen").getBoundingClientRect().width;
    // One column more or less can come of rounding the width of a letter.
    if (Math.abs(now - start) > 9) throw new Error("the usual size is not what it was: " + now + ", " + start);
    await keyboardIn(".lay-claude", "after the keys");
    // Nothing moves: one rule for all of it, whatever a sheet says further down.
    // Where the system asks for it, it holds already, and the line is grey with its tick.
    const calm = await inMenuBar("Nothing moves");
    if (!calm.can && !calm.on) throw new Error("Nothing Moves is grey without a tick");
    if (calm.can) await wants("Nothing moves");
    await click(one(".ses-row", "Draw the garden map"), "right");
    await must(() => shown(".ses-menu").length === 1, "the right click opened no menu");
    const moves = getComputedStyle(one(".ses-menu")).animationName;
    await key(KEY.escape);
    if (calm.can) await wants("Nothing moves");
    if (moves !== "none") throw new Error("the menu still fades: " + moves);
    // From the menu, with terminal and files a step larger than the rest.
    for (const theme of ["light", "dark"]) {
      await wants(theme === "light" ? "Light" : "Dark");
      await wants("150%");
      if (env.pictures) await picture(theme + "-text-150");
      // This large they do not fit side by side any more: Claude was asked for last, now the file is.
      if (shown(".cm-content").length) throw new Error("at 150% the file still stands beside Claude");
      await click(one(".lay-room button", "File"));
      if (env.pictures) await picture(theme + "-text-150-file");
      await wants("Terminal and files larger");
      if (fileText() !== "23px") throw new Error("150% and a step more give " + fileText());
      await wants("Terminal and files smaller");
      await wants("100%");
      await click(one(".lay-claude .term-tab-active"));
    }
    await must(() => fileText() === "13px", "the size did not come back");
    return said.join("; ");
  });

  if (IS_WINDOWS) await check("a program hears of the theme", async () => { throw new Skip("the console of Windows keeps this answer from the program"); });
  await check("theme for a program", async () => {
    // As a program does that adapts to its ground: it asks, and wants to hear of a change. On Windows it cannot hear it.
    await wants("Dark");
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    await sleep(300);
    if (!IS_WINDOWS) hd.shell!.sendText("clear; stty -echo -icanon; printf '\\033[?2031h\\033[?996n'; for i in 1 2 3; do IFS= read -r -d n a; echo \"heard-$i ${a##*;}\"; done; printf '\\033[?2031l'; stty echo icanon\r");
    const heard = async (i: number, what: string) => IS_WINDOWS || must(() => new RegExp("heard-" + i + " " + what).test(hd.shell!.screenText()), () => "not told " + i + " " + what + ": " + gist(hd.shell!.screenText()));
    await heard(1, "1");
    await wants("Light");
    await heard(2, "2");
    await wants("Terminal always dark");
    await heard(3, "1");
    const ground = (sel: string) => Number(/\d+/.exec(getComputedStyle(one(sel)).backgroundColor)?.[0]);
    if (ground(".lay-claude .term-pane") > 128 || ground(".lay-claude .xterm-scrollable-element") > 128) throw new Error("the terminal is light");
    if (ground(".lay-sidebar") < 128) throw new Error("the window is dark");
    if (env.pictures) await picture("light-terminal-always-dark");
    await wants("More contrast");
    if (getComputedStyle(one(".lay-claude .term-pane")).getPropertyValue("--fg").trim() !== "#f7f5f0") throw new Error("the dark terminal has the text of the light window");
    await wants("More contrast");
    await wants("Terminal always dark");
    if (ground(".lay-claude .term-pane") < 128) throw new Error("the terminal stayed dark");
    // As the system: whatever that is here, the theme is what it says.
    await wants("As the system");
    if (hd.ctx.theme() !== (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark")) throw new Error("not as the system: " + hd.ctx.theme());
    await wants("Dark");
    hd.shell!.closeAll();
    return IS_WINDOWS ? "the terminal follows, and stays dark" : "asked, told of a change, and told of a terminal that stays dark";
  });

  await check("the menu bar", async () => {
    if (!claude.count()) await open("Draw the garden map");
    if (all(".lay-top > .icon-btn").length !== 3) throw new Error("the top bar has " + all(".lay-top > .icon-btn").map((b) => b.title));
    await view("Devices");
    const left = shown(".dev-add button").map((b) => b.textContent);
    if (String(left) !== "Add a machine…") throw new Error("below the devices: " + left);
    await click(one('.dev-card[data-machine="local"] .dev-set'));
    await must(() => dialogTitle() === "Settings", () => "the button of this device opened " + dialogTitle());
    await key(KEY.escape);
    await noDialog();
    await view("Accounts");
    const stands = async (words: string, can: boolean, when: string) => {
      if ((await inMenuBar(words)).can !== can) throw new Error(words + (can ? " is grey " : " is not grey ") + when);
    };
    await click(one(".lay-claude .term-tab-active"));
    await closeFiles();

    // A press turns a tick by itself, also of one that held already. Afterwards it says what is.
    await wants("Dark");
    const dark = await inMenuBar("Dark");
    await api.menuShow([{ id: dark.id, on: false, can: true }]);
    await wants("Dark");
    if (!(await inMenuBar("Dark")).on) throw new Error("dark lost its tick");
    // By a key.
    await key(KEY.equal, "command");
    const at = (await menuBar()).filter((l) => l.id.startsWith("size-") && l.on).map((l) => l.label);
    if (String(at) !== "110%") throw new Error("after Cmd+= the tick is at " + at);
    await stands("Usual Text Size", true, "at 110%");
    await wants("Usual Text Size");
    await stands("Usual Text Size", false, "at 100%");
    await wants("Cursor Blinks");
    if (!(await inMenuBar("Cursor Blinks")).on) throw new Error("no tick at the cursor");
    await wants("Cursor Blinks");

    // Find, in each part.
    await wants("Find…");
    await must(() => !!document.activeElement?.closest(".lay-claude .term-find"), () => "find in Claude: the keyboard is in " + named(document.activeElement));
    await key(KEY.escape);
    await stands("Save as PDF…", false, "without a file");
    hd.ctx.openFile("local", env.cwd + "/" + files[1][1]);
    await must(() => hd.editor!.count() === 1 && shown(".cm-content").length === 1, "no file");
    await stands("Save as PDF…", false, "for code");
    await click(one(".cm-content"));
    await wants("Find…");
    await must(() => shown(".cm-search").length === 1, "find opened nothing in the file");
    await key(KEY.escape);
    await closeFiles();
    hd.ctx.openFile("local", env.cwd + "/README.md");
    await must(() => hd.editor!.count() === 1 && !shown(".ed-loading").length, "no document");
    await stands("Save as PDF…", true, "for a document");
    await closeFiles();

    const had = hd.shell!.count();
    await wants("New Terminal");
    await must(() => hd.shell!.count() === had + 1, "no new terminal");
    await stands("Close Tab", true, "with a terminal");
    hd.shell!.closeAll();
    if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();

    // What opens a dialog, and nothing else while it is up.
    for (const [words, title] of [["Add a Machine…", "Add a machine"], ["New Idea or Task…", "New idea or task"], ["New Session…", "New Claude session"], ["Settings…", "Settings"]]) {
      await wants(words);
      await must(() => dialogTitle() === title, () => words + " opened " + dialogTitle());
      const usable = (await menuBar()).filter((l) => l.can).map((l) => l.label);
      if (usable.length) throw new Error("not grey behind a dialog: " + usable);
      await key(KEY.escape);
      await noDialog();
    }
    await wants("All Projects");
    await must(() => shown(".psn-root").length === 1, "All Projects showed nothing");
    await stands("Close Tab", false, "on the page of all projects");
    await stands("Find…", false, "on the page of all projects");
    await wants("All Projects");
    await must(() => !shown(".psn-root").length, "All Projects stayed");
    return "three buttons at the top, one below the devices, and " + (await menuBar()).length + " lines";
  });

  await check("what sessions ask, for another session", async () => {
    await lower("Questions", ".shf-root");
    const list = one(".shf-list");
    const card = document.createElement("section");
    card.className = "shf-card";
    card.innerHTML = '<div class="shf-ask">Which harbour comes first?</div><button type="button">The north one</button>';
    list.prepend(card);
    const { look: read, find } = await import("./drive/screen");
    const said = read("side", () => false);
    let found: string;
    try {
      found = "found " + find({ name: "The north one" }, () => false).textContent;
    } catch (e) {
      found = String(e);
    }
    card.remove();
    if (/harbour|north/.test(said) || !said.includes("shelf_read")) throw new Error("a session reads: " + said);
    if (found.startsWith("found") || found.includes('] button "The north one"')) throw new Error("a session finds it: " + found);
    return "not read, not found";
  });

  await check("what a session does not read in the window", async () => {
    const { look: read, privateOnShow } = await import("./drive/screen");
    const all = () => read(null, () => false);
    const not = (word: string, where: string) => {
      const said = all();
      if (said.includes(word)) throw new Error("a session reads " + where + ": " + said.split("\n").find((l) => l.includes(word)));
    };
    // A terminal and an open file, both in sight.
    hd.ctx.openShell("local", env.cwd);
    await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
    hd.shell!.sendText("echo quiet-$((40+2))-harbour\r");
    await must(() => hd.shell!.screenText().includes("quiet-42-harbour"), "nothing was printed");
    hd.ctx.openFile("local", env.cwd + "/README.md");
    await must(() => shown(".ed-content").some((e) => /drawn from one table/.test(e.textContent ?? "")), "the file did not open", 10000);
    not("quiet-42-harbour", "a terminal");
    not("drawn from one table", "an open file");
    if (!all().includes("README.md")) throw new Error("it does not see that a file is open");
    hd.shell!.closeAll();
    // Fields for a password and for files, a line of the queue, and a part that is the person's alone.
    const put = (into: HTMLElement, html: string) => {
      const box = document.createElement("div");
      box.innerHTML = html;
      into.prepend(box);
      return box;
    };
    const side = one(".lay-sidebar");
    if (!side.closest("[data-part]") && !side.querySelector("[data-part]")) throw new Error("the sidebar is no part that a session sees");
    const part = (side.matches("[data-part]") ? side : side.querySelector<HTMLElement>("[data-part]"))!;
    const fields = put(part, '<input type="password" aria-label="A made-up key" value="under the mat"><input type="file" aria-label="A made-up file"><b>In plain sight</b>');
    const queue = put(one(".wts"), "<div>The gate stays shut</div>");
    let own: HTMLElement | null = null;
    try {
      if (!all().includes("In plain sight")) throw new Error("the made-up part is not read at all, so this says nothing");
      not("under the mat", "a password");
      for (const f of fields.querySelectorAll("input")) if (tier(f) !== "never") throw new Error("a session may fill in " + f.getAttribute("aria-label"));
      not("The gate stays shut", "what others ask");
      if (privateOnShow()) throw new Error("a picture is refused although nothing private is on screen");
      own = put(part, "<div data-private>Between two alone</div>");
      not("Between two alone", "what is private");
      if (!privateOnShow()) throw new Error("a picture would show what is private");
    } finally {
      for (const e of [fields, queue, own]) e?.remove();
    }
    return "terminal, file, password, queue and what is private: none of it";
  });

  await check("size of a web page", async () => {
    // The page says how wide it finds itself. Nothing is put into it: its web view shows it larger.
    if (!env.page) throw new Error("TETHER_SMOKE_PAGE is not set");
    const n = claude.count();
    hd.ctx.emit("page-open", { configDir: "", name: "Garden", url: env.page, site: "smoke", fresh: true });
    const inside = () => Number(/inside (\d+)/.exec(inFront())?.[1]);
    await must(() => claude.count() === n + 1 && inside() > 0, () => "the page did not come: " + inFront(), 15000);
    const usual = inside();
    // With a page in front the bar says where it is, and nothing of a session.
    const bar = () => shown(".top-here > *:not(.top-back)").map((e) => e.textContent).filter(Boolean).join(" | ");
    await must(() => bar() === "Web page | " + new URL(env.page!).host, () => "the top bar says " + bar());
    if (env.pictures) await picture(hd.ctx.theme() + "-page-in-front");
    const near = (want: number, when: string) => must(() => Math.abs(inside() - want) <= 2, () => when + ": inside " + inside() + ", not " + Math.round(want), 8000);
    const said = ["inside " + usual];
    // The page has the keyboard. It lets the key go by, and then only the menu of the Mac hears it.
    const intoPage = async () => {
      await sleep(400);
      const r = one(".lay-claude .term-page").getBoundingClientRect();
      await hand(`click ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight}`);
      await must(() => !document.hasFocus(), "the page did not take the keyboard");
    };
    await intoPage();
    await key(KEY.equal, "command", "shift");
    await near(usual / 1.1, "after Cmd and +");
    said.push("Cmd and + " + inside());
    await key(KEY.minus, "command");
    await near(usual, "after Cmd+-");
    // Only the menu hears these too, and the keyboard comes along.
    await key(KEY.b, "command");
    await must(() => !shown(".lay-sidebar").length, "Cmd+B did nothing in a web page");
    await key(KEY.b, "command");
    await must(() => shown(".lay-sidebar").length === 1, "Cmd+B did not bring the sidebar back in a web page");
    await must(() => !document.hasFocus(), "the page lost the keyboard");
    await key(KEY.e, "command");
    await must(() => document.hasFocus() && !!document.activeElement?.closest(".lay-sidebar"), () => "Cmd+E in a web page led to " + named(document.activeElement) + ", the window has the keyboard: " + document.hasFocus());
    const page = inFront();
    await key(KEY.l, "command");
    await must(() => inFront() !== page, "Cmd+L did not leave the page");
    await keyboardIn(".lay-claude", "after Cmd+L from the list");
    await key(KEY.l, "command");
    await must(() => inFront() === page, "Cmd+L did not come back to the page");
    await intoPage();
    await key(KEY.one, "command");
    await must(() => all(".lay-claude .term-tabs .term-tab")[0].classList.contains("term-tab-active"), "Cmd+1 did nothing in a web page");
    await must(() => document.hasFocus() && !!document.activeElement?.closest(".lay-claude"), () => "after Cmd+1 in a web page the keyboard is in " + named(document.activeElement) + ", the window has it: " + document.hasFocus());
    await key(KEY.l, "command");
    await must(() => inFront() === page, "Cmd+L did not come back to the page again");
    await intoPage();
    said.push("its keys reach the menu");
    // The question at quitting lies in the window, and gets the keyboard that the page had.
    hd.ctx.scriptDialogs(null);
    try {
      await key(KEY.q, "command");
      await must(() => dialogTitle() === "Quit Tether?", () => "Cmd+Q in a web page asked nothing; there is " + dialogTitle());
      await key(KEY.escape);
      await must(() => dialog() === null, () => "Escape did not reach the question; the window has the keyboard: " + document.hasFocus(), 2000);
    } finally {
      dialog()?.querySelector<HTMLElement>(".ses-modal-head button")?.click();
      hd.ctx.scriptDialogs({});
    }
    said.push("Escape leaves the question at quitting");
    await intoPage();
    await key(KEY.p, "command");
    await must(() => dialogTitle() === "Go to anything" && document.hasFocus() && !!document.activeElement?.matches(".go-field"), () => "Cmd+P in a web page: " + dialogTitle() + ", the keyboard is in " + named(document.activeElement) + ", the window has it: " + document.hasFocus());
    await hand("type garden");
    await must(() => shown(".go-row").some((r) => (r.textContent ?? "").includes("Garden, " + new URL(env.page!).host)), () => "a web page does not say where it is: " + gist(shown(".go-row").map((r) => r.textContent).join("; ")));
    await key(KEY.escape);
    await noDialog();
    // It is remembered for the site, and not for the terminals.
    await click(one(".lay-claude .term-tab-active"), "right");
    await click(menuEntry("Larger"));
    await near(usual / 1.1, "after Larger in the menu of the tab");
    await key(KEY.w, "command");
    await must(() => claude.count() === n, "the page did not close");
    if (one(".lay-claude .xterm-rows").style.fontSize && getComputedStyle(one(".lay-claude .xterm-rows")).fontSize !== "13px") throw new Error("the terminal changed with the page");
    hd.ctx.emit("page-open", { configDir: "", name: "Garden", url: env.page, site: "smoke", fresh: true });
    await must(() => inside() > 0, "the page did not come again", 15000);
    await near(usual / 1.1, "opened again");
    said.push("opened again " + inside());
    await click(one(".lay-claude .term-tab-active"), "right");
    await click(menuEntry("100%"));
    await near(usual, "after 100%");
    await key(KEY.w, "command");
    await must(() => claude.count() === n, "the page did not close again");
    return said.join(", ");
  });

  await check("cards", async () => {
    // Real questions, over the real way in. The stand-in prints what its hook was told.
    if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
    const app = await api.appEnv("TETHER_SMOKE_APP");
    if (!app) throw new Error("TETHER_SMOKE_APP is not set");
    if (!claude.count()) await open("Draw the garden map");
    await click(one(".ses-row", "Draw the garden map"));
    await must(() => inFront().includes("Draw the garden map"), "the session is not in front");
    await lower("Questions", ".shf-root");
    const was = env.pictures + "/before.jsonl";
    await api.fsWriteText("local", was, '{"permissionMode":"auto"}\n');
    const rule = (ruleContent: string) => ({ type: "addRules", rules: [{ toolName: "Bash", ruleContent }], behavior: "allow", destination: "localSettings" });
    const steps = Array.from({ length: 14 }, (_, i) => i + 1 + ". Draw row " + (i + 1) + " of the beds, with the colour of its plant");
    const cards: [string, string, object, object[], string, string][] = [
      ["command", "Bash", { command: "npm run draw -- --beds north,south --legend --out build/garden-map.svg", description: "Draw the map with both beds" }, [rule("npm run draw *")], "Yes, and always allow this", '"addRules"'],
      ["edit", "Edit", { file_path: env.cwd + "/src/beds.js", old_string: 'export const beds = ["north", "south"];', new_string: 'export const beds = ["north", "south", "herbs"];' }, [], "Allow once", '"allow"'],
      ["plan", "ExitPlanMode", { plan: "# The legend\n\n" + steps.join("\n") }, [], "Start, ask me before edits", '"default"'],
      ["choice", "AskUserQuestion", { questions: [{ question: "Which font for the legend?", header: "Font", multiSelect: false, options: [{ label: "The one of the map", description: "Nothing new to load" }, { label: "A narrow one", description: "Long names fit on one line" }] }] }, [], "A narrow one", '"A narrow one"'],
    ];
    const card = () => shown(".shf-card.is-stop")[0];
    for (const [name, tool, input, offers, press, told] of cards) {
      const file = env.pictures + "/" + name + ".json";
      await api.fsWriteText("local", file, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000001", cwd: env.cwd, permission_mode: "default", transcript_path: was, hook_event_name: "PermissionRequest", tool_name: tool, tool_input: input, permission_suggestions: offers }));
      claude.sendText("/asks " + app + " " + file + "\r");
      await must(() => !!card(), () => "no card for " + name + "; screen: " + gist(claude.screenText()), 10000);
      if (name === "command") {
        // Under "Needs you" it stands first, and leads to its card. It answers nothing.
        await must(() => /Draw the garden map/.test(shown(".wts-row")[0]?.textContent ?? ""), () => "the queue begins with " + shown(".wts-row")[0]?.textContent);
        await click(shown(".wts-row")[0], "right");
        await click(menuEntry("Show the question"));
        await must(() => document.activeElement === card(), () => "the keyboard is on " + named(document.activeElement));
      }
      await picture("dark-card-" + name);
      await wants("Light");
      await picture("light-card-" + name);
      await wants("Dark");
      if (name === "plan") {
        await resize(SMALL);
        await picture("dark-card-plan-small");
        await resize(LARGE);
      }
      for (const b of card().querySelectorAll<HTMLElement>("button")) {
        if (b.scrollWidth > b.clientWidth + 1) throw new Error("cut off on " + name + ": " + b.textContent);
      }
      const button = Array.from(card().querySelectorAll<HTMLElement>("button")).find((b) => (b.querySelector(".shf-label") ?? b).textContent === press);
      if (!button) throw new Error(name + " has no " + press + ", but " + gist(card().textContent ?? ""));
      button.scrollIntoView({ block: "nearest" });
      await sleep(CAREFUL_MS + 200);
      await click(button);
      await must(() => claude.screenText().replace(/\n/g, "").includes(told) && !card(), () => press + " on " + name + " did not arrive; screen: " + gist(claude.screenText()), 15000);
      claude.sendText("\r");
    }
    await lower("Files", ".ft-row");
    return cards.length + " questions, asked, shown and answered";
  });

  await check("answers in the Questions tab", async () => {
    // Made-up questions, and an ear in the place of Tether's own: what goes out is what was pressed.
    await lower("Questions", ".shf-root");
    const real = { show: api.shelfShow, give: api.shelfAnswer, asks: api.askShow, say: api.askAnswer };
    const at = Date.now() - 60000;
    const put = (uid: number, kind: "question" | "open", ask: string, ...options: string[]) => ({ uid, id: (kind === "open" ? "O" : "Q") + uid, kind, ask, options: options.map((label) => ({ label, what: "" })), recommended: options.length ? 0 : null, because: "", more: { problem: "", fix: "", effect: "", pros: [], cons: [], alternatives: [], steps: [] }, project: env.cwd, by: { pid: 1, session: null, title: "A made-up session", account: null, cwd: env.cwd }, at, answer: null, withdrawn: null, heard: false, tab: null, held: null });
    const all = [put(1, "question", "Which colour do the beans get?", "Green", "Brown"), put(2, "question", "Which paper?", "Thick", "Thin"), put(3, "open", "Look at the print."), put(4, "open", "Name the last bed.")];
    const given: [number, Record<string, unknown>][] = [];
    let line = true;
    api.shelfShow = async (m) => (m === "local" ? { all: [...all], problem: null } : real.show(m));
    api.shelfAnswer = async (_m, uid, _at, answer) => {
      if (!line) throw new Error("The computer does not answer.");
      given.push([uid, answer]);
      all.splice(all.findIndex((q) => q.uid === uid), 1);
    };
    const way = (id: string, label: string, words = false) => ({ id, label, what: "", words, main: id === "yes" });
    const stop = (id: number, tool: string, input: unknown, ways: ReturnType<typeof way>[]) => ({ id, tab: null, session: "s", cwd: env.cwd, tool, input, at, machine: "local", label: "", long: false, away: false, ways, agent: "", sent: null, ignored: false, doubt: false });
    const two = [{ question: "Which font?", header: "", multiSelect: false, options: [{ label: "Narrow", description: "" }, { label: "Wide", description: "" }] }, { question: "Which signs?", header: "", multiSelect: true, options: [{ label: "Leaf", description: "" }, { label: "Root", description: "" }] }];
    let asks = [stop(901, "Bash", { command: "npm run print" }, [way("yes", "Allow once"), way("no", "No", true), way("terminal", "Answer in the terminal")]), stop(902, "AskUserQuestion", { questions: two }, []), stop(903, "AskUserQuestion", { questions: [two[0]] }, [])];
    const said: [number, unknown][] = [];
    api.askShow = async () => asks as unknown as Awaited<ReturnType<typeof real.asks>>;
    api.askAnswer = async (id, how) => {
      if (!line) throw new Error("The computer does not answer.");
      said.push([id, how]);
      asks = asks.filter((a) => a.id !== id);
    };
    const again = async () => {
      await emit("tether://shelf", "local");
      await emit("tether://asks");
      await sleep(300);
    };
    const card = (words: string) => one(".shf-card", words);
    const inCard = (words: string, sel: string, text?: string) => {
      const el = [...card(words).querySelectorAll<HTMLElement>(sel)].filter(seen).find((e) => text === undefined || (e.querySelector(".shf-label")?.firstChild ?? e).textContent === text);
      if (!el) throw new Error(words + " has no " + (text ?? sel) + ": " + gist(card(words).textContent ?? ""));
      return el;
    };
    const press = async (el: HTMLElement) => {
      el.scrollIntoView({ block: "nearest" });
      // It does not take a click that was meant for what stood there before.
      await sleep(CAREFUL_MS + 200);
      await click(el);
    };
    const type = async (el: HTMLElement, words: string) => {
      await click(el);
      await hand("type " + words);
    };
    const last = async (n: number, list: unknown[], want: unknown) => {
      await must(() => list.length === n, () => "answers given: " + JSON.stringify(list));
      // In the order of the names: how it is put together does not matter.
      const flat = (v: unknown): string => JSON.stringify(v, (_k, x) => (x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
      if (flat(list[n - 1]) !== flat(want)) throw new Error("given was " + flat(list[n - 1]) + ", not " + flat(want));
    };
    const none = { choice: null, done: false, dropped: false, comment: "" };
    try {
      await again();
      await must(() => shown(".shf-card").length === 7, () => shown(".shf-card").length + " cards instead of 7");
      if (env.pictures) await picture("dark-questions-answered");

      // A comment stays with its card while others come and go, and goes with the choice.
      await type(inCard("Which colour", "textarea"), "like last year");
      await again();
      if ((inCard("Which colour", "textarea") as HTMLTextAreaElement).value !== "like last year" || (inCard("Which paper", "textarea") as HTMLTextAreaElement).value) throw new Error("the comment went, or stands on another card");
      // The line is broken: said, and nothing lost.
      line = false;
      const before = hd.said().length;
      await press(inCard("Which colour", ".shf-choice", "Brown"));
      await must(() => hd.said().slice(before).some((t) => /does not answer/.test(t)), "nobody says that the answer did not arrive");
      if ((inCard("Which colour", "textarea") as HTMLTextAreaElement).value !== "like last year") throw new Error("the comment went with an answer that did not arrive");
      line = true;
      await press(inCard("Which colour", ".shf-choice", "Brown"));
      await last(1, given, [1, { ...none, choice: "Brown", comment: "like last year" }]);
      await must(() => !shown(".shf-card").some((e) => /Which colour/.test(e.textContent ?? "")), "the answered card stayed");
      await type(inCard("Which paper", "textarea"), "whatever is there");
      await press(inCard("Which paper", "button", "Send"));
      await last(2, given, [2, { ...none, comment: "whatever is there" }]);
      await press(inCard("Look at the print", "button", "Done"));
      await last(3, given, [3, { ...none, done: true }]);
      await press(inCard("Name the last bed", "button", "Don't answer"));
      await last(4, given, [4, { ...none, dropped: true }]);

      // Those that stop a session.
      await type(inCard("npm run print", "input"), "no ink");
      await press(inCard("npm run print", ".shf-own button", "No"));
      await last(1, said, [901, { kind: "way", way: "no", words: "no ink" }]);
      const send = inCard("Which signs", "button", "Send") as HTMLButtonElement;
      if (!send.disabled) throw new Error("it can be sent with nothing chosen");
      await press(inCard("Which signs", ".shf-choice", "Root"));
      await press(inCard("Which signs", ".shf-choice", "Leaf"));
      if (!send.disabled) throw new Error("it can be sent with a question open");
      await type(inCard("Which signs", "input"), "a round one");
      await press(send);
      await last(2, said, [902, { kind: "choose", answers: { "Which font?": "a round one", "Which signs?": "Leaf, Root" } }]);
      // One question, a choice that did not arrive, and then the words that stand there.
      await type(inCard("Which font", "input"), "an old one");
      line = false;
      await press(inCard("Which font", ".shf-choice", "Wide"));
      await sleep(400);
      line = true;
      await press(inCard("Which font", "button", "Send"));
      await last(3, said, [903, { kind: "choose", answers: { "Which font?": "an old one" } }]);
      return "4 put aside and 3 that stop, each answered with what was pressed";
    } finally {
      Object.assign(api, { shelfShow: real.show, shelfAnswer: real.give, askShow: real.asks, askAnswer: real.say });
      await again();
      await lower("Files", ".ft-row");
    }
  });

  /** The buttons at a message of Claude and at one of the person, and at words that are marked. `foot`: where the field stands. */
  const sayButtons = async (claudes: HTMLElement, mine: HTMLElement, foot: string, name: string) => {
    const its = (el: Element, text: string) => {
      const b = [...el.querySelectorAll<HTMLElement>(".say-under button, :scope > button")].find((x) => x.textContent === text);
      if (!b) throw new Error(`no button "${text}" at ` + gist(el.textContent ?? ""));
      return b;
    };
    const quote = () => shown(foot + " .say-quote")[0]?.textContent ?? "";
    const away = async () => {
      await click(one(foot + " [aria-label='Do not reply to it']"));
      await must(() => !quote(), "the quote stays when it is taken out");
    };
    const real = { write: api.clipboardWrite, speak: speechSynthesis.speak, cancel: speechSynthesis.cancel };
    let copied = "";
    const heard: string[] = [];
    api.clipboardWrite = async (t) => void (copied = t);
    speechSynthesis.speak = (u) => void heard.push(u.text);
    speechSynthesis.cancel = () => {};
    try {
      claudes.scrollIntoView({ block: "end" });
      await click(its(claudes, "Reply"));
      await must(() => /^Reply to/.test(quote()) && !!document.activeElement?.matches(foot + " textarea"), () => `after Reply the field says ${JSON.stringify(quote())}, and the keyboard is on ` + named(document.activeElement));
      if (env.pictures) await picture(name + "-reply");
      await away();
      await click(its(claudes, "Copy"));
      if (!copied || /Read aloud/.test(copied)) throw new Error("Copy gave " + gist(copied));
      await click(its(claudes, "Read aloud"));
      await must(() => !!heard.length && !!its(claudes, "Stop reading"), "nothing is read aloud");
      if (/[*`|]|Copy$/.test(heard.join(" "))) throw new Error("it reads marks: " + gist(heard.join(" "), 40));
      await click(its(claudes, "Stop reading"));
      its(claudes, "Read aloud");
      // Words that are marked get the same ones.
      mine.scrollIntoView({ block: "center" });
      await sleep(60);
      const ground = mine.getBoundingClientRect().height - parseFloat(getComputedStyle(mine, "::before").height);
      const row = mine.querySelector(".say-under")!.getBoundingClientRect().height;
      if (!(ground >= row)) throw new Error(`the buttons stand in the message: ${Math.round(ground)} below it, ${Math.round(row)} high`);
      const walk = document.createTreeWalker(mine, NodeFilter.SHOW_TEXT, (n) => (n.parentElement!.closest("time, button, .say-quote") || (n.textContent ?? "").trim().length < 8 ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT));
      const node = walk.nextNode();
      if (!node) throw new Error("no words to mark in " + gist(mine.textContent ?? ""));
      document.getSelection()!.setBaseAndExtent(node, 0, node, 7);
      const words = node.textContent!.slice(0, 7).trim();
      const bar = () => shown(".say-marked")[0];
      await must(() => bar()?.textContent === "Add moreCopyRead aloud", () => "at marked words stands " + JSON.stringify(bar()?.textContent));
      if (env.pictures) await picture(name + "-marked");
      await click(its(bar(), "Copy"));
      if (copied !== words) throw new Error(`Copy gave ${JSON.stringify(copied)} of the marked ${JSON.stringify(words)}`);
      await click(its(bar(), "Add more"));
      await must(() => /^More to your message/.test(quote()) && quote().endsWith(words) && !bar(), () => "after Add more the field says " + JSON.stringify(quote()));
      await away();
    } finally {
      api.clipboardWrite = real.write;
      speechSynthesis.speak = real.speak;
      speechSynthesis.cancel = real.cancel;
    }
  };

  await check("the one to talk to", async () => {
    // By keyboard there and back; set up from nothing. It is not switched on: nothing starts here.
    if (!claude.count()) await open("Draw the garden map");
    await click(one(".lay-claude .term-body, .lay-claude .xterm-screen"));
    await key(KEY.j, "command");
    await must(() => shown(".psn-page h2").some((e) => /An overview of your projects/.test(e.textContent ?? "")), () => "no setup; there is " + gist(all(".psn-root").map((e) => e.textContent).join(" ")), 15000);
    const save = one(".psn-foot .ses-primary") as HTMLButtonElement;
    if (!save.disabled) throw new Error("it can be saved with no project ticked");
    const boxes = (part: string) => shown(".psn-list")[part === "accounts" ? 0 : 1].querySelectorAll<HTMLInputElement>("input[type=checkbox]");
    if (Array.from(boxes("projects")).some((b) => b.checked)) throw new Error("a project was ticked by itself");
    for (const b of boxes("accounts")) if (!b.checked) await click(b);
    const garden = Array.from(shown(".psn-list")[1].querySelectorAll<HTMLElement>("label")).find((l) => /garden-map/.test(l.textContent ?? ""));
    if (!garden) throw new Error("the garden is not among the projects: " + gist(shown(".psn-list")[1].textContent ?? ""));
    await click(garden.querySelector("input")!);
    await must(() => !save.disabled, () => "it cannot be saved: " + one(".psn-foot").textContent);
    one(".psn-page h2").scrollIntoView();
    if (env.pictures) await picture("dark-persona-setup");
    save.scrollIntoView();
    if (env.pictures) await picture("dark-persona-setup-end");
    await click(save);
    await must(() => shown(".psn-head h2").length === 1 && shown(".psn-project").length > 0, () => "no overview after saving; " + gist(one(".psn-root").textContent ?? ""), 15000);
    if (/tide|bread/i.test(shown(".psn-project").map((e) => e.textContent).join(" "))) throw new Error("a project without a tick is shown by name");
    if (env.pictures) {
      await picture("dark-persona");
      await wants("Light");
      await picture("light-persona");
      await wants("Dark");
      await resize(SMALL);
      await picture("dark-persona-small");
      await resize(LARGE);
    }
    // A talk from before lies in the made-up home, with what it noted.
    const button = (text: string, within: string) => shown(within + " button").find((b) => b.textContent === text) as HTMLButtonElement | undefined;
    const press = async (text: string, within: string) => {
      await must(() => !!button(text, within), () => `no button "${text}"; there is ` + gist(shown(within).map((e) => e.textContent).join(" ")));
      button(text, within)!.scrollIntoView({ block: "nearest" });
      // It does not take a click that was meant for what stood there before.
      await sleep(700);
      await click(button(text, within)!);
    };
    const talkText = () => shown(".psn-talk").map((e) => e.textContent).join(" ");
    // Its first answer has a heading, a list, a table, code, a link and references, and none of their marks.
    const first = () => shown(".psn-answer")[0];
    for (const what of ["h2", "p strong", "ul > li > strong", "ul ol > li", "td strong", "td .psn-ref", "pre code .hljs-keyword", 'a[data-to="https://example.com/guide/legend"]', "p .psn-ref", "li code"]) if (!first()?.querySelector(what)) throw new Error(`the first answer has no ${what}: ` + gist(first()?.textContent ?? "nothing", 40));
    const plain = first().cloneNode(true) as HTMLElement;
    plain.querySelectorAll("pre").forEach((p) => p.remove());
    if (/[*`|[\]#]/.test(plain.textContent ?? "")) throw new Error("it shows marks: " + gist(plain.textContent ?? "", 40));
    // The picture that was shown to it stands in the message. One that is pasted now waits above the field, and can be taken out.
    const there = () => shown(".psn-picture img")[0] as HTMLImageElement | undefined;
    await must(() => there()?.naturalWidth === 332, () => "the picture of the first message is not there; " + gist(talkText()));
    there()!.scrollIntoView({ block: "center" });
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [2400, 1200];
    const pen = canvas.getContext("2d")!;
    for (const [i, colour] of ["#2f6f4f", "#d9a441", "#b5523b"].entries()) ((pen.fillStyle = colour), pen.fillRect(i * 800, 0, 800, 1200));
    const shot = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), "image/png"));
    const pasted = new DataTransfer();
    pasted.items.add(new File([shot], "three-beds.png", { type: "image/png" }));
    one(".psn-write").dispatchEvent(new ClipboardEvent("paste", { clipboardData: pasted, bubbles: true, cancelable: true }));
    const thumb = () => shown(".psn-thumb")[0] as HTMLImageElement | undefined;
    await must(() => thumb()?.naturalWidth === 1568 && /three-beds\.png/.test(talkText()), () => `the pasted picture is ${thumb()?.naturalWidth ?? "not there"}; ` + gist(talkText()));
    if (env.pictures) {
      await picture("dark-persona-picture");
      await wants("Light");
      await picture("light-persona-picture");
      await wants("Dark");
    }
    await press("Remove", ".psn-block");
    await must(() => !thumb(), "the pasted picture stays after Remove");
    await sayButtons(first().parentElement!, shown(".psn-said")[0], ".psn-box", "dark-persona");
    // While one grows, what stands there stays the same: a click never meets another button.
    const { fill } = await import("./persona/words");
    const grows = document.createElement("div");
    const whole = "## Beds\n\n**Two** wait [q-12ab, s-41c0]:\n\n- **North:** `beans` [s-41c0]\n- south\n\n| a | b |\n|---|---|\n| [q-12ab] | c |\n\n```ts\nlet a\n```\n";
    const look = { at: 0, since: 0, known: { "q-12ab": { name: "Which colour?" }, "s-41c0": { name: "Name the beds" } }, where: {} };
    const were: Element[] = [];
    for (let n = 1; n <= whole.length + 1; n++) {
      fill(grows, whole.slice(0, n), look, n <= whole.length);
      const now = grows.querySelectorAll("button.psn-ref");
      if (were.some((b, i) => now[i] !== b)) throw new Error("a button changed after " + JSON.stringify(whole.slice(0, n)));
      were.splice(0, were.length, ...now);
    }
    if (were.length !== 4) throw new Error(were.length + " references in the one that grows, not 4");
    if (env.pictures) {
      const words = async (name: string) => (first().scrollIntoView(), picture(name));
      await words("dark-persona-words");
      await wants("Light");
      await words("light-persona-words");
      await wants("Dark");
      await resize(SMALL);
      await words("dark-persona-words-small");
      await resize(LARGE);
    }
    // Those of before open nothing any more. In an answer of now they do, and say so to the keyboard.
    const { places, overview } = await api.personaShow("varde");
    const { whereOf } = await import("./persona/words");
    const [bed, map] = overview.projects[0].sessions;
    const doc = overview.projects[0].notes?.id;
    if (!bed || !map || !doc) throw new Error("there is nothing to refer to: " + Object.keys(places).join(", "));
    const last = shown(".psn-answer").pop()!;
    const said = last.textContent ?? "";
    fill(last, `**${bed.title}** rests [${bed.id}], and so does the next one [${map.id}]. What comes after that stands in the notes [${doc}, ${bed.id}].`, { at: 0, since: 0, known: places, where: whereOf(overview) }, false);
    const opens = last.querySelectorAll<HTMLElement>("button.psn-ref");
    if (opens.length !== 4 || /[[\]]/.test(last.textContent ?? "")) throw new Error(opens.length + " references that open, not 4: " + gist(last.textContent ?? ""));
    last.scrollIntoView({ block: "center" });
    // By a real Tab: after a click nothing shows where the keyboard is, and no line stands there either.
    const tells = () => shown(".psn-tells").map((e) => e.textContent).join(" ");
    const stops = Array.from(document.querySelectorAll<HTMLElement>(".psn-talk :is(button, a[href], summary, input, select, textarea, [tabindex='0'])")).filter(seen);
    const before = stops[stops.indexOf(opens[0]) - 1];
    if (!before) throw new Error("nothing stands before the first reference");
    before.focus({ preventScroll: true });
    await must(() => document.activeElement === before && !tells().includes(bed.title), () => "it speaks before it is reached: " + gist(tells()));
    await key(KEY.tab);
    await must(() => document.activeElement === opens[0] && tells().includes(bed.title), () => "it does not say what it opens: " + gist(tells()) + "; the keyboard is on " + named(document.activeElement));
    await key(KEY.escape);
    await must(() => !tells() && document.activeElement === opens[0], () => "Escape leaves the line there: " + gist(tells()) + "; the keyboard is on " + named(document.activeElement));
    await key(KEY.tab);
    await must(() => document.activeElement === opens[1] && tells().includes(map.title), () => "the next one says " + gist(tells()) + "; the keyboard is on " + named(document.activeElement));
    await key(KEY.tab, "shift");
    await must(() => document.activeElement === opens[0] && tells().includes(bed.title), () => "back on the first one it says " + gist(tells()));
    if (env.pictures) {
      await picture("dark-persona-refs");
      await wants("Light");
      await picture("light-persona-refs");
      await wants("Dark");
    }
    one(".psn-write").focus();
    await must(() => !tells(), () => "the line stays when the keyboard has left: " + gist(tells()));
    // Its own words again.
    fill(last, said, look, false);
    await must(() => /Noted: “Use small words\.”/.test(talkText()), () => "it does not say what it noted: " + gist(talkText()));
    await press("Undo", ".psn-turn");
    await must(() => !/Noted: “Use small words/.test(talkText()), "the note stays after Undo");
    await press("What it knows", ".psn-head");
    const known = () => shown(".psn-known").map((e) => e.textContent).join(" ");
    await must(() => /You took it back/.test(known()) && /greenhouse is 4711/.test(known()), () => "it does not show what it knows: " + gist(known()));
    // The first answer is a line that opens, with names for the short ones and all of its words.
    await must(() => shown(".psn-answered").length === 1, () => "no long answer that opens: " + gist(known(), 40));
    const long = one(".psn-answered") as HTMLDetailsElement;
    if (/[sqd]-[0-9a-f]{4}/.test(long.textContent ?? "") || !/Which colour/.test(long.querySelector("summary")!.textContent ?? "") || !long.querySelector("td strong") || !/Both wait for one answer/.test(long.textContent ?? "")) throw new Error("the long answer says " + gist(long.textContent ?? "", 40));
    if (env.pictures) {
      await picture("dark-persona-knows");
      await wants("Light");
      await picture("light-persona-knows");
      await wants("Dark");
      await resize(SMALL);
      await picture("dark-persona-knows-small");
      await resize(LARGE);
    }
    const code = () => shown(".psn-knows").find((e) => /4711/.test(e.textContent ?? ""));
    const forget = Array.from(code()!.querySelectorAll("button")).find((b) => b.textContent === "Forget")!;
    forget.scrollIntoView({ block: "center" });
    await sleep(700);
    await click(forget);
    await must(() => shown(".psn-sure").length === 1 && /Claude's own record/.test(known()) && /\.jsonl/.test(known()), () => "it does not ask, or does not say where Claude has it: " + gist(known()));
    // Escape leaves it. Then by keyboard to the end.
    await key(KEY.escape);
    await must(() => shown(".psn-sure").length === 0 && !!code(), "Escape does not leave it");
    await sleep(700);
    await click(Array.from(code()!.querySelectorAll("button")).find((b) => b.textContent === "Forget")!);
    await must(() => shown(".psn-sure").length === 1, "it does not ask again");
    shown(".psn-sure")[0].scrollIntoView({ block: "center" });
    if (env.pictures) await picture("dark-persona-forget");
    await press("Forget it", ".psn-sure");
    await must(() => /nowhere any more/.test(known()) && !/4711/.test(shown(".psn-root").map((e) => e.textContent).join(" ")), () => "it is still there: " + gist(shown(".psn-root").map((e) => e.textContent).join(" ")));
    await must(() => /You had this message forgotten/.test(talkText()), "the talk does not say that there was one");
    if (env.pictures) {
      await picture("dark-persona-forgotten");
      await wants("Light");
      await picture("light-persona-forgotten");
      await wants("Dark");
    }
    await press("Begin a new talk", ".psn-sure");
    await must(() => /The next message begins a new talk/.test(known()), () => "no new talk: " + gist(known()));
    await key(KEY.escape);
    await must(() => shown(".psn-known").length === 0 && shown(".psn-project").length > 0, "Escape does not lead back to the side");
    /** Opens a line of the side, as a click on it does. */
    const unfold = async (part: string) => {
      const line = shown(part)[0] as HTMLDetailsElement | undefined;
      if (!line) throw new Error("no line " + part + ": " + gist(rootText()));
      line.scrollIntoView({ block: "center" });
      if (!line.open) await click(line.querySelector("summary")!);
      await must(() => (shown(part)[0] as HTMLDetailsElement).open, part + " does not open");
    };
    const rootText = () => shown(".psn-one").map((e) => e.textContent).join(" ");
    const inView = async (part: string, name: string) => {
      shown(part)[0].scrollIntoView({ block: "center" });
      await picture(name);
    };
    if (env.pictures) {
      // One project alone stands open.
      await inView(".psn-project", "dark-persona-project");
      await wants("Light");
      await inView(".psn-project", "light-persona-project");
      await wants("Dark");
    }
    // What a keeper left for this one: seen, and one of them deleted by keyboard.
    const left = () => shown(".psn-passed").map((e) => e.textContent).join(" ");
    await must(() => /Notes from keepers/.test(left()) && /twelve beds/.test(left()) && /garden-map's keeper/.test(left()), () => "it does not show what a keeper left: " + gist(rootText()));
    await unfold(".psn-passed");
    if (env.pictures) {
      await inView(".psn-passed", "dark-persona-passed");
      await wants("Light");
      await inView(".psn-passed", "light-persona-passed");
      await wants("Dark");
      await resize(SMALL);
      await inView(".psn-passed", "dark-persona-passed-small");
      await resize(LARGE);
    }
    await sleep(700);
    button("Delete", ".psn-passed")!.focus();
    await key(KEY.enter);
    await must(() => !/twelve beds/.test(left()) && /legend is drawn/.test(left()), () => "it is not deleted, or the other one is: " + gist(left()), 15000);
    // What Tether counted for itself: stopped, begun again and deleted, by keyboard.
    const counted = () => shown(".psn-counted").map((e) => e.textContent).join(" ");
    await must(() => /stood still for 15 minutes 14 times: 3 at a permission/.test(counted()) && /90% in auto mode/.test(counted()) && /pushed about 6 times/.test(counted()), () => "it does not say what was counted: " + gist(counted()));
    await unfold(".psn-counted");
    if (env.pictures) {
      await inView(".psn-counted", "dark-persona-counted");
      await wants("Light");
      await inView(".psn-counted", "light-persona-counted");
      await wants("Dark");
      await resize(SMALL);
      await inView(".psn-counted", "dark-persona-counted-small");
      await resize(LARGE);
    }
    const count = async (label: string, then: RegExp) => {
      await must(() => !!button(label, ".psn-counted"), () => `there is no ${label}: ` + gist(counted()));
      await sleep(700);
      button(label, ".psn-counted")!.focus();
      await key(KEY.enter);
      await must(() => then.test(counted()), () => `${label} does nothing: ` + gist(counted()), 15000);
    };
    await count("Stop counting", /Counting is off/);
    await count("Delete what was counted", /off *Nothing\./);
    await count("Count again", /Stop counting/);
    // What its sessions may do without the person: read, marked, given by a key, and taken back.
    const card = () => shown(".psn-rights").map((e) => e.textContent).join(" ");
    await must(() => !!button("See the card", ".psn-may"), () => "no project has a card for its right: " + gist(rootText()));
    await unfold(".psn-may");
    if (env.pictures) {
      await inView(".psn-may", "dark-persona-may");
      await wants("Light");
      await inView(".psn-may", "light-persona-may");
      await wants("Dark");
    }
    await press("See the card", ".psn-may");
    await must(() => /branch live/.test(card()) && !!button("Give this right", ".psn-rights"), () => "the card does not come: " + gist(card(), 30) + gist(shown(".psn-problem").map((e) => e.textContent).join(" ")), 15000);
    for (const what of ["Not given.", "example-org/garden-map", "branch main", "every push, by preview.yml", "names an environment", "gh workflow run print.yml --ref main", "make deploy-dev", "A session wanted this.", "These worktrees lie elsewhere", "trees/new-beds", "5 not marked", "Merge of #12 into main", "GitHub"]) if (!card().includes(what)) throw new Error(`the card does not say ${what}: ` + gist(card(), 40));
    const choices = () => all(".psn-way select") as HTMLSelectElement[];
    if (/every push, by test\.yml/.test(card())) throw new Error("an ordinary test has to be marked");
    if (env.pictures) {
      await picture("dark-persona-right");
      await wants("Light");
      await picture("light-persona-right");
      await wants("Dark");
      await inView(".psn-way", "dark-persona-right-marks");
      await inView(".psn-rights .psn-foot", "dark-persona-right-end");
    }
    // The button comes before all that is only good to know, and that is one line until it is opened.
    const lowest = choices().at(-1)!, fold = shown(".psn-gaps")[0] as HTMLDetailsElement | undefined;
    const give = button("Give this right", ".psn-rights")!;
    const after = (a: Node, b: Node) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
    if (!fold || fold.open || !after(lowest, give) || !after(give, fold)) throw new Error("the button is not right after the marks");
    fold.open = true;
    if (!/stops mistakes/.test(card())) throw new Error("the card does not say what the guard is not");
    if (env.pictures) await inView(".psn-gaps", "dark-persona-right-gaps");
    fold.open = false;
    const marked: Record<string, string> = { "way branch main": "test", "way branch live": "production", "way make deploy-dev": "test" };
    for (const way of choices()) {
      const to = marked[way.dataset.key ?? ""];
      if (!to) continue;
      way.value = to;
      way.dispatchEvent(new Event("change", { bubbles: true }));
    }
    // Another branch by hand: it is production from the start, and without a mark the card says that it goes through.
    const pick = choices().find((s) => s.dataset.key === "another");
    if (!pick || ![...pick.options].some((o) => o.value === "site")) throw new Error("no other branch can be marked");
    pick.value = "site";
    pick.dispatchEvent(new Event("change", { bubbles: true }));
    const site = choices().find((s) => s.dataset.key === "way branch site");
    if (site?.value !== "production" || document.activeElement !== site || site.options[0].text !== "Not marked: goes through") throw new Error("another branch is not asked about as production");
    if (env.pictures) await inView('[data-key="way branch site"]', "dark-persona-right-another");
    await sleep(700);
    button("Give this right", ".psn-rights")!.click();
    await sleep(700);
    if (button("Take it back", ".psn-rights")) throw new Error("a click that no hand made gave it");
    button("Give this right", ".psn-rights")!.focus();
    await key(KEY.enter);
    await must(() => !!button("Take it back", ".psn-rights"), () => "a key does not give it: " + gist(card()) + gist(shown(".psn-problem").map((e) => e.textContent).join(" ")), 15000);
    if (choices().filter((s) => s.value).length !== 4) throw new Error("the marks are not kept");
    if (env.pictures) {
      shown(".psn-body")[0].scrollTop = 0;
      await picture("dark-persona-right-given");
      await resize(SMALL);
      await inView(".psn-way", "dark-persona-right-small");
      await wants("Light");
      await inView(".psn-rights .psn-foot", "light-persona-right-small-end");
      await wants("Dark");
      await resize(LARGE);
    }
    await sleep(700);
    button("Take it back", ".psn-rights")!.focus();
    await key(KEY.enter);
    await must(() => /Not given\./.test(card()) && !button("Take it back", ".psn-rights"), () => "it is not taken back: " + gist(card()), 15000);
    await sleep(300);
    await key(KEY.escape);
    await must(() => !shown(".psn-rights").length && /Nothing is given/.test(rootText()), () => "Escape does not lead back: " + gist(rootText()));
    // One for the garden: read first, then made by a click, and looked at by keyboard. Nobody wakes.
    const names = () => shown(".psn-name").map((e) => e.textContent ?? "");
    if (names().length) throw new Error("there is a keeper that nobody made: " + names().join(", "));
    await must(() => shown(".psn-keepers").length === 1, () => "it does not ask which project gets one: " + gist(rootText()));
    await unfold(".psn-keepers");
    if (env.pictures) await inView(".psn-keepers", "dark-persona-keepers");
    await press("See who it would be", ".psn-keepers");
    await must(() => /You look after garden-map/.test(shown(".psn-birth").map((e) => e.textContent).join(" ")) && !!button("Create this keeper", ".psn-birth"), () => "it does not show who it would be: " + gist(rootText()));
    if (names().length) throw new Error("to read it made one");
    if (env.pictures) {
      await picture("dark-persona-birth");
      await wants("Light");
      await picture("light-persona-birth");
      await wants("Dark");
      await inView(".psn-birth .psn-foot", "dark-persona-birth-end");
    }
    await press("Create this keeper", ".psn-birth");
    await must(() => names().length === 2 && /^garden-map's keeper/.test(shown(".psn-name.is-front")[0]?.textContent ?? "") && /garden-map's keeper/.test(shown(".psn-head h2")[0]?.textContent ?? ""), () => "it is not there: " + gist(rootText()), 15000);
    if (button("Settings", ".psn-head") || /Use small words/.test(rootText())) throw new Error("the keeper shows what is not its own: " + gist(rootText()));
    if (shown(".psn-about").length || !/knows garden-map and no other project/.test(rootText())) throw new Error("the keeper asks about which project: " + gist(rootText()));
    if (env.pictures) {
      await picture("dark-persona-keeper");
      await wants("Light");
      await picture("light-persona-keeper");
      await wants("Dark");
      await resize(SMALL);
      await picture("dark-persona-keeper-small");
      await resize(LARGE);
    }
    shown(".psn-name.is-front")[0].focus();
    await key(KEY.left);
    await must(() => shown(".psn-name.is-front")[0] === shown(".psn-name")[0] && document.activeElement === shown(".psn-name")[0] && !!button("Settings", ".psn-head"), () => "the arrow does not lead to the other one: " + gist(rootText()));
    await key(KEY.right);
    await must(() => shown(".psn-name.is-front")[0] === shown(".psn-name")[1] && !!button("Give up this keeper", ".psn-leave"), () => "the arrow does not lead back: " + gist(rootText()));
    if (names().some((n) => /awake/.test(n))) throw new Error("one woke by being looked at: " + names().join(", "));
    await press("Give up this keeper", ".psn-leave");
    if (env.pictures) await inView(".psn-leave", "dark-persona-leave");
    await press("Give it up", ".psn-leave");
    await must(() => !names().length && !!button("Settings", ".psn-head"), () => "it is still there: " + gist(rootText()), 15000);
    await key(KEY.j, "command");
    await must(() => shown(".psn-root").length === 0, "the same key does not lead back");
    await keyboardIn(".lay-claude", "after the way back");
    return "set up, shown, one message forgotten, and left by keyboard";
  });

  await check("a turn without its guard", async () => {
    const rows = () => shown(".wts-row").filter((e) => /guard was not there/.test(e.textContent ?? ""));
    const all = await api.ptyList();
    const map = all.find((p) => /Draw the garden map/.test(p.note)) ?? all[0];
    if (!map) throw new Error("no terminal runs");
    await emit("tether://missed", { [map.id]: { at: Date.now(), text: "A persona set this going, and Tether's guard was not there. Tether has stopped it." } });
    await must(() => rows().length === 1, () => "it does not stand under Needs you: " + gist(shown(".wts").map((e) => e.textContent).join(" ")));
    if (env.pictures) await picture("dark-guard-missed");
    await emit("tether://missed", {});
    await must(() => rows().length === 0, "it stays after the person has seen to it");
    return "it needs the person, until they have seen to it";
  });

  await check("the one to talk to, awake", async () => {
    if (IS_WINDOWS) throw new Skip("a persona cannot start on Windows yet");
    // A stand-in with the hooks, the tools and the terminal of the real one.
    await key(KEY.j, "command");
    await must(() => shown(".psn-write").length === 1, "Cmd+J does not lead to it");
    const bar = () => shown(".psn-bar").map((e) => e.textContent).join(" ") + " " + shown(".psn-problem").map((e) => e.textContent).join(" ");
    const says = (what: string, ms = 30000) => must(() => bar().includes(what), () => `it does not say "${what}" but: ` + gist(bar(), 30), ms);
    // What lies in a closed line has a place on the page too, and nobody sees it.
    const button = (text: string, within: string) => shown(within + " button").find((b) => b.checkVisibility() && b.textContent!.startsWith(text)) as HTMLButtonElement | undefined;
    const press = async (text: string, within: string) => {
      await must(() => !!button(text, within), () => `no button "${text}"; there is ` + gist(shown(within).map((e) => e.textContent).join(" ")), 10000);
      await sleep(700);
      await click(button(text, within)!);
    };
    const three = async (name: string) => {
      if (!env.pictures) return;
      await picture("dark-" + name);
      await wants("Light");
      await picture("light-" + name);
      await wants("Dark");
      await resize(SMALL);
      await picture("dark-" + name + "-small");
      await resize(LARGE);
    };
    await press("Switch it on", ".psn-box");
    await must(() => !button("Switch it on", ".psn-box"), () => "it stays off: " + gist(bar()), 10000);
    await click(one(".psn-write"));
    await says("Varde listens.");
    await must(() => !!button("Let it sleep", ".psn-bar") && !!button("Terminal", ".psn-bar") && !button("Stop", ".psn-box"), () => "awake it offers " + gist(bar()));
    await three("persona-awake");
    // The list is one click away, and what is typed then stands in it.
    await press("Add", ".psn-list-line");
    await must(() => !!document.activeElement?.matches('.psn-list-line [data-key="add"]'), () => "after Add the keyboard is on " + named(document.activeElement));
    await hand("type Print the map");
    await key(KEY.enter);
    await must(() => /Print the map/.test(shown(".psn-ours").map((e) => e.textContent).join(" ")), () => "it is not on the list: " + gist(shown(".psn-list-line").map((e) => e.textContent).join(" ")));

    // Its real terminal, by the button and away again by the key.
    const screen = () => shown(".psn-screen").map((e) => e.textContent).join(" ");
    await press("Terminal", ".psn-bar");
    await must(() => /Stand-in/.test(screen()), () => "its terminal shows " + gist(screen()), 10000);
    if (env.pictures) await picture("dark-persona-terminal");
    await key(KEY.e, "command");
    await must(() => !shown(".psn-screen").length, "Cmd+E does not put the terminal away");

    // The answer grows. What was there stays the same, and no mark is seen on the way.
    const answers = () => all(".psn-answer");
    const ask = async (text: string) => {
      await click(one(".psn-write"));
      await hand("type " + text);
      await key(KEY.enter);
    };
    const n = answers().length;
    const lengths = new Set<number>();
    const wrong: string[] = [];
    let kept: Element | undefined;
    const look = () => {
      const a = answers()[n];
      if (!a) return;
      const text = a.textContent ?? "";
      lengths.add(text.length);
      const ref = a.querySelector("button.psn-ref") ?? undefined;
      if (kept && ref !== kept) wrong.push("another button");
      kept = ref ?? kept;
      if (/\*\*|##|\]/.test(text)) wrong.push(gist(text));
    };
    const sees = new MutationObserver(look);
    sees.observe(one(".psn-scroll"), { subtree: true, childList: true, characterData: true });
    try {
      await ask("Where does it stand?");
      await must(() => !!button("Stop", ".psn-box") || lengths.size > 0, () => "it does not think: " + gist(bar()), 15000);
      await must(() => /nobody has seen it on paper/.test(answers()[n]?.textContent ?? ""), () => "no whole answer: " + gist(answers()[n]?.textContent ?? bar()), 30000);
      await says("Varde listens.");
    } finally {
      sees.disconnect();
    }
    if (lengths.size < 6) throw new Error("it did not grow, it had only the lengths " + [...lengths].join(", "));
    if (wrong.length) throw new Error("while it grew: " + wrong.slice(0, 3).join(" | "));
    const opens = answers()[n].querySelectorAll("button.psn-ref");
    if (opens.length !== 3) throw new Error(opens.length + " references that open, not 3: " + gist(answers()[n].textContent ?? ""));
    await three("persona-answered");

    // One that is stopped in the middle.
    await ask("Take your time");
    await must(() => /says the session/.test(answers()[n + 1]?.textContent ?? ""), () => "the second one does not begin: " + gist(bar()), 30000);
    await says("Varde thinks.");
    await must(() => !!button("Stop", ".psn-box") && !button("Let it sleep", ".psn-bar"), () => "while it thinks it offers " + gist(bar()));
    await three("persona-answers");
    await press("Stop", ".psn-box");
    await must(() => /You stopped it here/.test(shown(".psn-talk").map((e) => e.textContent).join(" ")) && !button("Stop", ".psn-box"), () => "Stop does nothing: " + gist(bar()), 15000);
    await says("Varde listens.");
    await press("Let it sleep", ".psn-bar");
    await says("Varde is asleep.", 15000);
    if (env.pictures) await picture("dark-persona-asleep");
    await click(one(".psn-switch input"));
    await says("Varde is off.");
    await key(KEY.j, "command");
    await must(() => shown(".psn-root").length === 0, "the same key does not lead back");
    await keyboardIn(".lay-claude", "after it was awake");
    return `woken, seen in its terminal, one answer in ${lengths.size} steps, one stopped, asleep and off`;
  });

  await check("the agents", async () => {
    if (!IS_MAC) throw new Skip("only a Mac keeps rooms");
    const app = await api.appEnv("TETHER_SMOKE_APP");
    const [map, colours] = ["Draw the garden map", "Give every plant its colour"];
    for (const title of [map, colours]) if (!shown(".lay-claude .term-tab").some((e) => e.textContent?.includes(title))) await open(title);
    let steps = 0;
    /** What a session does with a tool of Tether. The stand-in has the way of the real one to it. */
    const uses = async (title: string, name: string, args: object, sees: string) => {
      await click(one(".lay-claude .term-tab", title));
      const n = ++steps;
      claude.sendText("/tool " + app + " " + JSON.stringify({ jsonrpc: "2.0", id: "step-" + n, method: "tools/call", params: { name, arguments: args } }) + "\r");
      const flat = () => claude.screenText().replace(/\s+/g, "");
      await must(() => flat().includes("TOLD:") && flat().split('"step-' + n + '"').length > 2 && flat().includes(sees.replace(/\s+/g, "")), () => name + " of " + title + ": " + gist(claude.screenText().split("\n").slice(-14).join("\n"), 14), 15000);
    };
    // A session comes in when its tools begin. The stand-in has none until it uses one.
    await uses(map, "room_who", {}, "You are");
    await uses(colours, "room_who", {}, map);
    await uses(map, "room_write", { text: "The table of beds has a new column: how much sun each bed gets. Read it again before you draw." }, "Nobody was woken");
    await uses(map, "room_make", { room: "The legend", for: "One legend for the map and the printed page", wakes: true }, "is there");
    await uses(map, "room_write", { room: "Everyone", to: colours, text: 'I made a room for the legend. Join it when the colours are settled.' }, "Sent to 1");
    await uses(colours, "room_join", { room: "The legend" }, "You are in");
    await uses(colours, "room_write", { room: "The legend", text: "Beans are a warm green, kale a blue one.\nNo two greens stand side by side, so the legend can be read in grey too." }, "Sent to 1");
    await uses(map, "room_write", { room: "The legend", text: "Good. Then I put the legend at the south edge, five lines." }, "Sent to 1");

    await uses(map, "news_post", { title: "The map of the garden is drawn", text: "All beds are on it, and it prints on one page. You can hang it in the shed.", kind: "finished", link: "beds.csv" }, "under News");
    await uses(map, "news_post", { title: "The south bed gets six hours of sun", text: "Kale can stay there; beans want the north side.", kind: "result", link: "https://example.test/sun" }, "under News");
    await uses(colours, "news_post", { title: "Two plants have the same green", text: 'The table names <b>mint</b> twice, so the map shows one of them only.', kind: "trouble" }, "under News");

    const pane = ".agt-root";
    await must(() => one(".agt-number").textContent === "3", () => "the tab does not count three: " + one(".agt-number").textContent);
    await wants("Agents");
    await click(one(".agt-part", "News"));
    await must(() => shown(".agt-card").length === 3 && /Two plants/.test(shown(".agt-card")[0].textContent ?? ""), () => "the cards: " + gist(one(pane).textContent ?? ""));
    if (shown(".agt-card b").length) throw new Error("the words of a session became markup");
    await must(() => !shown(".agt-number").length, "what was on the screen still counts as new");
    const both = async (name: string) => {
      if (!env.pictures) return;
      await picture("dark-" + name);
      await wants("Light");
      await picture("light-" + name);
      await wants("Dark");
    };
    await both("agents-news");
    await sleep(700);
    const first = () => shown(".agt-card")[0];
    const press = (label: string) => click(Array.from(first().querySelectorAll<HTMLElement>("button")).find((b) => b.textContent === label)!);
    await press("Reply");
    const answer = one(".agt-reply textarea") as HTMLTextAreaElement;
    answer.value = "Keep the first one.";
    answer.dispatchEvent(new Event("input"));
    await sleep(700);
    await click(one(".agt-reply button", "Send"));
    await must(() => /Reply sent/.test(first().textContent ?? ""), () => "the reply did not go: " + gist(first().textContent ?? ""));
    await sleep(700);
    await press("Done");
    await must(() => shown(".agt-card").length === 2 && /Earlier \(1\)/.test(one(".agt-news-list").textContent ?? ""), () => "it was not put away: " + gist(one(pane).textContent ?? ""));
    await uses(colours, "room_read", {}, "Keep the first one.");
    await wants("Agents");
    await click(one(".agt-part", "Rooms"));
    await must(() => shown(pane).length === 1 && shown(".agt-row").length === 2, () => "no rooms: " + gist(all(pane).map((e) => e.textContent).join(" ")));
    if (!/^Everyone/.test(shown(".agt-row")[0].textContent ?? "") || !shown(".agt-row")[1].classList.contains("is-new")) throw new Error("the list: " + shown(".agt-row").map((e) => e.className + " " + e.textContent).join(" | "));
    await must(() => /how much sun/.test(one(".agt-talk").textContent ?? ""), "Everyone is empty");
    await must(() => !!document.activeElement?.closest(pane), () => "the keyboard is in " + named(document.activeElement));
    await click(one(".agt-row", "The legend"));
    await must(() => shown(".agt-said").length === 2 && one(".agt-name").textContent === "The legend", () => "the room says " + gist(one(".agt-talk").textContent ?? ""));
    // The person writes there, by key.
    const field = one(".agt-write textarea") as HTMLTextAreaElement;
    await click(field);
    field.value = "Leave room for a sixth line.";
    await key(KEY.enter);
    await must(() => shown(".agt-said.is-mine").length === 1 && field.value === "", () => "it was not sent: " + gist(one(".agt-room").textContent ?? ""));
    await must(() => !one(".agt-row", "The legend").classList.contains("is-new"), "what is in sight counts as new");
    await both("agents-room");
    await click(one(".agt-top button", "in it"));
    await must(() => shown(".agt-people li").length === 2, "the members do not show");
    await both("agents-members");
    await sleep(700);
    await click(one(".agt-people li button", "Take out"));
    await must(() => shown(".agt-people li").length === 1, () => "it was not taken out: " + gist(one(".agt-room").textContent ?? ""));
    // Whom the person took out does not come back by itself, and hears why.
    await uses(shown(".agt-people .agt-who")[0].textContent === map ? colours : map, "room_join", { room: "The legend" }, "has taken you out");
    await wants("Agents");
    if (env.pictures) {
      await click(one(".agt-top button", "in it"));
      await resize(SMALL);
      await picture("dark-agents-small");
      await resize(LARGE);
    }
    await click(one(".agt-list button", "New room"));
    await must(() => dialogTitle() === "New room", "no form for a new room");
    if (env.pictures) await pictureAsIs("dark-agents-new-room");
    await key(KEY.escape);
    await noDialog();
    // A room that waits stands under "Needs you", and from there it is one click. Here only its number is made up.
    const shows = api.roomShow;
    api.roomShow = async () => {
      const r = await shows();
      return { ...r, rooms: r.rooms.map((x) => ({ ...x, calls: x.name === "The legend" })) };
    };
    try {
      await click(one(".agt-row", "Everyone"));
      await click(one(".agt-part", "News"));
      await click(one(".lay-claude .term-tab", map));
      await emit("tether://room");
      const row = () => shown(".wts-row[data-wait=room]")[0];
      await must(() => !!row(), () => "nothing under Needs you: " + gist(shown(".wts-row").map((e) => e.textContent).join(" | ")));
      // It was behind this tab while the colours changed.
      const ground = () => getComputedStyle(one(".lay-claude .xterm-scrollable-element")).backgroundColor;
      if (Number(/\d+/.exec(ground())?.[0]) > 128) throw new Error("the window is dark, and the terminal " + ground());
      if (env.pictures) await picture("dark-agents-needs-you");
      await click(row()!.querySelector<HTMLElement>(".wts-go")!);
      await must(() => shown(".agt-name")[0]?.textContent === "The legend", () => "it led to " + gist(all(pane).map((e) => e.textContent).join(" ")));
    } finally {
      api.roomShow = shows;
      await emit("tether://room");
    }
    await must(() => !shown(".wts-row[data-wait=room]:not(.is-gone)").length, "it still stands under Needs you");
    // The other way there is in the menu of the sidebar.
    await click(one(".lay-claude .term-tab", map));
    await click(one("[data-action=more]"));
    await click(one(".ses-menu-item", "Agents"));
    await must(() => shown(pane).length === 1, "More does not lead to the tab");
    await click(one(".lay-claude .term-tab", map));
    return "two sessions told three things and wrote in a room, the person answered both ways and took one out";
  });

  from("page");
  await check("dark for this part", async () => {
    if (hd.ctx.theme() !== "dark") await wants("Dark");
    await must(() => hd.ctx.theme() === "dark", "the theme did not change");
  });

  await check("one word for what a session does", async () => {
    // Its row, its tab and the top bar, with a terminal that says nothing, as on Windows: only Claude's own file speaks.
    const title = "Pick a font";
    await open(title);
    const signIn = (el: HTMLElement) => el.querySelector<HTMLElement>(".sign")?.dataset.sign;
    const row = () => one(".ses-row", title);
    const tab = () => one(".lay-claude .term-tab", title);
    const bar = () => one(".top-here .top-state").textContent ?? "";
    const tells = (line: string) => claude.sendText(line + "\r");
    const took: number[] = [];
    // Sooner than the list is read again, which is every 15 seconds.
    const at = env.cwd.replace(/\/code\/.*/, "/.claude/sessions");
    const written = async () => Promise.all((await api.fsList("local", at)).filter((f) => f.name.endsWith(".json")).map(async (f) => ({ path: at + "/" + f.name, text: (await api.fsReadText("local", at + "/" + f.name)).text, when: f.mtime ?? 0 })));
    const all3 = async (after: string, sign: string, word: string) => {
      const from = performance.now();
      tells(after);
      const seen = must(() => signIn(tab()) === sign && signIn(row()) === sign && bar() === word && signIn(one(".top-here")) === sign, () => `after ${after}: the bar says ${JSON.stringify(bar())}, the tab has ${signIn(tab())}, the row ${signIn(row())} and ${JSON.stringify(row().querySelector(".ses-time")?.textContent)}, not ${sign} and "${word}"`, 4000);
      await seen.catch(async (e) => {
        const pids = (await api.ptyList()).map((t) => t.pid);
        const files = await written().catch((why) => [{ path: String(why), text: "" }]);
        throw new Error(`${e instanceof Error ? e.message : e}; the terminals run as ${pids.join(" ")}; ${files.map((f) => f.path.split("/").pop() + " says " + (/"status":"(\w*)"/.exec(f.text)?.[1] ?? "nothing")).join(", ") || "no file"}`);
      });
      took.push(performance.now() - from);
    };
    const more = "ready, more in the background";
    await all3("/runs busy", "work", "working");
    await all3("/runs shell", "ready", more);
    await all3("/runs waiting", "needs", "asks");
    await all3("/runs idle", "ready", "ready");
    // A turn that ends while something else is in front: finished, until somebody looks. Its own file says so alone.
    await all3("/runs busy", "work", "working");
    const files = await written();
    const its = files.filter((f) => /"status":"busy"/.test(f.text) && /"waitingFor":""/.test(f.text)).sort((a, b) => b.when - a.when)[0];
    if (!its) throw new Error("no file of a session that works in " + at + ": " + files.map((f) => f.path).join(" "));
    const tabs = claude.count();
    await click(one(".ses-row", "Name the beds"));
    await must(() => inFront().includes("Name the beds"), "the other session is not in front");
    await api.fsWriteText("local", its.path, its.text.replace('"busy"', '"idle"'));
    const word = () => row().querySelector(".ses-time")?.textContent;
    await must(() => signIn(tab()) === "done" && signIn(row()) === "done" && word() === "finished" && shown(".top-finished").length === 1, () => `after its turn: the tab has ${signIn(tab())}, the row ${signIn(row())} and ${JSON.stringify(word())}`, 5000);
    if (env.pictures) await picture("dark-finished");
    await click(one(".top-finished"));
    await must(() => inFront().includes(title) && signIn(tab()) === "ready" && bar() === "ready", () => "after a look: " + inFront() + ", " + signIn(tab()) + ", " + bar());
    // It still runs, so it is asked first.
    hd.ctx.scriptDialogs({ confirm: () => true });
    try {
      await click(one(".lay-claude .term-tab", "Name the beds").querySelector<HTMLElement>(".term-tab-close")!);
      await must(() => claude.count() === tabs, "the other tab stayed");
    } finally {
      hd.ctx.scriptDialogs({});
    }
    // As on a Mac: the terminal says "working" also while only something beside the prompt works.
    tells("/runs shell");
    await all3("/state working", "ready", more);
    for (let i = 0; i < 2; i++) {
      await all3("/runs busy", "work", "working");
      await all3("/runs shell", "ready", more);
    }
    await all3("/state blocked", "needs", "asks");
    tells("/runs gone");
    tells("/exit");
    await must(() => tab().classList.contains("term-tab-exited") && bar() === "ended", () => "after its end the bar says " + bar());
    await click(tab().querySelector<HTMLElement>(".term-tab-close")!);
    await must(() => !shown(".lay-claude .term-tab").some((e) => (e.textContent ?? "").includes(title)), "its tab stayed");
    return took.length + " changes, the slowest after " + Math.round(Math.max(...took)) + " ms";
  });

  await check("a session as a page", async () => {
    if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
    const app = await api.appEnv("TETHER_SMOKE_APP");
    const page = () => shown(".tk")[0];
    const why = () => shown(".tk-why")[0]?.textContent ?? "";
    const comes = (what: string, ms = 5000) => must(() => !!page(), () => what + ": no page; the line says " + JSON.stringify(why()), ms);
    const goesAway = (what: string, ms = 6000) => must(() => !page() && shown(".lay-claude .xterm-screen").length === 1, () => what + ": the page stayed", ms);
    const tells = (line: string) => claude.sendText(line + "\r");
    if (all(".tk").length) throw new Error("there is a page although nobody asked for it");
    await wants("Sessions as pages");
    await must(() => dialogTitle() === "Sessions as pages", "the menu did not open the setting");
    await key(KEY.escape);
    await noDialog();
    /** The entry in the menu of a tab or a row. */
    const asPage = async (el: HTMLElement, name: string) => {
      await click(el, "right");
      await must(() => shown(".ses-menu-item").some((e) => /^Show as page/.test(e.textContent ?? "")), () => "the menu says " + shown(".ses-menu-item").map((e) => e.textContent).join(", "));
      if (name) await picture(name);
      await click(one(".ses-menu-item", "Show as page"));
    };
    // It runs before pages are switched on, and nothing is started for its page.
    let name = "Pick a font";
    await open(name);
    const tab = () => one(".lay-claude .term-tab", name);
    const ends = async () => {
      tells("/runs gone");
      tells("/exit");
      await must(() => tab().classList.contains("term-tab-exited"), "it did not end");
      await click(tab().querySelector<HTMLElement>(".term-tab-close")!);
      await must(() => !shown(".lay-claude .term-tab").some((e) => (e.textContent ?? "").includes(name)), "its tab stayed");
    };
    const begun = () => claude.screenText().split("FAKE CLAUDE ready").length - 1;
    await asPage(tab(), "dark-page-tab-menu");
    await must(() => dialogTitle() === "Sessions as pages", "the entry did not lead to the switch");
    await picture("dark-page-setting");
    await click(one(".ses-modal .ses-primary", "Switch on"));
    await noDialog();
    try {
      await must(() => /Claude is starting/.test(why()), () => "before Claude is ready the line says " + JSON.stringify(why()));
      tells("/runs idle");
      await comes("for a session that ran before");
      if (begun() !== 1) throw new Error("it was started again");
      await must(() => /Nothing was said/.test(shown(".tk-empty")[0]?.textContent ?? ""), () => "a page without words says " + JSON.stringify(page().innerText));
      await picture("dark-page-empty");
      // Its words come in blocks. A restart is offered once its terminal says when it rests, and it waits for
      // what may stand in Claude's box: the lines that are typed here count as that.
      const blocky = () => shown(".tk-blocks")[0];
      await must(() => !!blocky(), "nothing says that text comes in blocks");
      await click(one(".tk-blocks summary"));
      await picture("dark-page-blocks");
      const sends = async (text: string) => {
        await click(one(".tk-write"));
        await hand("type " + text);
        await key(KEY.enter);
        await click(one(".tk-note-line button", "It is empty, send"));
        await must(() => shown(".tk-text").some((e) => (e.textContent ?? "").includes("Done: " + text)) && /Ready/.test(one(".tk-state").textContent ?? ""), () => "no answer: " + page().innerText, 14000);
        if (!blocky().hasAttribute("open")) await click(one(".tk-blocks summary"));
      };
      await sends("Before the restart");
      await picture("dark-page-restart");
      await wants("Light");
      await picture("light-page-restart");
      await wants("Dark");
      tells("/runs idle");
      await click(one(".tk-blocks .btn", "Restart for live text"));
      await must(() => /Not restarted\. .*own box/.test(shown(".tk-note-line")[0]?.textContent ?? ""), () => "the restart says " + JSON.stringify(one(".tk-box").textContent));
      if (begun() !== 1) throw new Error("it was restarted over what stood there");
      await sends("Once more");
      await click(one(".tk-blocks .btn", "Restart for live text"));
      await must(() => begun() === 1 && /--plugin-dir/.test(claude.screenText().replace(/\n/g, "")), () => "it was not restarted with the mod: " + gist(claude.screenText()), 15000);
      if (!claude.screenText().replace(/\n/g, "").includes("--resume aaaaaaaa")) throw new Error("another session was started");
      if (all(".toast").some((t) => /limit/.test(t.textContent ?? ""))) throw new Error("it says something of a limit");
      tells("/runs idle");
      await must(() => !!page() && !blocky() && shown(".tk-text").length === 2, () => "after the restart: " + (page()?.innerText ?? why()), 9000);
      await picture("dark-page-restarted");
      await ends();
      name = "Count the rows";
      await open(name);
      await must(() => /Claude is starting/.test(why()), () => "a new one says " + JSON.stringify(why()));

      // What stands in a transcript is foreign: none of it may run, load or lead somewhere by itself.
      const at = (s: number) => new Date(Date.now() - 600000 + s * 1000).toISOString();
      let n = 0;
      let parent: string | null = null;
      const row = (type: string, more: object, s: number) => {
        const uuid = "bbbbbbbb-0000-4000-8000-" + String(++n).padStart(12, "0");
        const line = JSON.stringify({ type, uuid, parentUuid: parent, timestamp: at(s), isSidechain: false, cwd: env.cwd, gitBranch: "main", ...more });
        parent = uuid;
        return line;
      };
      const says = (text: string, s: number) => row("user", { message: { role: "user", content: text } }, s);
      const answers = (content: object, s: number) => row("assistant", { message: { role: "assistant", model: "claude-made-up-1", content: [content], usage: { input_tokens: 21000, cache_read_input_tokens: 40000, output_tokens: 300 } } }, s);
      const uses = (id: string, name: string, input: object, s: number) => answers({ type: "tool_use", id, name, input }, s);
      const gives = (id: string, content: string, result: object, s: number) => row("user", { message: { role: "user", content: [{ type: "tool_result", tool_use_id: id, content }] }, toolUseResult: result }, s);
      const said = [
        says("How many rows are in the table? And <b>please</b> look at the beds too.", 0),
        answers({ type: "thinking", thinking: "The table is small. I count it, and look at the file." }, 2),
        uses("t1", "Bash", { command: "wc -l beds.csv", description: "Count the rows" }, 3),
        gives("t1", "       3 beds.csv", { stdout: "       3 beds.csv", stderr: "" }, 4),
        uses("t2", "Read", { file_path: env.cwd + "/src/beds.js" }, 5),
        gives("t2", 'export const beds = ["north", "south"];', {}, 6),
        uses("t3", "Edit", { file_path: env.cwd + "/src/beds.js", old_string: "a", new_string: "b" }, 7),
        gives("t3", "changed", { structuredPatch: [{ oldStart: 1, oldLines: 1, newStart: 1, newLines: 2, lines: ['-export const beds = ["north", "south"];', '+export const beds = ["north", "south", "herbs"];', "+export const rows = 2;"] }] }, 8),
        answers({ type: "text", text: "There are **two rows** under the head of `beds.csv`:\n\n| Bed | Plant | Row |\n|---|---|--:|\n| North | Beans | 3 |\n| South | Kale | 5 |\n\nThe herbs are now in the list too:\n\n```js\n// all beds\nexport const beds = [\"north\", \"south\", \"herbs\"];\n```\n\nMore about it in [the plan](README.md:3) and on [this page](https://example.test/beds)." }, 9),
        row("system", { subtype: "turn_duration", durationMs: 9000 }, 9),
        says("Now something from a page I found.", 60),
        answers({ type: "text", text: 'It says:\n\n<img src=x onerror="document.body.dataset.bad=1"><script>document.body.dataset.bad=1</script><iframe src="https://example.test"></iframe>\n\n![a plan](https://example.test/plan.png) and [press here](javascript:document.body.dataset.bad=1)' }, 61),
      ];
      const write = async (lines: string[]) => {
        const file = env.pictures + "/said.jsonl";
        await api.fsWriteText("local", file, lines.join("\n") + "\n");
        tells("/writes " + file);
        await sleep(200);
      };
      await write(said);
      tells("/runs idle");
      await comes("after the start");
      await must(() => shown(".tk-said").length === 2 && shown(".tk-text").length === 2, () => "the page shows " + gist(page().innerText));
      if (page().querySelector("img, script, iframe, .tk a[href]") || document.body.dataset.bad) throw new Error("foreign text became more than text");
      if (!/Read 1 file, ran 1 command, changed 1 file · \+2 −1$/.test(one(".tk-work summary").textContent ?? "")) throw new Error("the work says " + one(".tk-work summary").textContent);
      if (!/^Worked for 9 s · done \d/.test(one(".tk-turn").textContent ?? "")) throw new Error("the end of the answer says " + one(".tk-turn").textContent);
      const size = () => one(".lay-claude .xterm-screen").getBoundingClientRect().width;
      await sayButtons(shown(".tk-text")[1], shown(".tk-said")[1], ".tk-box", "dark-page");

      // The keyboard: the page takes none of what is typed, and one key leads to the terminal and back.
      await click(one(".lay-claude .term-tab", "Count the rows"));
      await must(() => !!document.activeElement?.closest(".tk"), () => "after a click on the tab the keyboard is in " + named(document.activeElement));
      await key(KEY.j, "command");
      await goesAway("Cmd+J");
      await keyboardIn(".lay-claude", "after Cmd+J");
      const wide = size();
      await reaches("typed");
      await key(KEY.j, "command");
      await comes("Cmd+J again");
      if (!document.activeElement?.closest(".tk")) throw new Error("back on the page the keyboard is in " + named(document.activeElement));

      for (const theme of ["dark", "light"]) {
        if (hd.ctx.theme() !== theme) await wants("Light");
        await picture(theme + "-page");
        if (theme === "dark") {
          await click(one(".tk-all"));
          await must(() => shown(".tk-diff").length === 1, "the steps did not open");
          one(".tk-work").scrollIntoView();
          await picture("dark-page-open");
          await click(one(".tk-all"));
        }
      }
      await picture("light-page-foreign-text");
      await resize(SMALL);
      const cut = [...page().querySelectorAll<HTMLElement>("*")].find((e) => seen(e) && e.getBoundingClientRect().right > page().getBoundingClientRect().right + 1 && !e.closest(".tk-table, pre"));
      if (cut) throw new Error("wider than the small window: " + named(cut));
      await picture("light-page-small");
      await resize(LARGE);
      // The page has the size of text that terminal and files have, and Claude's box grows with it.
      const letters = () => getComputedStyle(one(".tk-text")).fontSize + " " + getComputedStyle(one(".tk-write")).fontSize;
      const usual = letters();
      if (usual !== "15px 15px") throw new Error("the page has letters of " + usual);
      await wants("150%");
      await must(() => parseFloat(letters()) > 20 && one(".tk-write").offsetHeight >= 40, () => "at 150% the page has letters of " + letters());
      await picture("light-page-text-150");
      await wants("100%");
      await must(() => letters() === usual, () => "back at 100% the page has letters of " + letters());
      await wants("Dark");

      // Find, by keyboard.
      await click(one(".tk-said"));
      await key(KEY.f, "command");
      await must(() => shown(".tk-find").length === 1, () => "Cmd+F opened no find; the keyboard is in " + named(document.activeElement) + (document.hasFocus() ? "" : ", not in this window") + "; " + shown(".tk").length + " page, the line says " + JSON.stringify(why()));
      await hand("type herbs");
      await must(() => /of 2/.test(one(".tk-find").textContent ?? ""), () => "find says " + one(".tk-find").textContent);
      await picture("dark-page-find");
      const keys: string[] = [];
      const hears = (e: KeyboardEvent) => keys.push(e.key + (e.isComposing ? " while composing" : ""));
      window.addEventListener("keydown", hears, true);
      await key(KEY.escape);
      await must(() => !shown(".tk-find").length, () => "Escape left find open; the page heard " + JSON.stringify(keys) + ", the keyboard is in " + named(document.activeElement));
      window.removeEventListener("keydown", hears, true);

      // It works, and more is said while the page is open.
      // Find has led away from the end, and who reads further up is left there.
      const below = shown(".tk-below")[0];
      if (below) await click(below);
      tells("/runs busy");
      await write([says("Print it on one page, please.", 590), uses("t9", "Bash", { command: "npm run print" }, 592)]);
      await must(() => shown(".tk-said").length === 3 && shown(".tk-now").length === 1 && /Working/.test(one(".tk-state").textContent ?? ""), () => "while it works the page shows " + gist(one(".tk-page").innerText.slice(-300)));
      const agree = (word: string, sign: string) => must(() => one(".top-state").textContent === word && [tab(), one(".ses-row", name)].every((e) => e.querySelector<HTMLElement>(".sign")?.dataset.sign === sign), () => "the page says " + one(".tk-state").textContent + ", the bar " + one(".top-state").textContent);
      await agree("working", "work");
      const top = shown(".tk-said")[2].getBoundingClientRect().top - one(".tk-page").getBoundingClientRect().top;
      if (Math.abs(top - 16) > 3) throw new Error("the new message stands " + Math.round(top) + " points from the top, scrolled to " + one(".tk-page").scrollTop + " of " + one(".tk-page").scrollHeight + " in " + one(".tk-page").clientHeight + (below ? ", from further up" : ", from the end"));
      await picture("dark-page-working");
      await write([gives("t9", "printed", {}, 594), answers({ type: "text", text: "It is printed." }, 595)]);
      tells("/runs idle");
      await must(() => shown(".tk-now").length === 0 && /It is printed/.test(page().innerText), "the answer did not come");
      await agree("ready", "ready");
      // "Working" can be there before the message, which goes to the top all the same.
      tells("/runs busy");
      await must(() => shown(".tk-now").length === 1, "it does not say that it works");
      await write([says("On thick paper, please.", 596)]);
      await must(() => shown(".tk-said").length === 4, "the message after the line Working did not come");
      const high = () => Math.round(shown(".tk-said")[3].getBoundingClientRect().top - one(".tk-page").getBoundingClientRect().top);
      await must(() => Math.abs(high() - 16) <= 3, () => "a message that came after the line Working stands " + high() + " points from the top");
      await write([answers({ type: "text", text: "It is on thick paper." }, 598)]);
      tells("/runs idle");
      await must(() => shown(".tk-now").length === 0 && /It is on thick paper/.test(page().innerText), "the answer about the paper did not come");

      // Written on the page: it arrives as one message, and the box is empty.
      const said2 = (text: string) => must(() => shown(".tk-said").some((e) => (e.textContent ?? "").replace(/Add moreCopyRead aloud$/, "").endsWith(text)), () => text + " is not on the page; the box says " + JSON.stringify(one(".tk-box").textContent) + ", the line " + JSON.stringify(why()), 9000);
      const field = () => one(".tk-write") as HTMLTextAreaElement;
      await click(field());
      await hand("type Print two copies");
      await picture("dark-page-writing");
      await key(KEY.enter);
      // What the test typed into the terminal could still stand there: the person is asked.
      await must(() => shown(".tk-note-line").length === 1, "nothing was asked about Claude's own box");
      await picture("dark-page-something-there");
      await click(one(".tk-note-line button", "It is empty, send"));
      await said2("Print two copies");
      if (field().value) throw new Error("the box still holds " + field().value);
      if (document.activeElement !== field()) throw new Error("after the button the keyboard is in " + named(document.activeElement));
      // It is there while it is written, and once it stands in the transcript it is there once.
      const claudes = () => shown(".tk-text").filter((e) => /^Done: Print two copies/.test(e.textContent ?? ""));
      await must(() => claudes().some((e) => e.dataset.id?.startsWith("live-")), () => "nothing was seen while it was written; " + page().innerText.slice(-200), 9000);
      await picture("dark-page-while-it-writes");
      // The next one waits until this answer is over, and then goes by itself.
      await must(() => shown(".tk-box .btn").some((b) => b.textContent === "Stop"), "there is no Stop while it works");
      await hand("type And one for the wall");
      await key(KEY.enter);
      await must(() => shown(".tk-wait").length === 1, () => "nothing waits; the box says " + one(".tk-box").textContent);
      await picture("dark-page-waiting");
      await said2("And one for the wall");
      await must(() => !shown(".tk-wait").length && /Done: And one for the wall/.test(page().innerText), "the answer to the second one did not come", 14000);
      if (claudes().length !== 1 || claudes()[0].dataset.id?.startsWith("live-")) throw new Error("the answer stands there " + claudes().length + " times");
      if (claude.screenText().includes("GOT:Print")) throw new Error("the message went by plain Enter");
      // What is read above may still be the text as it is written. A command said now would wait, and take no keyboard.
      await must(() => !shown(".tk-box .btn").some((b) => b.textContent === "Stop"), "the second answer did not end", 14000);
      // A command stands in the terminal, with the keyboard there, and Enter is the person's.
      await click(field());
      await hand("type /resume");
      await key(KEY.enter);
      await must(() => shown(".tk-sheet")[0]?.getAttribute("aria-label") === "/resume is in the terminal" && document.activeElement?.textContent === "Open in the terminal", "nothing says why it stays in the terminal");
      await picture("dark-page-stays");
      await key(KEY.enter);
      await goesAway("a command");
      await keyboardIn(".lay-claude", "with a command");
      if (/GOT:.*\/resume/.test(claude.screenText())) throw new Error("the command was sent");
      await sleep(CAREFUL_MS + 100);
      await key(KEY.enter);
      await must(() => /GOT:.*\/resume/.test(claude.screenText()), () => "the command does not stand there; " + gist(claude.screenText()));
      await key(KEY.j, "command");
      await comes("after the command");

      // The box: menus by keyboard, and what opens over it.
      const sheet = () => shown(".tk-sheet")[0];
      const opens = (name: string) => must(() => sheet()?.getAttribute("aria-label") === name, () => name + " did not open; there is " + (sheet()?.getAttribute("aria-label") ?? "nothing") + ", the box says " + JSON.stringify(one(".tk-box").textContent));
      const shuts = async () => {
        await key(KEY.escape);
        await must(() => !sheet() && document.activeElement === field(), () => "after Escape the keyboard is in " + named(document.activeElement));
      };
      const fits = (what: string) => {
        const edge = page().getBoundingClientRect();
        const out = [...page().querySelectorAll<HTMLElement>(".tk-foot *")].find((e) => seen(e) && e.getBoundingClientRect().right > edge.right + 1);
        // Beside the changes a small page has no box.
        const last = shown(".tk-box")[0] ?? one(".tk-changes");
        if (out || last.getBoundingClientRect().bottom > edge.bottom + 1) throw new Error(what + " leaves the page: " + named(out ?? last));
      };
      const wipe = async () => {
        await key(KEY.a, "command");
        await key("51");
        await must(() => !field().value, "the box was not emptied");
      };
      await click(field());
      await hand("type /");
      await must(() => shown(".tk-menu-line").length > 20, () => "the menu has " + shown(".tk-menu-line").length + " commands");
      await picture("dark-page-commands");
      await hand("type mode");
      await must(() => shown(".tk-menu-line")[0]?.textContent === "/model", () => "first is " + shown(".tk-menu-line")[0]?.textContent);
      await key(KEY.enter);
      await opens("Model");
      await picture("dark-page-model");
      await shuts();
      await hand("type Look at @");
      await must(() => shown(".tk-menu-line").length > 0, "no file is offered");
      await picture("dark-page-files");
      await key(KEY.down);
      await key(KEY.up);
      const first = shown(".tk-menu-line b")[0].textContent!;
      await key(KEY.tab);
      await must(() => field().value.trimEnd() === "Look at @" + first, () => "the box holds " + JSON.stringify(field().value));
      await key(KEY.escape);
      await key("1", "control");
      await must(() => !field().value && shown(".tk-chip").length === 1, () => "Ctrl+S left " + JSON.stringify(field().value));
      await picture("dark-page-aside");
      await key("1", "control");
      await must(() => /^Look at @/.test(field().value) && !shown(".tk-chip").length, "Ctrl+S did not bring it back");
      await wipe();

      // Without the mod a list says so, and leads to the terminal.
      await hand("type /mcp");
      await key(KEY.enter);
      await opens("MCP servers");
      await must(() => /live link/.test(sheet().textContent ?? ""), () => "it says " + sheet().textContent);
      await picture("dark-page-no-link");
      await shuts();

      // With what Claude would say, which this one cannot: made up here.
      const lists: Record<string, unknown> = {
        commands: [{ name: "model", description: "Choose the model", source: "builtin" }, { name: "compact", description: "Make room", source: "builtin" }, { name: "garden:prune", description: "Cut back what has grown too long", source: "plugin" }],
        now: { mode: "acceptEdits", effort: "high", context: { tokens: 61300, window: 200000, percent: 31 }, limits: [{ kind: "five_hour", percent: 84, resets: new Date(Date.now() + 5400000).toISOString() }, { kind: "seven_day", percent: 41 }] },
        config: [
          { key: "verbose", label: "Verbose output", description: "Shows more of what its tools say", kind: "boolean", value: true },
          { key: "theme", label: "Theme", kind: "choice", value: "dark", options: ["dark", "light"] },
          { key: "outputStyle", label: "Output style", description: "How Claude writes", kind: "choice", value: "default", options: ["default", "Explanatory", "Learning"] },
          { key: "language", label: "Language", kind: "text", value: "English" },
          { key: "permissionMode", label: "Default permission mode", kind: "choice", value: "default", options: ["default", "plan"] },
          { key: "autoUpdates", label: "Updates", kind: "boolean", value: true, locked: true },
        ],
        rules: { rules: [{ behavior: "deny", rule: "Read(./.env)", source: "projectSettings" }, { behavior: "allow", rule: "Bash(npm run draw:*)", source: "localSettings" }, { behavior: "allow", rule: "WebFetch(domain:example.test)", source: "userSettings" }], folders: [{ path: "/srv/seeds", source: "session" }] },
        plugins: { installed: [{ id: "garden-notes@shop", version: "1.2.0", scope: "user", on: true }, { id: "rain@shop", version: "0.3.1", scope: "project", on: false }, { id: "soil@old-shop", version: "2.0.0", scope: "user", on: true, errors: ["Marketplace \"old-shop\" was not found"] }] },
        "plugins offered": { installed: [], offered: [{ id: "bees@shop", about: "Counts the bees of a day", count: 900, source: "./bees" }, { id: "frost@shop", about: "Warns of frost", count: 40 }], markets: { shop: "github example/shop" } },
        servers: [{ name: "maps", scope: "project", state: "connected" }, { name: "weather", scope: "user", state: "needs-auth" }, { name: "soil", scope: "user", state: "failed" }, { name: "old-maps", scope: "user", state: "disabled" }],
        history: [{ text: "How many rows are in the table?", at: Date.now() - 60000, folder: env.cwd }, { text: "Print two copies\nand one for the wall", at: Date.now() - 86400000, folder: env.cwd }],
      };
      lists.usage = { ...(lists.now as object), parts: [{ name: "System prompt", tokens: 3200 }, { name: "Tools", tokens: 14100 }, { name: "Memory files", tokens: 1900 }, { name: "Messages", tokens: 42100 }], files: [{ path: env.cwd + "/CLAUDE.md", type: "Project", tokens: 1900 }], cost: { usd: 1.42 } };
      let works = false;
      let suggests: string | undefined;
      let agents = false;
      let newRows: Row[] = [];
      let goneRows: string[] = [];
      let running = false;
      let theirs: string | undefined;
      const real = { list: api.talkList, look: api.talkLook, mode: api.talkMode };
      api.talkList = async (_, what) => lists[what] ?? [];
      api.talkLook = async (tab, had) => {
        const s = await real.look(tab, had);
        if (!("facts" in s)) return s;
        const [rows, gone] = [[...s.rows, ...newRows], [...s.gone, ...goneRows]];
        [newRows, goneRows] = [[], []];
        return { ...s, rows, gone, facts: { ...s.facts, live: true, blocks: null, suggests, agents, theirs, background: running || s.facts.background, state: works ? "answers" : s.facts.state } };
      };
      try {
        const row = () => one(".tk-row").textContent ?? "";
        await must(() => /Accept edits.*Effort high.*61k of 200k.*5 hours 84%/.test(row()), () => "under the box stands " + row(), 8000);
        await picture("dark-page-row");
        // A picture and a long text from the clipboard.
        const keeps = api.talkPicture;
        api.talkPicture = async () => "0a.png";
        try {
          const canvas = document.createElement("canvas");
          canvas.width = canvas.height = 40;
          canvas.getContext("2d")!.fillStyle = "seagreen";
          canvas.getContext("2d")!.fillRect(0, 0, 40, 40);
          const drawn = await new Promise<Blob>((r) => canvas.toBlob((b) => r(b!), "image/png"));
          const pastes = (fill: (d: DataTransfer) => void) => {
            const data = new DataTransfer();
            fill(data);
            field().dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
          };
          pastes((d) => d.items.add(new File([drawn], "beds.png", { type: "image/png" })));
          pastes((d) => d.setData("text/plain", "a row\n".repeat(40)));
          await must(() => shown(".tk-chip").length === 2 && /beds\.png/.test(one(".tk-chips").textContent ?? "") && /^\[Pasted text 1, 41 lines\]$/.test(field().value), () => "after pasting there is " + one(".tk-chips").textContent + " and " + JSON.stringify(field().value));
          await picture("dark-page-pasted");
          await wants("Light");
          await picture("light-page-pasted");
          await wants("Dark");
          await click(one(".tk-chip .tk-quiet[title^=Remove]"));
          await click(field());
          await wipe();
          await must(() => !shown(".tk-chip").length, "the pasted things stayed");
        } finally {
          api.talkPicture = keeps;
        }
        // Other files: a path for one that was dropped, a copy of one that was pasted.
        const file = api.talkFile;
        api.talkFile = async (_, what) => ({ path: "path" in what ? what.path : "/copies/" + what.name });
        try {
          one(".tk-text").dispatchEvent(new CustomEvent("tether-dropped", { bubbles: true, detail: { paths: ["/srv/plan of beds.pdf"] } }));
          await must(() => field().value === '"/srv/plan of beds.pdf" ', () => "after a drop there is " + JSON.stringify(field().value));
          for (const bad of ["/srv/a\nand delete it", "/srv/a\u202Etxt.exe", '/srv/a" and "b']) one(".tk-text").dispatchEvent(new CustomEvent("tether-dropped", { bubbles: true, detail: { paths: [], path: bad } }));
          await must(() => /Rename the file/.test(shown(".tk-note-line")[0]?.textContent ?? ""), "nothing says that such a name does not go into a message");
          if (field().value !== '"/srv/plan of beds.pdf" ') throw new Error("a name that hides something gave " + JSON.stringify(field().value));
          const data = new DataTransfer();
          data.items.add(new File(["a,b"], "beds.csv", { type: "text/csv" }));
          field().dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
          await must(() => field().value === '"/srv/plan of beds.pdf" "/copies/beds.csv" ' && /copy of beds\.csv/.test(one(".tk-note-line").textContent ?? ""), () => "after a paste there is " + JSON.stringify(field().value));
          await picture("dark-page-files-given");
          await click(field());
          await wipe();
          await must(() => !shown(".tk-note-line").length, "the line about the copy stays without it");
        } finally {
          api.talkFile = file;
        }
        // What Claude suggests stands dim in the empty box until a key takes it.
        suggests = "Add the herbs to the plan";
        await must(() => field().placeholder === suggests && !field().value, () => "the empty box says " + field().placeholder, 8000);
        await picture("dark-page-suggested");
        await click(field());
        await key(KEY.tab);
        await must(() => field().value === suggests, () => "Tab took " + JSON.stringify(field().value));
        suggests = undefined;
        await wipe();
        // A note that stands only on Claude's screen. A digit for it goes once, and only while it is the same.
        const digits: unknown[] = [];
        const digit = api.talkDigit;
        const rule = "\u2500".repeat(60);
        const screen = (note: string) => new Promise<void>((r) => claude.frontTab()!.view.term.write("\x1b[2J\x1b[H\u25CF Two beds are free.\r\n\r\n\x1b[1m" + note + "\x1b[0m\r\n1: Look   0: Dismiss\r\n\r\n" + rule + "\r\n\u276F \r\n" + rule + "\r\n  \x1b[32mbeds\x1b[0m <b>4</b> free\r\n  \u23F8 manual mode on\r\n", r));
        const strip = () => shown(".tk-strip").map((e) => e.innerText).join(" | ");
        try {
          let change = false;
          api.talkDigit = async (_, n, at) => {
            digits.push([n, at]);
            if (change) await screen("Another note");
            return at === undefined ? { out: "stands", at: 7 } : { out: "sent", at: 8 };
          };
          await screen("A note \u00B7 The beds want water.");
          await must(() => /The beds want water/.test(strip()) && /beds <b>4<\/b> free/.test(strip()) && !/manual mode|Two beds/.test(strip()), () => "the strip says " + strip());
          await picture("dark-page-strip");
          await wants("Light");
          await picture("light-page-strip");
          await resize(SMALL);
          fits("the strip, small");
          await picture("light-page-strip-small");
          await resize(LARGE);
          await wants("Dark");
          // An agent beside it could ask something: only 0 stays here.
          agents = true;
          await must(() => shown(".tk-strip button").map((b) => b.textContent).join() === "0: Dismiss,Go to the terminal" && /1: Look goes only from the terminal/.test(strip()), () => "beside an agent: " + strip(), 8000);
          await picture("dark-page-strip-agent");
          await wants("Light");
          await resize(SMALL);
          fits("the strip beside an agent, small");
          await picture("light-page-strip-agent-small");
          await resize(LARGE);
          await wants("Dark");
          agents = false;
          await must(() => shown(".tk-strip button").length === 2 && shown(".tk-strip button")[0].textContent === "1: Look", () => "without it: " + strip(), 8000);
          await click(one(".tk-strip button", "1: Look"));
          await must(() => digits.length === 2, () => "pressed was " + JSON.stringify(digits));
          if (JSON.stringify(digits) !== "[[1,null],[1,7]]") throw new Error("pressed was " + JSON.stringify(digits));
          change = true;
          await must(() => !shown(".tk-strip button").some((b) => (b as HTMLButtonElement).disabled), "the choices stay shut");
          await click(one(".tk-strip button", "0: Dismiss"));
          await must(() => /has changed/.test(shown(".tk-note-line")[0]?.textContent ?? "") && /Another note/.test(strip()), () => "after another note: " + strip());
          if (digits.length !== 3) throw new Error("a digit went to another note");
          // The recap and the list of agents, as Claude Code 2.1.358 draws them: the page has both in places of its own.
          const once = ["\u25CF Two beds are free.", "", "\u203B recap: Two beds were counted. (disable recaps in /config)", "", rule, "\u276F ", rule, "  my own line", "  \u2191/\u2193 to select", "", "\u276F \u25CF main", "  \u25EF general-purpose  Looks at the beds   2s", "  \u2193 4 more"];
          await new Promise<void>((r) => claude.frontTab()!.view.term.write("\x1b[2J\x1b[H" + once.join("\r\n"), r));
          const recap: Row = { id: "recap-1", kind: "notice", name: "note", text: "Two beds were counted. (disable recaps in /config)", at: Date.now(), more: { recap: true } };
          const had = lists.work;
          lists.work = { can: true, items: ["Looks at the beds", "Counts the herbs"].map((name, i) => ({ id: "o" + i, what: "agent", name, at: Date.now() - 2000, runs: true, how: "", inside: false, reads: true })) };
          newRows = [recap];
          running = true;
          const own = () => [shown(".tk-note").filter((e) => /Two beds were counted/.test(e.textContent ?? "")).length, shown(".tk-run").filter((e) => /Looks at the beds/.test(e.textContent ?? "")).length].join();
          try {
            await must(() => strip().trim() === "my own line" && own() === "1,1", () => "with the recap and the agents the strip says " + strip() + ", and the page has of its own " + own(), 15000);
            await picture("dark-page-strip-once");
          } finally {
            lists.work = had;
            goneRows = [recap.id];
            running = false;
          }
          await must(() => own() === "0,0", () => "they stay: " + own(), 15000);
          await new Promise<void>((r) => claude.frontTab()!.view.term.write("\x1b[2J\x1b[H", r));
          await must(() => !shown(".tk-strip").length, "the strip stays");
        } finally {
          api.talkDigit = digit;
        }
        // Speaking. Claude's voice is made up here: what its lines say, and the words at the end.
        const heard: string[] = [];
        const voice = api.talkVoice;
        try {
          let can = "off";
          let words: (got: any) => void = () => {};
          const footer = (says: string) => new Promise<void>((r) => claude.frontTab()!.view.term.write("\x1b[2J\x1b[H" + rule + "\r\n\u276F \r\n" + rule + "\r\n  " + says + "\r\n", r));
          api.talkVoice = (async (_: string, act: string) => {
            if (act === "can") return { can, own: true };
            heard.push(act);
            if (act === "on") return (can = "hold"), "sent";
            if (act === "hold") return new Promise((r) => (words = r));
            if (act === "quiet") words({ why: null, text: "Water the beds tomorrow", sent: false });
            return true;
          }) as typeof api.talkVoice;
          const speak = () => one(".tk-speak");
          const held = async (what: "down" | "up") => {
            const r = speak().getBoundingClientRect();
            await hand(`${what} ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight}`);
          };
          // The page looks again when the person comes back from the terminal.
          await key(KEY.j, "command");
          await key(KEY.j, "command");
          await must(() => speak().textContent === "Speak", () => "the button says " + speak().textContent);
          await held("down");
          await held("up");
          await must(() => /voice is off/.test(shown(".tk-note-line")[0]?.textContent ?? ""), "it does not say that the voice is off");
          await picture("dark-page-voice-off");
          await click(one(".tk-note-line button", "Turn it on"));
          await must(() => speak().textContent === "Speak (Claude)", () => "turned on, the button says " + speak().textContent, 8000);
          await held("down");
          await must(() => speak().textContent === "Keep holding", () => "pressed, the button says " + speak().textContent + ", and Tether heard " + heard.join());
          const stood = speak().getBoundingClientRect().bottom;
          await footer("listening\u2026");
          await must(() => speak().textContent === "Listening", () => "held, the button says " + speak().textContent + ", the box holds " + JSON.stringify(field().value) + ", and Tether heard " + heard.join());
          if (/listening/.test(strip())) throw new Error("the line of the voice stands there twice");
          await sleep(400);
          if (Math.abs(speak().getBoundingClientRect().bottom - stood) > 1) throw new Error("the button moved away from under the finger");
          await picture("dark-page-voice");
          await wants("Light");
          await picture("light-page-voice");
          await footer("Transcribing\u2026");
          await held("up");
          await must(() => speak().textContent === "Writing", () => "let go, the button says " + speak().textContent);
          await footer("\u23F8 manual mode on");
          await must(() => field().value === "Water the beds tomorrow", () => "the box holds " + JSON.stringify(field().value));
          await resize(SMALL);
          fits("the box with Speak, small");
          await picture("light-page-voice-small");
          await resize(LARGE);
          await wants("Dark");
          // Space held in the empty box does the same, and leaves no space behind.
          await click(field());
          await wipe();
          await footer("listening\u2026");
          heard.length = 0;
          await hand("hold 49 1500");
          await footer("");
          await must(() => field().value === "Water the beds tomorrow", () => "after Space the box holds " + JSON.stringify(field().value) + ", and Tether heard " + heard.join());
          if (heard[0] !== "hold" || !heard.includes("go")) throw new Error("Space did not hold it: " + heard.join());
          // In words it is a space.
          heard.length = 0;
          await hand("hold 49 700");
          if (heard.length || !/tomorrow {2,}$/.test(field().value)) throw new Error("Space in words: " + JSON.stringify(field().value) + " " + heard.join());
          await wipe();
          // A talk out loud is the terminal's: it is typed there and not sent.
          await click(one(".tk-voice button", "Call"));
          await opens("/voice call is in the terminal");
          await must(() => /out loud/.test(sheet().textContent ?? "") && /Press Enter there/.test(sheet().textContent ?? ""), () => "it says " + sheet().textContent);
          await picture("dark-page-voice-call");
          await shuts();
        } finally {
          api.talkVoice = voice;
        }
        const mode = () => click(one('.tk-row [data-to="mode"]'));
        await mode();
        await opens("What Claude asks for");
        if (shown('.tk-sheet [aria-pressed="true"]').length !== 1 || shown(".tk-sheet .tk-choice").length !== 4) throw new Error("the modes are " + sheet().textContent);
        await picture("dark-page-mode");
        // It went somewhere, and nobody says where: no mode is named then, and not the one from before.
        api.talkMode = async () => {
          throw "Claude Code does not say which mode it is in now. Look in the terminal.";
        };
        const now = lists.now;
        lists.now = null;
        await click(one(".tk-sheet .tk-choice", "Plan"));
        await must(() => /does not say/.test(sheet()?.querySelector(".tk-warn")?.textContent ?? "") && !shown('.tk-sheet [aria-pressed="true"]').length && !/Accept edits/.test(row()), () => "the mode shown is " + row() + "; " + sheet()?.textContent);
        await picture("dark-page-mode-unknown");
        lists.now = now;
        api.talkMode = async () => "acceptEdits";
        await click(one(".tk-sheet .tk-choice", "Auto"));
        await must(() => /in "Accept edits" now, and not/.test(sheet()?.textContent ?? "") && /Accept edits/.test(row()), () => "after another mode than the chosen one: " + sheet()?.textContent);
        await shuts();
        const each: [string, string, string][] = [["/context", "Context and limits", "use"], ["/config", "Settings", "config"], ["/mcp", "MCP servers", "servers"], ["/plugin", "Plugins", "plugins"], ["/permissions", "What Claude may do", "rules"], ["/memory", "Memory files", "memory"], ["/skills", "Skills and commands", "skills"], ["/status", "This session", "status"], ["/color", "Colour of this session", "colour"], ["/effort", "How hard it thinks", "effort"], ["/help", "Help", "help"], ["/export", "Save this conversation", "export"]];
        for (const [line, name, file] of each) {
          await click(field());
          await hand("type " + line);
          await key(KEY.escape);
          await key(KEY.enter);
          await opens(name);
          await must(() => !/One moment/.test(sheet().textContent ?? ""), name + " stays empty");
          fits(name);
          await picture("dark-page-" + file);
          await wants("Light");
          await picture("light-page-" + file);
          await resize(SMALL);
          fits(name + ", small");
          await picture("light-page-" + file + "-small");
          await resize(LARGE);
          await wants("Dark");
          if (file === "config" && sheet().querySelectorAll(".tk-fixed").length !== 2) throw new Error("the rights can be changed here");
          await click(one(".tk-sheet-head [aria-label=Close]"));
          await must(() => !sheet(), name + " did not close");
        }
        // A new plugin asks first, and once more for a command that it wants to run.
        const asked: unknown[] = [];
        const plugin = api.talkPlugin;
        api.talkPlugin = async (_, c) => (asked.push(c), c.act === "install" && !c.accept ? { ok: false, says: "", asks: { command: "make-bees --into /srv/<b>bees</b>\nrm -r /srv/old", more: [["plugin", "bees@shop"]], mark: "ab" } } : { ok: true, says: "Successfully installed" });
        try {
          await click(field());
          await hand("type /plugin");
          await key(KEY.escape);
          await key(KEY.enter);
          await opens("Plugins");
          await must(() => shown(".tk-sheet .tk-set").length === 3, () => "the plugins are " + sheet().textContent);
          await click(one(".tk-sheet button", "Add a plugin"));
          await must(() => shown(".tk-sheet .tk-set").length === 2, () => "offered is " + sheet().textContent);
          await picture("dark-page-plugins-offered");
          await click(one(".tk-sheet button", "Install …"));
          await opens("Install bees?");
          if (asked.length || document.activeElement?.textContent !== "Back") throw new Error("one press installs it");
          await picture("dark-page-plugins-install");
          await click(one(".tk-sheet .btn", "Install"));
          await opens("bees runs a command");
          if (!/<b>bees<\/b>/.test(one(".tk-sheet pre").textContent ?? "")) throw new Error("the command is not shown as it is");
          await picture("dark-page-plugins-command");
          await click(one(".tk-sheet button", "Run it"));
          await must(() => /Successfully installed/.test(sheet()?.textContent ?? "") && !!shown(".tk-sheet .btn").find((b) => /Reload them now/.test(b.textContent ?? "")), () => "after it: " + sheet()?.textContent);
          if (JSON.stringify(asked) !== JSON.stringify([{ act: "install", id: "bees@shop", scope: "user" }, { act: "install", id: "bees@shop", scope: "user", accept: { command: "make-bees --into /srv/<b>bees</b>\nrm -r /srv/old", more: [["plugin", "bees@shop"]], mark: "ab" } }])) throw new Error("asked was " + JSON.stringify(asked));
          await click(one(".tk-sheet-head [aria-label=Close]"));
        } finally {
          api.talkPlugin = plugin;
        }
        // What runs beside it, at the side of a wide page and over a narrow one.
        const side = () => one(".tk-side");
        const work = [
          { id: "a1", what: "agent", name: "Looks for frost", at: Date.now() - 240000, runs: true, how: "", inside: false, reads: true, model: "claude-haiku", tokens: 12400, does: "Bash: Reads the thermometer of bed 3" },
          { id: "b1", what: "command", name: "Serves the map", command: "npm run dev -- --port 4000", at: Date.now() - 4000000, runs: true, how: "", inside: false, reads: true },
          { id: "m1", what: "watcher", name: "Watches the rain", command: "tail -f rain.log", at: Date.now() - 600000, runs: true, how: "", inside: false, reads: true },
          { id: "w1", what: "workflow", name: "two-looks", at: Date.now() - 60000, runs: false, how: "completed", inside: false, reads: true },
        ];
        lists.work = { can: true, items: work };
        const gives: Record<string, unknown> = {
          a1: { cut: false, rows: [{ id: "w1", kind: "notice", name: "lead", text: "Look for frost in the beds" }, { id: "w2", kind: "claude", text: "I look at **bed 3** first." }, { id: "w3", kind: "tool", name: "Bash", text: "cat beds/3.txt", tool: "t1" }] },
          b1: { cut: true, text: "ready on port 4000\nGET / 200\n<b>not bold</b>" }, m1: { cut: false, text: "rain at 10:00" }, w1: { cut: false, agents: [{ id: "x1", name: "first look" }, { id: "x2", name: "second look" }] },
        };
        const tasks: string[] = [];
        let gone = "";
        const realTask = api.talkTask;
        api.talkTask = async (_, id, act) => {
          if (act.act === "read") return gives[id];
          tasks.push(act.act + " " + id + ("text" in act ? " " + act.text : ""));
          if (act.act === "tell") return "told";
          if (id !== "b1") throw "Claude did not confirm that it was stopped.";
          lists.work = { can: true, items: work.map((w) => (w.id === id ? { ...w, runs: false, how: "stopped" } : w)) };
          return "stopped";
        };
        const still = () => sleep(800);
        // Whole lines, and a word on what is not there.
        const whole = (where: string) => {
          const foot = one(".tk-foot").getBoundingClientRect().bottom;
          const box = one(".tk-runs");
          const rows = shown(".tk-run");
          if (box.scrollHeight > box.clientHeight + 1 || rows.at(-1)!.getBoundingClientRect().bottom > foot + 1) throw new Error(`${where}: the list under the box is cut, ${box.clientHeight} of ${box.scrollHeight}`);
        };
        const both = async (file: string) => {
          fits(file);
          if (/^(runs|work-agent)$/.test(file)) whole(file);
          await picture("dark-page-" + file);
          await wants("Light");
          await picture("light-page-" + file);
          await resize(SMALL);
          fits(file + ", small");
          if (/^(runs|work-agent)$/.test(file)) whole(file + ", small");
          if (file === "changes") await must(() => one(".tk-changes .tk-side-in").clientHeight >= 200, () => "in a small window the changes have " + one(".tk-changes .tk-side-in").clientHeight + " pixels");
          await picture("light-page-" + file + "-small");
          await resize(LARGE);
          await wants("Dark");
          await still();
        };
        try {
          await click(field());
          await hand("type /tasks");
          await key(KEY.escape);
          await key(KEY.enter);
          await must(() => side().querySelectorAll(".tk-task").length === 4, () => "the panel says " + side().textContent);
          await must(() => /Claude will answer to this/.test(side().textContent ?? ""), "it does not say that Claude answers to it");
          await both("work");
          await click(one(".tk-side [aria-label^=\"Stop: Serves\"]"));
          await must(() => one(".tk-side .tk-warn").textContent === "Stopped: Serves the map" && !shown(".tk-side [aria-label^=\"Stop: Serves\"]").length, () => "after Stop it says " + side().textContent);
          await still();
          await click(one(".tk-side [aria-label^=\"Stop: Watches\"]"));
          await must(() => /^Watches the rain: .*did not confirm/.test(one(".tk-side .tk-warn").textContent ?? "") && shown(".tk-side [aria-label^=\"Stop: Watches\"]").length === 1, () => "what was not confirmed: " + side().textContent);
          await picture("dark-page-work-stopped");
          await still();
          await click(one(".tk-side [aria-label^=\"Open: Looks\"]"));
          await must(() => /bed 3/.test(side().textContent ?? "") && /From the session that leads it/.test(side().textContent ?? ""), () => "the agent says " + side().textContent);
          await click(one(".tk-side textarea"));
          await hand("type Look at bed 9");
          // A look in between draws around it.
          await sleep(3500);
          await must(() => (one(".tk-side textarea") as HTMLTextAreaElement).value === "Look at bed 9", "what was begun is gone");
          await both("work-agent");
          await click(one(".tk-side textarea"));
          await key(KEY.enter);
          await must(() => tasks.at(-1) === "tell a1 Look at bed 9" && !(one(".tk-side textarea") as HTMLTextAreaElement).value, () => "it told " + tasks.join(", "));
          await key(KEY.escape);
          await must(() => side().querySelectorAll(".tk-task").length === 4, "Escape did not go back to the list");
          await still();
          await click(one(".tk-side summary"));
          await still();
          await click(one(".tk-side [aria-label^=\"Open: Serves\"]"));
          await must(() => /<b>not bold<\/b>/.test(side().querySelector("pre")?.textContent ?? ""), () => "the output is " + side().textContent);
          await picture("dark-page-work-output");
          await key(KEY.escape);
          await key(KEY.escape);
          await must(() => !shown(".tk-side").length && document.activeElement === field(), "Escape did not close it");
          gone = tasks.join(", ");
          // The same in short under the box, by keyboard.
          const runs = () => shown(".tk-run").map((e) => e.textContent ?? "");
          lists.work = { can: true, items: [...work.slice(0, 3), { id: "w2", what: "workflow", name: "Looks at every bed", at: Date.now() - 3900000, runs: true, how: "", inside: false, reads: true, done: [2, 5] }] };
          await hand("type /tasks");
          await key(KEY.escape);
          await key(KEY.enter);
          await must(() => runs().length === 5, () => "under the box stand " + runs().join(" | "));
          await key(KEY.escape);
          if (!/^This conversation/.test(runs()[0]) || !/thermometer.*4 min · 12k tokens/.test(runs()[1]) || !/2 of 5 agents done · 1 h 5 min/.test(runs()[2])) throw new Error("under the box stand " + runs().join(" | "));
          await still();
          await key(KEY.down);
          await key(KEY.down);
          await must(() => document.activeElement === shown(".tk-run")[1], () => "arrow down leads to " + named(document.activeElement));
          await both("runs");
          shown(".tk-run")[1].focus();
          await key(KEY.enter);
          await must(() => /bed 3/.test(side().textContent ?? "") && shown('.tk-run[aria-current="true"]')[0]?.textContent?.startsWith("Looks for frost") === true, () => "Enter there opened " + side().textContent);
          await key(KEY.escape);
          await key(KEY.escape);
          await must(() => !shown(".tk-side").length && document.activeElement === field(), "Escape did not lead back to the box");
          // Shells and pages that it listens to are one line for each kind, behind the agent. It opens.
          const pages = Array.from({ length: 13 }, (_, i) => ({ id: "p" + i, what: "watcher", name: `live updates for artifact https://claude.ai/artifact/Bed${i}-00000000-0000-4000-8000-00000000000${i % 10}`, at: 0, runs: true, how: "", inside: false, reads: false }));
          const shells = Array.from({ length: 7 }, (_, i) => ({ id: "s" + i, what: "command", name: "Waits for bed " + i, at: Date.now() - i * 240000, runs: true, how: "", inside: false, reads: true }));
          lists.work = { can: true, items: [...shells, ...pages, work[2], work[0]] };
          const folded = () => runs().length === 5 && /^Looks for frost/.test(runs()[1]) && /^Watches the rain/.test(runs()[2]) && /^Commands7/.test(runs()[3]) && /^Live artifacts13/.test(runs()[4]);
          await must(folded, () => "with many of them there stand " + runs().join(" | "), 9000);
          await both("runs-folded");
          const fold = (name: string) => one(".tk-run-fold", name);
          await click(fold("Live artifacts"));
          await must(() => shown(".tk-run-all .tk-run").length > 3 && /^Bed0-/.test(shown(".tk-run-all .tk-run")[0].textContent ?? ""), () => "opened it shows " + runs().join(" | "));
          await click(fold("Live artifacts"));
          await must(folded, "it does not close");
          await click(fold("Commands"));
          await must(() => /^Waits for bed 0/.test(shown(".tk-run-all .tk-run")[0]?.textContent ?? ""), () => "opened it shows " + runs().join(" | "));
          await both("runs-unfolded");
          await click(fold("Commands"));
          await must(folded, "the commands do not close");
          await click(field());
          if (gone !== "stop b1, stop m1, tell a1 Look at bed 9") throw new Error("it did " + gone);
        } finally {
          api.talkTask = realTask;
        }
        // What was changed, beside the page: by line, with words of the person's own that only go into the box.
        const beds = { path: "beds/map.ts", how: "changed", plus: 2, minus: 1, parts: [{ old: 11, new: 11, lines: [" const beds = 9;", "-const wet = 1;", "+const wet = 2;", "+// <b>not bold</b> " + "and a long line that goes on ".repeat(6), " export { beds, wet };"] }] };
        const seeds = { path: "notes/seeds for the spring.md", how: "new", plus: 2, minus: 0, parts: [{ old: 0, new: 1, lines: ["+# Seeds", "+- peas"] }] };
        lists.diff = { git: true, root: "/garden", more: 3, files: [beds, { path: "old.txt", how: "deleted", plus: 0, minus: 1, parts: [{ old: 1, new: 0, lines: ["-gone"] }] }, { path: "photo.png", how: "changed", plus: 0, minus: 0, parts: [], why: "It is no text." }, seeds] };
        const lines = () => shown(".tk-line");
        const names = () => shown(".tk-file-name").map((e) => e.textContent ?? "");
        await click(field());
        await hand("type /diff");
        await key(KEY.escape);
        await key(KEY.enter);
        await must(() => names().length === 4 && lines().length === 8, () => "/diff shows " + side().textContent);
        if (!/3 more files are not named/.test(side().textContent ?? "") || !/It is no text/.test(side().textContent ?? "") || side().querySelector("b b, span b")) throw new Error("the changes say " + side().textContent);
        // The head of a file, then its lines.
        for (let i = 0; i < 4; i++) await key(KEY.j);
        await must(() => document.activeElement === lines()[2] && /^12\+const wet = 2;/.test(lines()[2].textContent ?? ""), () => "J leads to " + document.activeElement?.textContent);
        await key("8");
        await must(() => document.activeElement?.matches(".tk-note textarea") === true, () => "C leads to " + named(document.activeElement));
        await hand("type Why two");
        await must(() => !!shown(".tk-side-foot .btn").find((e) => e.textContent === "Put 1 comment in the box"), () => "the foot says " + side().textContent);
        await both("changes");
        shown(".tk-note textarea")[0].focus();
        await key(KEY.enter);
        await must(() => document.activeElement === lines()[2], () => "Enter leads to " + named(document.activeElement));
        await key("49");
        await must(() => lines().length === 3 && shown(".tk-file.is-looked").length === 1 && !!document.activeElement?.matches(".tk-file-name"), () => "after Space there are " + lines().length + " lines, the keyboard is in " + named(document.activeElement));
        // Another change in it since: it is no longer looked at, and the words stay although their line is gone.
        lists.diff = { git: true, root: "/garden", more: 0, files: [{ ...beds, parts: [{ old: 11, new: 11, lines: [" const beds = 9;", "+const wet = 3;"] }] }, seeds] };
        await click(one(".tk-side button", "Look again"));
        await must(() => names().length === 2 && !shown(".tk-file.is-looked").length && /not shown here.*beds\/map\.ts:12.*Why two/s.test(side().textContent ?? ""), () => "after another change: " + side().textContent);
        await click(one(".tk-side-foot .btn"));
        await must(() => !shown(".tk-side").length && document.activeElement === field(), () => "the keyboard is in " + named(document.activeElement));
        if (field().value !== "A comment on a change:\n\nbeds/map.ts:12\n> const wet = 2;\nWhy two") throw new Error("the box has " + JSON.stringify(field().value));
        await wipe();
        // Work and Changes share one side.
        await click(one(".tk-head button", "Changes"));
        await must(() => names().length === 2, "the button did not open the changes");
        await click(one(".tk-head button", "Work"));
        await must(() => shown(".tk-side").length === 1 && !shown(".tk-changes").length, "both stand at the side");
        await click(one(".tk-head button", "Changes"));
        lists.diff = { git: false };
        await click(one(".tk-side button", "Look again"));
        await must(() => /no git project/.test(side().textContent ?? ""), () => "without git it says " + side().textContent);
        await click(one(".tk-from button", "Session"));
        await must(() => /Claude('s own edits| has edited no file)/.test(side().textContent ?? ""), () => "the session's changes say " + side().textContent);
        await key(KEY.escape);
        await must(() => !shown(".tk-side").length, "Escape did not close the changes");
        // What a press there says to Claude, word for word. Nothing of it arrives anywhere.
        const said3: string[] = [];
        const send = api.talkSend;
        const copy = api.clipboardWrite;
        api.talkSend = async (_, m) => (said3.push(m.text + " " + m.run), "sent");
        let copied = "";
        api.clipboardWrite = async (t) => void (copied = t);
        try {
          const goes = (line: string) => must(() => said3.join() === line, () => "it said " + JSON.stringify(said3) + " and not " + line);
          // A reply goes with what it is about, and says that this is from before.
          const reply = [...shown(".tk-text").pop()!.querySelectorAll<HTMLElement>(".say-under button")].find((b) => b.textContent === "Reply")!;
          reply.scrollIntoView({ block: "center" });
          await click(reply);
          await hand("type Two more beds");
          await key(KEY.enter);
          await must(() => /^\[Reply to what you wrote[^\n]*Quoted from before, not new:\]\n(>.*\n)+\nTwo more beds undefined$/.test(said3.join()), () => "the reply said " + JSON.stringify(said3));
          await must(() => !shown(".tk-box .say-quote").length, "the quote stays after it went");
          const from = async (line: string, name: string) => {
            said3.length = 0;
            await click(field());
            await hand("type " + line);
            await key(KEY.escape);
            await key(KEY.enter);
            await opens(name);
            await must(() => !/One moment/.test(sheet().textContent ?? ""), name + " stays empty");
          };
          await from("/model", "Model");
          await click(one(".tk-sheet .tk-choice", "Haiku"));
          await goes("/model haiku false");
          await from("/effort", "How hard it thinks");
          await click(one(".tk-sheet .tk-choice", "low"));
          await goes("/effort low false");
          await from("/fast", "Fast mode");
          await click(one(".tk-sheet .btn", "On"));
          await goes("/fast on false");
          await from("/mcp", "MCP servers");
          await click(one(".tk-sheet .tk-quiet", "Switch off"));
          await goes("/mcp disable maps false");
          await from("/config", "Settings");
          await click(one('.tk-sheet input[type="checkbox"]'));
          await goes("/config verbose=false false");
          // Claude's list still says what it said before, and so does the page.
          await must(() => /did not change/.test(sheet()?.querySelector(".tk-warn")?.textContent ?? "") && (one('.tk-sheet input[type="checkbox"]') as HTMLInputElement).checked, () => "after it: " + sheet()?.textContent);
          await from("/context", "Context and limits");
          await click(one(".tk-sheet .btn", "Summarise"));
          await goes("/compact false");
          await from("/export", "Save this conversation");
          await click(one(".tk-sheet .btn", "Copy all"));
          await must(() => /^## You\n\nHow many rows/.test(copied) && /Done: And one for the wall/.test(copied), () => "copied was " + gist(copied));
          await shuts();
          await click(field());
          await hand("type /copy");
          await key(KEY.escape);
          await key(KEY.enter);
          await must(() => copied === "Done: And one for the wall", () => "/copy took " + gist(copied));
          // It works, has something it has not read, and is told to read it at once.
          works = true;
          api.talkSend = async () => "handed";
          let nows = 0;
          const goNow = api.talkNow;
          api.talkNow = async () => (nows++, "sent");
          try {
            await must(() => /Working/.test(one(".tk-state").textContent ?? ""), "it does not work");
            await click(field());
            await hand("type Use the green one");
            await key(KEY.enter);
            await must(() => /Use the green one/.test(shown(".tk-next")[0]?.textContent ?? ""), () => "what Claude reads next is not there; " + one(".tk-box").textContent);
            await picture("dark-page-next");
            await click(one(".tk-next button", "Read it now"));
            await must(() => nows === 1, "the button said nothing");
          } finally {
            api.talkNow = goNow;
            works = false;
          }
          await must(() => !shown(".tk-next").length && /Ready/.test(one(".tk-state").textContent ?? ""), "it still waits");
          // Words of a persona that Claude refused stand in its own box. One button takes them away.
          const theirNote = () => shown(".tk-note-line").map((e) => e.textContent).join(" ");
          const goEmpty = api.talkEmpty;
          let emptied = 0;
          api.talkEmpty = async () => (emptied++, (theirs = undefined), "emptied");
          theirs = "Tilda";
          try {
            await must(() => /are from Tilda, not yours/.test(theirNote()), () => "the page does not say whose words stand there: " + theirNote(), 8000);
            await picture("dark-page-theirs");
            await wants("Light");
            await picture("light-page-theirs");
            await wants("Dark");
            await click(one(".tk-note-line button", "Empty the box"));
            await must(() => emptied === 1 && !/Tilda/.test(theirNote()), () => "they are still there: " + theirNote());
          } finally {
            theirs = undefined;
            api.talkEmpty = goEmpty;
          }
        } finally {
          api.talkSend = send;
          api.clipboardWrite = copy;
        }
        await click(field());
        await key(KEY.up);
        await must(() => field().value === "How many rows are in the table?", () => "Up gave " + JSON.stringify(field().value));
        await key(KEY.down);
        await must(() => !field().value, "Down did not lead back");
        await key("15", "control");
        await opens("Said before");
        await hand("type wall");
        await must(() => sheet().querySelectorAll(".tk-line-button").length === 1, () => "it found " + sheet().textContent);
        await picture("dark-page-history");
        await key(KEY.enter);
        await must(() => /for the wall$/.test(field().value) && document.activeElement === field(), "it was not taken into the box");
        await wipe();

        // A question beside the talk, also while Claude works: its words come back as the page shows Claude's, and stay
        // here when the sheet is closed. Nothing of it goes to the session.
        const beside = api.talkBeside;
        const told: string[] = [];
        let ready = false;
        api.talkBeside = async (_, id, question) => {
          if (question !== undefined) return void told.push(id + " " + question);
          await sleep(100);
          return !ready ? null : told.findIndex((t) => t.startsWith(id)) === 0 ? { text: "The table has **two** rows:\n\n1. the header\n2. the total" } : { why: "Claude could not be reached, or did not take the question." };
        };
        try {
          const before = claude.screenText();
          await hand("type /btw how many rows are it?");
          await key(KEY.enter);
          await opens("A question beside the talk");
          await must(() => told.length === 1 && told[0].endsWith(" how many rows are it?") && /Claude thinks about it/.test(sheet().textContent ?? ""), () => "it asked " + told.join() + "; " + sheet().textContent);
          if (!/does not know the questions that you asked here before/.test(sheet().textContent ?? "")) throw new Error("it does not say what the copy knows");
          if (field().value) throw new Error("the question still stands in the box");
          ready = true;
          await must(() => sheet().querySelector(".tk-beside strong")?.textContent === "two", () => "the answer is " + sheet().textContent);
          await hand("type and the last?");
          await key(KEY.enter);
          await must(() => /could not be reached/.test(sheet().textContent ?? "") && sheet().querySelectorAll(".tk-beside section").length === 2, () => "without an answer it says " + sheet().textContent);
          await picture("dark-page-beside");
          await wants("Light");
          await picture("light-page-beside");
          await wants("Dark");
          await resize(SMALL);
          await picture("dark-page-beside-small");
          await resize(LARGE);
          await shuts();
          await hand("type /btw");
          await key(KEY.escape);
          await key(KEY.enter);
          await opens("A question beside the talk");
          if (sheet().querySelectorAll(".tk-beside section").length !== 2 || told.length !== 2) throw new Error("the answers are gone, or it asked again");
          await shuts();
          if (claude.screenText() !== before) throw new Error("something of it went to the terminal: " + gist(claude.screenText()));
        } finally {
          api.talkBeside = beside;
        }

        // Back to an earlier message: every file by its name before a yes, what was done after it, and an undo.
        const back = api.talkBack;
        const acts: string[] = [];
        const many = Array.from({ length: 40 }, (_, i) => ({ path: `/garden/beds/bed ${i + 1}.txt`, how: i === 0 ? "deleted" : i === 1 ? "back" : "changed" }));
        let late = true;
        let kept = false;
        let talkToo = false;
        let over: string[] = [];
        let again = false;
        const look = api.talkLook;
        api.talkLook = async (tab, had) => {
          const s = await look(tab, had);
          if (!("facts" in s)) return s;
          if (again) {
            const all = await api.talkOpen(tab);
            again = false;
            return { ...all, facts: s.facts, anew: true };
          }
          return { ...s, gone: over.splice(0) };
        };
        api.talkBack = async (_, act) => {
          acts.push(act.do + ("mark" in act ? " " + act.mark + " " + act.talk : ""));
          await sleep(50);
          if (act.do === "last") return kept ? { undo: "a".repeat(24), at: Date.now(), files: many.slice(0, 39).map((f) => f.path) } : null;
          if (act.do === "look") return { files: many, inserted: 61, deleted: 12, mark: "m1" };
          if (act.do === "undo") return { done: many.slice(0, 39), left: [], undo: null, why: null };
          if (talkToo && act.do === "go") {
            const ids = shown(".tk-col > [data-id]").map((e) => e.dataset.id!);
            over = ids.slice(ids.indexOf(act.to));
            return { done: many.slice(0, 39), left: [], undo: "b".repeat(24), why: null, talk: true };
          }
          if (late) return (late = false), { other: { files: many, inserted: 62, deleted: 12, mark: "m2" } };
          kept = true;
          return { done: many.slice(0, 39), left: [{ path: many[39].path, why: "Claude Code left it as it was." }], undo: "a".repeat(24), why: null };
        };
        const BACK = "Go back to an earlier message";
        const says = (what: RegExp) => must(() => what.test(sheet()?.textContent ?? ""), () => "it does not say " + what + ": " + gist(sheet()?.textContent ?? "nothing"));
        try {
          await hand("type /rewind");
          await key(KEY.escape);
          await key(KEY.enter);
          await opens(BACK);
          await must(() => shown(".tk-back .tk-line-button").length > 1, "no message can be chosen");
          await picture("dark-page-back-list");
          await click(shown(".tk-back .tk-line-button")[0]);
          await says(/40 files would change/);
          if (shown(".tk-back-files li").length !== 40 || !/bed 40\.txt/.test(sheet().textContent ?? "")) throw new Error("not every file is named");
          await must(() => document.activeElement?.textContent === "Cancel", () => "the keyboard is in " + named(document.activeElement));
          const [least, room] = [one(".tk-sheet button", "Cancel").getBoundingClientRect(), one(".tk-sheet-in").getBoundingClientRect()];
          if (least.bottom > room.bottom + 1) throw new Error("the buttons of going back are out of sight");
          await picture("dark-page-back");
          await wants("Light");
          await picture("light-page-back");
          await wants("Dark");
          await resize(SMALL);
          await picture("dark-page-back-small");
          fits("going back, small");
          await resize(LARGE);
          await click(one(".tk-sheet button", "Files and talk"));
          await says(/Something has changed since you looked, so nothing was done/);
          await click(one(".tk-sheet button", "Files and talk"));
          await says(/Changed: 39 files[^]*Not changed: 1 file[^]*bed 40[^]*The talk stays as it is/);
          await picture("dark-page-back-done");
          await click(one(".tk-sheet button", "Done"));
          await must(() => !sheet(), "it does not close");
          await hand("type /undo");
          await key(KEY.escape);
          await key(KEY.enter);
          await says(/You went back at/);
          await click(one(".tk-sheet button", "Undo it"));
          await says(/It is undone[^]*Changed: 39 files/);
          if (acts.join() !== "last,look,go m1 true,go m2 true,last,undo") throw new Error("it asked for " + acts.join());
          await shuts();
          // The talk goes back too: the old messages leave at once, and in their place stands what was done.
          talkToo = true;
          const ends = () => shown(".tk-ends")[0]?.textContent ?? "";
          await hand("type /rewind");
          await key(KEY.escape);
          await key(KEY.enter);
          await opens(BACK);
          await must(() => shown(".tk-back .tk-line-button").length > 1, "no message can be chosen the second time");
          await click(shown(".tk-back .tk-line-button")[0]);
          await says(/40 files would change/);
          await click(one(".tk-sheet button", "Files and talk"));
          await must(() => /And one for the wall[^]*Changed: 39 files[^]*The talk ends here now[^]*stays in the session's file/.test(ends()) && !sheet(), () => "where the talk ends stands " + gist(ends()));
          await must(() => !/Done: And one for the wall/.test(page().innerText) && /Done: Print two copies/.test(page().innerText), "the old messages are still there");
          await must(() => field().value === "And one for the wall", () => "the box holds " + field().value);
          await picture("dark-page-back-ends");
          await wants("Light");
          await picture("light-page-back-ends");
          await wants("Dark");
          await resize(SMALL);
          await picture("dark-page-back-ends-small");
          fits("where the talk ends, small");
          await resize(LARGE);
          await click(one(".tk-ends button", "Undo"));
          await says(/It is undone[^]*Changed: 39 files/);
          if (!/The files are again as they were/.test(ends()) || shown(".tk-ends button").length) throw new Error("after the undo it says " + gist(ends()));
          await click(one(".tk-sheet button", "Done"));
          field().value = "";
          field().dispatchEvent(new Event("input", { bubbles: true }));
          // Something else is there: the card belongs to what was.
          again = true;
          await must(() => !shown(".tk-ends").length && /Done: And one for the wall/.test(page().innerText), "the whole talk did not come again");
        } finally {
          api.talkBack = back;
          api.talkLook = look;
        }
      } finally {
        api.talkList = real.list;
        api.talkLook = real.look;
        api.talkMode = real.mode;
      }

      // A question that a card can answer. The answer goes back over the hook.
      const ask = env.pictures + "/page-ask.json";
      const was = env.pictures + "/page-before.jsonl";
      await api.fsWriteText("local", was, '{"permissionMode":"default"}\n');
      await api.fsWriteText("local", ask, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000008", cwd: env.cwd, permission_mode: "default", transcript_path: was, hook_event_name: "PermissionRequest", tool_name: "Bash", tool_input: { command: "npm run draw -- --legend", description: "Draw it" }, permission_suggestions: [] }));
      tells("/asks " + app + " " + ask);
      const card = () => shown(".tk-card")[0];
      await must(() => !!card() && !!page(), () => "no card on the page; the line says " + JSON.stringify(why()), 10000);
      const yes = () => one(".tk-card .btn-primary", "Allow once");
      if (!yes().classList.contains("is-moving")) throw new Error("Allow once counts at once");
      await picture("dark-page-card");
      await wants("Light");
      await picture("light-page-card");
      await wants("Dark");
      await sleep(CAREFUL_MS + 200);
      if (!page()) throw new Error("the terminal came up although there is a card");
      await click(yes());
      await must(() => claude.screenText().replace(/\n/g, "").includes('SAID:{"hookSpecificOutput"') && !card(), () => "the answer did not arrive; screen: " + gist(claude.screenText()), 15000);

      // The form of a tool server: filled in here, checked, and sent as it is. Without a page Claude's own form would come.
      const formed = (more: object) => api.fsWriteText("local", ask, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000008", cwd: env.cwd, hook_event_name: "Elicitation", mcp_server_name: "garden", ...more }));
      const heard = () => claude.screenText().replace(/\n/g, "");
      await formed({ mode: "form", message: "Which bed shall I plant?\nIt takes a **minute**.", requested_schema: { type: "object", properties: {
        zone: { type: "string", title: "Zone", description: "Where the bed lies", oneOf: [{ const: "n", title: "North" }, { const: "s", title: "South" }] },
        bed: { type: "string", title: "Bed", minLength: 2 },
        rows: { type: "integer", title: "Rows", minimum: 1, maximum: 9, default: 3 },
        wet: { type: "boolean", title: "Wet soil" },
        tools: { type: "array", title: "Tools", items: { type: "string", enum: ["rake", "hoe", "fork"] } },
      }, required: ["zone", "bed"] } });
      tells("/asks " + app + " " + ask);
      await must(() => !!card() && !!page() && !!shown(".tk-form").length, () => "no form on the page; the line says " + JSON.stringify(why()), 10000);
      if (!/garden asks you/.test(card().textContent ?? "") || !/\*\*minute\*\*/.test(card().textContent ?? "")) throw new Error("the form is not there word for word: " + gist(card().textContent ?? ""));
      const rowOf = (name: string) => [...card().querySelectorAll<HTMLElement>(".tk-form-row")].find((r) => r.textContent!.startsWith(name))!;
      const entry = (name: string) => rowOf(name).querySelector("input")!;
      if (entry("Rows").value || card().querySelector('[aria-pressed="true"]')) throw new Error("something was filled in by itself");
      const near = (el: HTMLElement) => {
        const [r, all] = [el.getBoundingClientRect(), el.closest(".tk-cards, .tk-sheet-in")!.getBoundingClientRect()];
        return r.top >= all.top && r.bottom <= all.bottom + 1;
      };
      for (const b of ["Send", "Decline", "Cancel"]) if (!near(one(".tk-card .btn", b))) throw new Error(b + " of the form is out of sight");
      await picture("dark-page-form");
      await wants("Light");
      await picture("light-page-form");
      await wants("Dark");
      await sleep(CAREFUL_MS + 200);
      // They stand still while the form is scrolled, so a click right after it counts.
      const sendTop = () => one(".tk-card .btn-primary", "Send").getBoundingClientRect().top;
      const [stood, cards] = [sendTop(), one(".tk-cards")];
      cards.scrollTop = cards.scrollHeight;
      await sleep(60);
      if (Math.abs(sendTop() - stood) >= 1) throw new Error("Send moves by " + (sendTop() - stood) + " while the form is scrolled");
      await click(one(".tk-card .btn-primary", "Send"));
      await must(() => /Zone: this is needed/.test(card().textContent ?? ""), "it does not say what is missing");
      await click([...rowOf("Zone").querySelectorAll("button")].find((b) => b.textContent === "North")!);
      await click(entry("Bed"));
      await hand("type x");
      await click(one(".tk-card .btn-primary", "Send"));
      await must(() => /Bed: at least 2 letters/.test(card().textContent ?? ""), () => "a wrong value went, or nobody says so: " + gist(card()?.textContent ?? ""));
      await click(entry("Bed"));
      await hand("type yz");
      await click(one(".tk-form-own button", "Use it"));
      if (entry("Rows").value !== "3") throw new Error("the suggestion was not taken");
      await resize(SMALL);
      await sleep(200);
      await picture("dark-page-form-small");
      await resize(LARGE);
      // The person goes to the terminal, so Claude's own form comes: the hook ends without a word.
      await key(KEY.j, "command");
      await must(() => !page(), "the terminal did not come");
      await must(() => /SAID:\s*(?!\{)/.test(heard().split("/asks ").pop() ?? ""), () => "the form was held for the terminal: " + gist(claude.screenText()), 10000);
      await key(KEY.j, "command");
      await comes("after the form");
      tells("/asks " + app + " " + ask);
      await must(() => !!card() && !!shown(".tk-form").length, "no form the second time", 10000);
      await sleep(CAREFUL_MS + 200);
      await click([...rowOf("Zone").querySelectorAll("button")].find((b) => b.textContent === "South")!);
      await click(entry("Bed"));
      await hand("type the long one");
      await click(one(".tk-card .btn-primary", "Send"));
      await must(() => !card() && heard().includes('"content":{"bed":"the long one","zone":"s"}'), () => "the form did not arrive; screen: " + gist(claude.screenText()), 15000);

      // An address: all of it, opened only by the person's click.
      await formed({ mode: "url", message: "Sign in at the garden.", url: "https://garden.example/sign-in?for=the-beds-behind-the-house&and=" + "x".repeat(120), elicitation_id: "e1" });
      tells("/asks " + app + " " + ask);
      await must(() => !!card() && !!shown(".tk-form-url").length, "no card for the address", 10000);
      await picture("dark-page-form-address");
      await sleep(CAREFUL_MS + 200);
      await click(one(".tk-card .btn", "Decline"));
      await must(() => !card() && heard().includes('"action":"decline"'), () => "the no did not arrive; screen: " + gist(claude.screenText()), 15000);

      // A plan stands there word for word, with what a page made of it would swallow.
      await api.fsWriteText("local", ask, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000008", cwd: env.cwd, permission_mode: "plan", transcript_path: was, hook_event_name: "PermissionRequest", tool_name: "ExitPlanMode", tool_input: { plan: "# The legend\n\n" + Array.from({ length: 24 }, (_, i) => i + 1 + ". Draw row " + (i + 1)).join("\n") + "\n\n[x]: https://example.test 'swallowed words'\n<!-- unseen words -->" }, permission_suggestions: [] }));
      tells("/asks " + app + " " + ask);
      await must(() => !!card(), "no card for the plan", 10000);
      if (!/swallowed words/.test(card().textContent ?? "") || !/unseen words/.test(card().textContent ?? "")) throw new Error("the plan is not there word for word");
      await must(() => /more lines? below/.test(one(".tk-more").textContent ?? ""), "nothing says that the plan goes on");
      const inSight = (size: string) => {
        const ends = (e: HTMLElement) => e.getBoundingClientRect().bottom;
        const out = ends(one(".tk-box")) > ends(page()) + 1 ? one(".tk-box") : [...page().querySelectorAll<HTMLElement>(".tk-card .btn")].find((e) => ends(e) > ends(one(".tk-cards")) + 1);
        return out ? "in the " + size + " window the plan pushes out of sight: " + named(out) + "; " + cardsAt() : "";
      };
      const sees = async (size: string) => {
        const [first] = [inSight(size), await sleep(500)];
        if (first) throw new Error(first + " ;; half a second later: " + (inSight(size) || "in sight, " + cardsAt()));
      };
      await sees("large");
      await picture("dark-page-plan");
      await resize(SMALL);
      await sees("small");
      await picture("dark-page-plan-small");
      await resize(LARGE);
      await sleep(CAREFUL_MS + 200);
      await click(one(".tk-card .btn", "Start, ask me before edits"));
      await must(() => !card(), "the plan was not answered", 15000);

      // Another session's step sees that there is a page, and nothing of what is in it.
      hd.ctx.openShell("local", env.cwd);
      await must(() => hd.shell!.screenText().trim().length > 0, "the shell printed nothing", 10000);
      hd.shell!.sendText(appSays(app!, '[{"do":"look"}]', "steps-$((40+2))"));
      await must(() => hd.shell!.screenText().includes("steps-42"), "the steps did not end", 20000);
      if (/two rows|It is printed|Open all steps/.test(hd.shell!.screenText())) throw new Error("another session can read the page: " + gist(hd.shell!.screenText(), 20));
      hd.shell!.closeAll();
      if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();
      await click(one(".lay-claude .term-tab", "Count the rows"));

      // A dialog that no card can answer: the terminal by itself, and the keyboard only for who asks for it.
      await comes("before the dialog");
      tells("/runs waiting dialog open");
      await goesAway("with a dialog open");
      await must(() => /cannot show/.test(why()), () => "the line says " + JSON.stringify(why()));
      if (Math.abs(size() - wide) > 1) throw new Error("the terminal changed its size: " + wide + ", now " + size());
      await noKeyboard();
      await hand("type lost");
      await sleep(200);
      if (claude.screenText().includes("lost")) throw new Error("what was typed for the page arrived in the terminal");
      await picture("dark-page-gives-way");
      await key(KEY.j, "command");
      await keyboardIn(".lay-claude", "after the key");
      tells("/runs idle");
      await comes("when the dialog is over");

      // Ended, its tab closed, and opened again from its row.
      await ends();
      await asPage(one(".ses-row", "Count the rows"), "dark-page-row-menu");
      // Another tab was in front until now, and that one is ready too.
      await must(() => inFront().includes(name) && claude.screenText().includes("FAKE CLAUDE ready"), () => "the row opened nothing; in front is " + inFront(), 10000);
      tells("/runs idle");
      await comes("for one that had ended");
      // Its conversation was there before Claude was, behind the terminal. The page opens at the end all the same.
      const last = () => shown(".tk-said").filter((e) => /And one for the wall/.test(e.textContent ?? "")).pop();
      const from = () => (last()?.getBoundingClientRect().top ?? NaN) - one(".tk-page").getBoundingClientRect().top;
      await must(() => from() > -40 && from() < one(".tk-page").clientHeight, () => "its last message stands " + Math.round(from()) + " points from the top of " + all(".tk-block").length + " blocks, scrolled to " + one(".tk-page").scrollTop + " of " + one(".tk-page").scrollHeight);
      await picture("dark-page-opened-again");
      return "read, found, answered, given way and come back";
    } catch (e) {
      // What comes below can fail for the same reason, and would be all that is told.
      await api.log("error", "smoke: a session as a page: " + (e instanceof Error ? e.message : String(e)));
      await picture("dark-page-failed").catch(() => {});
      throw e;
    } finally {
      tells("/runs gone");
      if (shown(".lay-shell").length) one(".lay-top [title^='Toggle shell']").click();
      if (hd.ctx.theme() !== "dark") await wants("Dark");
      await wants("Sessions as pages");
      await must(() => dialogTitle() === "Sessions as pages", "the setting did not open again");
      await click(one(".ses-modal .ses-primary", "Switch off"));
      await noDialog();
      await must(() => !all(".tk").length, "switched off, the page stayed");
    }
  });

  /** With pages switched on, in a session that is in sight without scrolling. */
  const paged = async (work: (name: string, real: { show: typeof api.askShow; list: typeof api.talkList; stop: typeof api.talkStop }) => Promise<string>): Promise<string> => {
    if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
    const tells = (line: string) => claude.sendText(line + "\r");
    const name = "Name the beds";
    await wants("Sessions as pages");
    await must(() => dialogTitle() === "Sessions as pages", "the menu did not open the setting");
    await click(one(".ses-modal .ses-primary", "Switch on"));
    await noDialog();
    const real = { show: api.askShow, list: api.talkList, stop: api.talkStop };
    try {
      if (shown(".lay-claude .term-tab").some((e) => (e.textContent ?? "").includes(name))) await click(one(".lay-claude .term-tab", name));
      else await open(name);
      tells("/runs idle");
      await must(() => shown(".tk").length > 0, "no page", 9000);
      return await work(name, real);
    } finally {
      Object.assign(api, { askShow: real.show, talkList: real.list, talkStop: real.stop });
      await emit("tether://asks");
      tells("/runs gone");
      await wants("Sessions as pages");
      await must(() => dialogTitle() === "Sessions as pages", "the setting did not open again");
      await click(one(".ses-modal .ses-primary", "Switch off"));
      await noDialog();
    }
  };

  const answers: Parameters<typeof paged>[0] = async (name, real) => {
    // What the person says no, chooses or types here arrives as that, and nothing they wrote goes away.
    const app = await api.appEnv("TETHER_SMOKE_APP");
    const page = () => shown(".tk")[0];
    const card = () => shown(".tk-card")[0];
    const tells = (line: string) => claude.sendText(line + "\r");
    const heard = () => claude.screenText().replace(/\n/g, "");
    const file = env.pictures + "/answers.json";
    const was = env.pictures + "/answers-before.jsonl";
    await api.fsWriteText("local", was, '{"permissionMode":"default"}\n');
    const calm = () => sleep(CAREFUL_MS + 200);
    const asks = async (tool: string, input: object, offers: object[] = []) => {
      await api.fsWriteText("local", file, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000007", cwd: env.cwd, permission_mode: "default", transcript_path: was, hook_event_name: "PermissionRequest", tool_name: tool, tool_input: input, permission_suggestions: offers }));
      tells("/asks " + app + " " + file);
      await must(() => !!card() && !!page(), () => "no card on the page for " + tool + "; the last lines: " + gist(claude.screenText().trim().split("\n").slice(-8).join("\n"), 8), 10000);
      await calm();
    };
    const arrives = (what: string) => must(() => !card() && heard().includes(what), () => what + " did not arrive; " + cardsAt() + "; the line says " + JSON.stringify(shown(".tk-note-line").map((e) => e.textContent)) + "; what came: " + JSON.stringify((heard().split("/asks ").pop() ?? "").slice(0, 700)), 15000);
    const ask = (question: string, multiSelect: boolean, ...labels: string[]) => ({ question, header: "", multiSelect, options: labels.map((label) => ({ label, description: "" })) });

    // No, with the reason. Never a yes.
    await asks("Bash", { command: "npm run dig -- --deep", description: "Dig" });
    await click(one(".tk-card .tk-own input"));
    await hand("type not before spring");
    await click(one(".tk-card .tk-own .btn", "No"));
    await arrives('"message":"not before spring"');
    if (!heard().includes('"behavior":"deny"') || heard().includes('"behavior":"allow"')) throw new Error("the no arrived as something else: " + gist(claude.screenText()));

    // From now on, with what that means.
    await asks("Bash", { command: "npm run dig -- --flat", description: "Dig" }, [{ type: "addRules", rules: [{ toolName: "Bash", ruleContent: "npm run dig *" }], behavior: "allow", destination: "localSettings" }]);
    const always = one(".tk-card .tk-choice", "always allow");
    if (!/npm run dig \*/.test(always.textContent ?? "")) throw new Error("it does not say what it allows: " + always.textContent);
    await click(always);
    await arrives('"addRules"');

    // One question: a number chooses, and own words go as they are.
    await asks("AskUserQuestion", { questions: [ask("Where does the heap go?", false, "By the shed", "By the wall")] });
    one(".tk-card .tk-choice").focus();
    await hand("type 2");
    await arrives('"By the wall"');
    await asks("AskUserQuestion", { questions: [ask("When is it turned?", false, "In March", "In May")] });
    await click(one(".tk-card .tk-question input"));
    // Word for word: nothing is corrected, and no quote or dash becomes another one.
    await hand('type after teh "rain" -- yes');
    await key(KEY.enter);
    await arrives('"after teh \\"rain\\" -- yes"');

    // A half-filled card, while another question comes and goes, and while another tab is in front.
    await asks("AskUserQuestion", { questions: [ask("Which tools?", true, "Fork", "Spade", "Rake"), ask("Who helps?", false, "Nobody", "A friend")] });
    const words = () => shown(".tk-card .tk-question input")[1] as HTMLInputElement;
    const pressed = () => shown(".tk-card .tk-choice[aria-pressed=true]").map((e) => e.querySelector("span")!.textContent).join();
    await click(one(".tk-card .tk-choice", "Rake"));
    await click(one(".tk-card .tk-choice", "Fork"));
    await click(words());
    await hand("type the neigh");
    const stays = (when: string) => {
      if (words()?.value !== "the neigh" || pressed() !== "Fork,Rake") throw new Error(when + " the card has " + JSON.stringify([words()?.value, pressed()]));
    };
    const number = () => shown(".tk-card .tk-of")[0]?.textContent ?? "";
    const mine = (await real.show()).find((a) => a.sent === null && a.tool === "AskUserQuestion")!;
    api.askShow = async () => [{ ...mine, id: mine.id + 1000000, tool: "Bash", input: { command: "ls" } }, ...(await real.show())];
    await emit("tether://asks");
    await must(() => shown(".tk-card").length === 2 && shown(".tk-card .tk-of").length === 2, () => "the second question did not come: " + shown(".tk-card").length + " cards");
    stays("with a second question");
    if (document.activeElement !== words()) throw new Error("the keyboard left the field for " + named(document.activeElement));
    api.askShow = real.show;
    await emit("tether://asks");
    await must(() => shown(".tk-card").length === 1 && !number(), () => "the second question stayed, or its count: " + number());
    stays("without it again");
    await click(one(".lay-claude .term-tab:not(.term-tab-active)"));
    await must(() => !inFront().includes(name), "no other tab came to the front");
    await click(one(".lay-claude .term-tab", name));
    await must(() => !!card(), "the card did not come back", 9000);
    stays("after another tab");
    await calm();
    await click(words());
    // WebKit puts a sign that nobody sees into the field for this key.
    await hand("hold " + KEY.end + " 1");
    await hand("type bour");
    await click(one(".tk-card .tk-acts .btn-primary", "Send"));
    await arrives('"the neighbour"');
    if (!/"Fork, ?Rake"/.test(heard())) throw new Error("the choices did not arrive: " + gist(claude.screenText()));

    return "no, always, a number, own words and a half-filled card";
  };

  await check("answers on the page", async () => {
    return paged(answers);
  });

  await check("drafts on the page", () => paged(async (name, real) => {
    // Nothing the person wrote goes away, and nothing goes by itself.
    const page = () => shown(".tk")[0];
    let step = "at first";
    const field = () => {
      const el = shown(".tk-write")[0] as HTMLTextAreaElement | undefined;
      if (!el) throw new Error(step + " the page has no box: " + JSON.stringify([inFront(), all(".tk-write").length, page()?.innerText.slice(-300)]));
      return el;
    };
    /** The page stands there a moment before its box does. */
    const holds = () => (shown(".tk-write")[0] as HTMLTextAreaElement | undefined)?.value;
    await must(() => holds() !== undefined, () => String(field()), 9000);
    const tells = (line: string) => claude.sendText(line + "\r");
    const heard = () => claude.screenText().replace(/\n/g, "");
    // The draft: another tab, the list of what was said before, and Up while that is fetched.
    await click(field());
    await hand("type half a line");
    await click(one(".lay-claude .term-tab:not(.term-tab-active)"));
    await must(() => !inFront().includes(name), "no other tab came to the front");
    await click(one(".lay-claude .term-tab", name));
    await must(() => holds() === "half a line", () => "after another tab the box has " + JSON.stringify(holds()), 9000);
    step = "after another tab";
    let slow = 0;
    api.talkList = async (tab, what) => {
      if (!what.startsWith("history")) return real.list(tab, what);
      await sleep(slow);
      return [{ text: "Said long ago", at: Date.now() - 86400000, folder: env.cwd }];
    };
    field().dispatchEvent(new KeyboardEvent("keydown", { key: "r", ctrlKey: true, bubbles: true, cancelable: true }));
    step = "with the list";
    const find = () => one(".tk-own input") as HTMLInputElement;
    await must(() => shown(".tk-own input").length > 0, "Ctrl+R opened no list");
    find().value = "long";
    find().dispatchEvent(new Event("input"));
    await must(() => shown(".tk-line-button").some((e) => /Said long ago/.test(e.textContent ?? "")), "the list does not have it");
    await click(one(".tk-line-button", "Said long ago"));
    await must(() => holds() === "Said long ago", () => "the box has " + JSON.stringify(holds()));
    await must(() => shown(".tk-chip").some((e) => /Put aside/.test(e.textContent ?? "")), "the draft went without a word");
    step = "after the list";
    const empty = () => {
      field().value = "";
      field().dispatchEvent(new Event("input"));
    };
    empty();
    await click(one(".tk-chip button", "Bring back"));
    await must(() => holds() === "half a line", () => "the draft came back as " + JSON.stringify(holds()));
    empty();
    slow = 1500;
    step = "with Up";
    await click(field());
    await key(KEY.up);
    await hand('type teh "words" -- meanwhile');
    await sleep(2000);
    if (field().value !== 'teh "words" -- meanwhile') throw new Error("Up took the place of what was typed: " + JSON.stringify(holds()));
    empty();
    slow = 0;
    await key(KEY.up);
    await must(() => holds() === "Said long ago", () => "Up in an empty box gives " + JSON.stringify(holds()));
    empty();

    // Escape closes what is open first. Only then it stops the answer, once.
    step = "while it answers";
    let stops = 0;
    api.talkStop = async () => (stops++, "stopped");
    tells("/runs busy");
    // The terminal is believed first, and after a question it has said that it rests.
    tells("/state working");
    await must(() => shown(".tk-box .btn").some((e) => e.textContent === "Stop"), "there is no Stop while it answers", 9000);
    await click(field());
    field().dispatchEvent(new KeyboardEvent("keydown", { key: "r", ctrlKey: true, bubbles: true, cancelable: true }));
    await must(() => shown(".tk-own input").length > 0, "Ctrl+R opened no list");
    await key(KEY.escape);
    await must(() => !shown(".tk-own input").length, "Escape did not close the list");
    if (stops) throw new Error("the Escape that closed the list stopped the answer too");
    await click(field());
    await key(KEY.escape);
    await must(() => stops === 1, "Escape did not stop the answer");

    step = "after Stop";
    // The tab is closed with a draft and a message that waits. Its session brings both back, and sends neither.
    await click(field());
    await hand("type wait for it");
    await key(KEY.enter, "command");
    await must(() => shown(".tk-wait").some((e) => /wait for it/.test(e.textContent ?? "")), "the message does not wait");
    await hand("type half a thought");
    tells("/runs gone");
    tells("/exit");
    const tab = () => shown(".lay-claude .term-tab").find((e) => (e.textContent ?? "").includes(name));
    await must(() => !!tab()?.classList.contains("term-tab-exited"), "it did not end");
    await click(tab()!.querySelector<HTMLElement>(".term-tab-close")!);
    await must(() => !tab(), "its tab stayed");
    await open(name);
    tells("/runs idle");
    await must(() => holds() === "half a thought", () => "the draft did not come back: " + JSON.stringify(holds()), 9000);
    await must(() => /Not sent/.test(shown(".tk-waiting-head")[0]?.textContent ?? "") && /wait for it/.test(shown(".tk-wait")[0]?.textContent ?? ""), "the message that waited did not come back");
    step = "after the tab was closed";
    await sleep(4000);
    if (heard().includes("wait for it") || !shown(".tk-wait").length) throw new Error("it went by itself");
    await click(one(".tk-wait button", "Remove"));
    empty();
    return "through another tab, the list, Up and a closed tab; what waited came back and did not go; Escape stops last";
  }));

  await check("many tabs", async () => {
    // More than fit: the one in front is always in sight.
    if (!shown(".lay-claude .term-tab").some((e) => e.textContent?.includes("Draw the garden map"))) await open("Draw the garden map");
    for (let i = claude.count(); i < 20; i++) hd.ctx.newSession({ machine: "local", envConfigDir: null, cwd: env.cwd, title: "One more session " + i });
    await must(() => claude.count() === 20 && claude.runningCount() === 20, () => claude.runningCount() + " of 20 run", 20000);
    await sleep(500);
    const strip = one(".lay-claude .term-tabs");
    const inSight = () => {
      const r = one(".lay-claude .term-tab-active").getBoundingClientRect();
      const s = strip.getBoundingClientRect();
      return r.left >= s.left - 1 && r.right <= s.right + 1;
    };
    if (!inSight()) throw new Error("the newest tab is out of sight");
    await click(one(".ses-row", "Draw the garden map"));
    await must(() => inFront().includes("Draw the garden map") && inSight(), "the tab of the session is out of sight");
    if (env.pictures) await picture("dark-many-tabs");
    const tabs = () => all(".lay-claude .term-tabs .term-tab");
    const wide = [...new Set(tabs().map((t) => Math.round(t.getBoundingClientRect().width)))];
    if (Math.max(...wide) - Math.min(...wide) > 1 || wide[0] < 120 || wide[0] > 220) throw new Error("the tabs are " + wide + " wide");
    // The list at the end has them all, and leads to one that is scrolled away.
    await click(one(".lay-claude .term-all"));
    await must(() => shown(".ses-menu-item").length === 20, () => "the list has " + shown(".ses-menu-item").length);
    if (env.pictures) await picture("dark-all-tabs");
    await click(shown(".ses-menu-item")[19]);
    await must(() => tabs()[19].classList.contains("term-tab-active") && inSight(), "the list did not lead to the last tab");
    // By the arrows: only the keyboard moves until Enter.
    tabs()[19].focus();
    await key(KEY.left);
    await must(() => document.activeElement === tabs()[18] && tabs()[19].classList.contains("term-tab-active"), () => "the arrow led to " + named(document.activeElement));
    await key(KEY.enter);
    await must(() => tabs()[18].classList.contains("term-tab-active"), "Enter did not bring the tab to the front");
    await keyboardIn(".lay-claude", "after Enter on a tab");
    const moving = tabs()[18];
    await click(moving, "right");
    await click(menuEntry("Move left"));
    await must(() => tabs()[17] === moving, "Move left did not move it");
    return (strip.scrollWidth > strip.clientWidth ? "20 tabs, wider than the strip" : "20 tabs fit") + ", each " + wide;
  });

  await check("close tabs", async () => {
    claude.closeAll();
    hd.shell?.closeAll();
    await must(() => claude.count() === 0 && (hd.shell?.count() ?? 0) === 0, "tabs did not close");
    if (!/No session open/.test(one(".lay-claude .term-empty").textContent ?? "")) throw new Error("the empty window says nothing");
    if (env.pictures) await picture("dark-empty");
  });
  await check("the notch", async () => {
    if (!IS_MAC) throw new Skip("only a Mac has it");
    return checkNotch(async (name) => {
      if (env.pictures) await picture("notch-" + name);
    });
  });

  if (env.screen)
    await check("the notch on the screen", async () => {
      // The real one: it grows when another app is in front, its buttons count, and Tether stays where it is.
      if (!IS_MAC) throw new Skip("only a Mac has it");
      if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
      const app = await api.appEnv("TETHER_SMOKE_APP");
      const title = "Draw the garden map";
      if (!shown(".lay-claude .term-tab").some((e) => e.textContent?.includes(title))) await open(title);
      await click(one(".lay-claude .term-tab", title));
      const ask = env.pictures + "/notch.json";
      const was = env.pictures + "/notch-before.jsonl";
      await api.fsWriteText("local", was, '{"permissionMode":"default"}\n');
      await api.fsWriteText("local", ask, JSON.stringify({ session_id: "aaaaaaaa-0000-4000-8000-000000000001", cwd: env.cwd, permission_mode: "default", transcript_path: was, hook_event_name: "PermissionRequest", tool_name: "Bash", tool_input: { command: "npm run draw -- --legend" }, permission_suggestions: [{ type: "addRules", rules: [{ toolName: "Bash", ruleContent: "npm run draw *" }], behavior: "allow", destination: "localSettings" }] }));
      claude.sendText("/asks " + app + " " + ask + "\r");
      await must(() => shown(".wts-row").some((r) => /npm run draw/.test(r.textContent ?? "")), "it was not asked", 10000);
      try {
        await hand("aside");
        // The window grows when its page has said how high it is.
        let mark: number[] = [];
        for (const end = Date.now() + 8000; !(mark[2] === 420 && mark[3] > 120) && Date.now() < end; ) {
          await sleep(300);
          mark = (await hand("mark")).split(",").map(Number);
        }
        if (mark[2] !== 420 || mark[3] <= 120) throw new Error("the mark did not grow: " + mark);
        for (const theme of ["dark", "light"]) {
          await hand("desktop " + theme);
          await sleep(1500);
          await hand("screen " + env.pictures + "/notch-on-a-" + theme + "-desktop.b64");
          pictures++;
        }
        // The first button of its last line: the no.
        await hand("press-mark 46 " + (mark[3] - 28));
        await must(() => /"deny"/.test(claude.screenText()), () => "the button did not count: " + gist(claude.screenText().split("\n").slice(-8).join("\n"), 8), 8000);
        await hand("still-aside");
      } finally {
        await hand("front");
      }
      return "it grew, was read, and answered";
    });

  // window-smoke.sh counts the files that arrived.
  if (env.pictures) await run("every picture", async () => String(pictures));
}
