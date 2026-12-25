// The window run's second half: what a person does with the window today, and a picture of each
// main screen in light and dark. A new look must keep all of it.
//
// Keys and clicks are real ones: scripts/window-smoke.sh sends them through macOS, and this file
// only asks for them (TETHER_SMOKE_HAND, a folder). Only for a made-up home: it opens and closes
// sessions with the stand-in claude. The Remote view is not opened, because it loads claude.ai.
import { api } from "./api";
import { type Check, type SmokeHandles, Skip, sleep, until } from "./smoke";
import { gist } from "./smoke-rules";

export interface LookEnv { hand: string | null; pictures: string | null; cwd: string }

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
const named = (el: Element | null): string => (el ? el.tagName.toLowerCase() + (el.className ? "." + String(el.className).split(" ").join(".") : "") : "nothing");

// Key codes of a Mac.
const KEY = { tab: "48", escape: "53", enter: "36", backquote: "50", b: "11", n: "45", w: "13" };

export async function look(hd: SmokeHandles, run: Check, env: LookEnv): Promise<void> {
  const claude = hd.claude!;
  let asked = 0;
  let clicks = false;
  let trying = false;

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
  const key = (code: string, ...mods: string[]) => hand("key " + code + (mods.length ? " " + mods.join(",") : ""));
  const click = async (el: HTMLElement, button = "left"): Promise<void> => {
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
    await sleep(60);
    const r = el.getBoundingClientRect();
    // The pictures are made also where nobody can click.
    if (!clicks && !trying) return void (button === "left" ? el.click() : el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 })));
    await hand(`click ${Math.round(r.left + r.width / 2)} ${Math.round(r.top + r.height / 2)} ${innerHeight} ${button}`);
  };

  const inFront = () => one(".lay-claude .term-tab-active").querySelector(".term-tab-title")?.textContent ?? "";
  const typesInto = (part: string) => !!document.activeElement?.matches(part + " .xterm-helper-textarea");
  const keyboardIn = (part: string, when: string) => must(() => typesInto(part), () => when + " the keyboard is not in " + part + " but in " + named(document.activeElement));
  /** What is typed now reaches the session in front. */
  const reaches = async (word: string) => {
    await hand("type " + word);
    await key(KEY.enter);
    await must(() => claude.screenText().includes("GOT:" + word), () => word + " did not reach the session; screen: " + gist(claude.screenText().split("\n").slice(-6).join("\n")));
  };
  const open = async (title: string) => {
    const n = claude.count();
    await click(one(".ses-row", title));
    await must(() => claude.count() === n + 1 && claude.screenText().includes("FAKE CLAUDE ready"), () => title + " did not open; " + claude.count() + " tabs", 10000);
  };
  const dialog = () => shown(".ses-modal").pop() ?? null;
  const dialogTitle = () => dialog()?.querySelector(".ses-modal-title")?.textContent ?? null;
  const noDialog = () => must(() => dialog() === null, () => "the dialog stayed: " + dialogTitle());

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
      const at = one(".lay-ws");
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
      one(".ed-tab.is-active .ed-tab-close").click();
      await must(() => hd.editor!.count() < n, "a file did not close");
    }
  };

  /** One check, from the same start, whatever the one before left: a large window, no dialog, the
   *  sidebar with the accounts, no terminal panel, no file. */
  const check: Check = (name, fn) =>
    run(name, async () => {
      trying = false;
      if (!clicks && !/^pictures/.test(name)) throw new Error("not tried, no click reaches the page");
      for (let i = 0; i < 3 && dialog(); i++) dialog()!.querySelector<HTMLElement>(".ses-modal-head button")?.click();
      if (!shown(".lay-sidebar").length) one(".lay-top-actions [title^='Toggle sidebar']").click();
      if (shown(".lay-shell").length) one(".lay-top-actions [title^='Toggle shell']").click();
      one(".ses-toggle button", "Accounts").click();
      await closeFiles();
      if (innerWidth < LARGE[0]) await resize(LARGE);
      await sleep(150);
      return fn();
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
    await click(one(".ses-search"));
    await hand("type tide");
    await must(() => shown(".ses-row").length > 0 && shown(".ses-row").length < rows, () => shown(".ses-row").length + " rows for tide");
    const found = shown(".ses-row").length;
    const field = one(".ses-search") as HTMLInputElement;
    if (field.value !== "tide") throw new Error("the field holds " + JSON.stringify(field.value));
    field.value = "";
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await must(() => shown(".ses-row").length === rows, "the rows did not come back");
    return found + " found";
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
    await hand("type echo panel-$((40+2))");
    await key(KEY.enter);
    await must(() => hd.shell!.screenText().includes("panel-42"), () => "what was typed did not reach the shell: " + gist(hd.shell!.screenText()));
    await key(KEY.backquote, "control");
    await must(() => shown(".lay-shell").length === 0, "Ctrl+` did not hide the panel");
    await keyboardIn(".lay-claude", "with the panel hidden again");
  });

  await check("focus after a dialog", async () => {
    const n = claude.count();
    await key(KEY.n, "command", "shift");
    await must(() => dialogTitle() === "New Claude session", "Cmd+Shift+N opened no dialog");
    const box = dialog()!;
    if (box.getAttribute("role") !== "dialog" || box.getAttribute("aria-modal") !== "true") throw new Error("it does not say that it is a dialog");
    for (let i = 0; i < 9; i++) {
      await key(KEY.tab, ...(i > 5 ? ["shift"] : []));
      if (!box.contains(document.activeElement)) throw new Error("Tab left the dialog, to " + named(document.activeElement));
    }
    await key(KEY.b, "command");
    if (shown(".lay-sidebar").length !== 1) throw new Error("a key of the app worked behind the dialog");
    await key(KEY.escape);
    await noDialog();
    if (claude.count() !== n) throw new Error("Escape started a session");
    await keyboardIn(".lay-claude", "after the dialog");
    await reaches("after");
  });

  const menuEntry = (text: string) => one(".ses-menu-item, .ctxmenu-item", text);
  const viaDevices = (label: string) => async () => {
    await click(one(".ses-toggle button", "Devices"));
    await click(one(".dev-root button", label));
  };
  const dialogs: [string, string, () => Promise<void>][] = [
    ["new-session", "New Claude session", () => click(one("[data-action=new-session]"))],
    ["accounts-and-machines", "Accounts & machines", () => click(one("[data-action=manage]"))],
    ["new-idea", "New idea or task", () => click(one(".idea-open"))],
    ["rename", "Rename session", async () => {
      await click(one(".ses-row", "Draw the garden map"), "right");
      await must(() => shown(".ses-menu").length === 1, "the right click opened no menu");
      await click(menuEntry("Rename"));
    }],
    ["add-a-machine", "Add a machine", viaDevices("Add a machine")],
    ["phone", "Claude on your phone", viaDevices("Your phone")],
    ["room", "Agents' room", viaDevices("Agents' room")],
    ["memory-map", "Memory map", viaDevices("Memory map")],
  ];
  await check("dialogs", async () => {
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
      } finally {
        if (dialog()) dialog()!.querySelector<HTMLElement>(".ses-modal-head button")?.click();
        one(".ses-toggle button", "Accounts").click();
      }
    }
    return dialogs.length + " dialogs open by click and close with Escape";
  });

  await check("menus", async () => {
    const places: [string, () => HTMLElement, string][] = [
      ["a session", () => one(".ses-row", "Draw the garden map"), "Copy session id"],
      ["an account", () => one(".ses-account", "Main"), "Log in"],
      ["a tab", () => one(".lay-claude .term-tab-active"), "Move to the start"],
      ["a file", () => shown(".ft-row").pop()!, "Copy path"],
    ];
    const menus = () => shown(".ses-menu, .ctxmenu");
    for (const [what, el, entry] of places) {
      await click(el(), "right");
      await must(() => menus().length === 1, "no menu on " + what);
      menuEntry(entry);
      const r = menus()[0].getBoundingClientRect();
      if (r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight) throw new Error("the menu of " + what + " leaves the window");
      await key(KEY.escape);
      await must(() => menus().length === 0, "Escape did not close the menu of " + what);
      if (dialog()) throw new Error("Escape in the menu of " + what + " opened " + dialogTitle());
    }
    // An entry that has the keyboard is pressed with Enter.
    await click(one(".ses-row", "Draw the garden map"), "right");
    await must(() => menus().length === 1, "no menu");
    menuEntry("Rename").focus();
    await key(KEY.enter);
    await must(() => dialogTitle() === "Rename session" && menus().length === 0, "Enter did not press the entry");
    await key(KEY.escape);
    await noDialog();
    // A click beside it closes it and presses nothing.
    await click(one(".ses-row", "Draw the garden map"), "right");
    await must(() => menus().length === 1, "no menu");
    await click(one(".lay-brand"));
    await must(() => menus().length === 0, "a click beside the menu did not close it");
    return "4 menus: Escape, Enter, a click beside";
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

  /** Everything that must be there in any window can be seen and is not covered. */
  const reachable = (): string => {
    const cut: string[] = [];
    const need = [".lay-top-actions .icon-btn", ".idea-open", ".ses-toolbar button", ".ses-foot", ".lay-tab", ".lay-claude .term-tab-active", ".lay-claude .term-plus"];
    // In a small window the buttons of a file take the place of its tab today.
    if (hd.editor!.count() && innerWidth >= LARGE[0]) need.push(".ed-tab.is-active");
    for (const sel of need) {
      if (!shown(sel).length) throw new Error("gone: " + sel);
      for (const el of shown(sel)) {
        const r = el.getBoundingClientRect();
        const what = sel + ' "' + (el.textContent || el.title).trim() + '"';
        // A window made smaller cuts the tab in front today, and leaves enough to know it by.
        const strip = el.closest(".term-tabs")?.getBoundingClientRect();
        const right = strip ? Math.min(r.right, strip.right) : r.right;
        if (strip && right < r.right - 1) cut.push(Math.round(right - r.left) + " of " + Math.round(r.width) + " points of the tab in front show");
        if (r.left < -1 || r.top < -1 || right > innerWidth + 1 || r.bottom > innerHeight + 1 || (strip && right - r.left < 60)) throw new Error(what + " lies outside the window");
        const top = document.elementFromPoint((r.left + right) / 2, r.top + r.height / 2);
        if (!top || (!el.contains(top) && !top.contains(el))) throw new Error(what + " is covered by " + named(top));
      }
    }
    if (document.documentElement.scrollWidth > innerWidth) throw new Error("the page is wider than the window");
    const screen = one(".lay-claude .xterm-screen").getBoundingClientRect();
    const pane = one(".lay-claude .term-pane").getBoundingClientRect();
    if (screen.right > pane.right + 1 || screen.bottom > pane.bottom + 1) throw new Error("the terminal is larger than its place");
    const cell = one(".lay-claude .xterm-rows > div").getBoundingClientRect().height;
    if (pane.height - screen.height > 3 * cell) throw new Error("the terminal did not grow with its place");
    return innerWidth + " x " + innerHeight + ": terminal " + Math.round(screen.width) + " x " + Math.round(screen.height) + ", " + shown(".ses-row").filter((e) => e.getBoundingClientRect().bottom < one(".ses-foot").getBoundingClientRect().top).length + " sessions in sight" + cut.map((c) => ", " + c).join("");
  };
  await check("small and large window", async () => {
    const said = [reachable()];
    await resize(SMALL);
    said.push(reachable());
    hd.ctx.openFile("local", env.cwd + "/README.md");
    await must(() => hd.editor!.count() === 1 && shown(".ed-tab.is-active").length === 1, "the file did not open");
    await sleep(600);
    said.push("with a file " + reachable());
    await resize(LARGE);
    said.push("with a file " + reachable());
    await click(one(".ed-tab.is-active .ed-tab-close"));
    await must(() => hd.editor!.count() === 0, "the file did not close");
    return said.join("; ");
  });

  // ---------------------------------------------------------------- pictures
  const picture = async (name: string): Promise<void> => {
    for (const t of all(".toast")) t.remove();
    await sleep(500); // what slides or fades has arrived
    await api.fsWriteText("local", env.pictures + "/" + name + ".b64", await api.drivePicture());
  };
  const view = async (name: string) => (one(".ses-toggle button", name).click(), sleep(300));
  const lower = async (name: string, sel: string) => {
    one(".lay-tab", name).click();
    await must(() => shown(sel).length > 0, name + " did not show", 10000);
  };
  const press = (k: string) => document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
  const files: [string, string][] = [["file-markdown", "README.md"], ["file-code", "src/beds.js"], ["file-table", "beds.csv"]];

  for (const theme of ["light", "dark"]) {
    await check("pictures, " + theme, async () => {
      if (!env.pictures) throw new Skip("TETHER_SMOKE_PICTURES is not set");
      if (!claude.count()) await open("Draw the garden map");
      if (hd.ctx.theme() !== theme) await click(one(".lay-top-actions [title='Toggle theme']"));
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
      await save("terminal-panel");
      hd.shell!.closeAll();
      if (shown(".lay-shell").length) one(".lay-top-actions [title^='Toggle shell']").click();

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
      await resize(LARGE);
      return n + " pictures";
    });
  }

  await check("many tabs", async () => {
    // More than fit: the one in front is always in sight.
    for (let i = claude.count(); i < 14; i++) hd.ctx.newSession({ machine: "local", envConfigDir: null, cwd: env.cwd, title: "One more session " + i });
    await must(() => claude.count() === 14 && claude.runningCount() === 14, () => claude.runningCount() + " of 14 run", 15000);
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
    return strip.scrollWidth > strip.clientWidth ? "14 tabs, wider than the strip" : "14 tabs fit";
  });

  await check("close tabs", async () => {
    claude.closeAll();
    hd.shell?.closeAll();
    await must(() => claude.count() === 0 && (hd.shell?.count() ?? 0) === 0, "tabs did not close");
    if (!/Pick a session/.test(one(".lay-claude .term-empty").textContent ?? "")) throw new Error("the empty window says nothing");
    if (env.pictures) await picture("dark-empty");
  });
}
