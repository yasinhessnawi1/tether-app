import "./drive.css";
import { api, type SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { openIdea } from "../idea/index";
import type { Lower } from "../layout/layout";
import { machineName } from "../names";
import { errText } from "../sessions/modal";
import { quoted } from "../ui/messages-pure";
import { onlyStill } from "../ui/still";
import { as } from "../ui/who";
import { HELP, VIEWS, findSessions, plain, sessionLine, wrongStep, type Step, type Tier } from "./pure";
import { about, find, isField, look, nameOf, privateOnShow, seen, tier } from "./screen";

const ASK_MS = 120_000;
/** Letters the person types must not land somewhere else. */
const QUIET_MS = 2500;
const QUIET_MOST_MS = 25_000;
const POLL_MS = 20_000;
const MOST_LISTED = 60;
const MOST_TEXT = 90_000;
/** More than this a model does not see. */
const PICTURE_WIDE = 1500;

interface Wanted { id: number; tab: string; pid: number; title: string; steps: unknown[] }
interface Who { key: string; tab: string; title: string; machine: string }

export interface DriveParts {
  /** What Tether itself has said, also what stands in its line no more. */
  messages: { mark(): number; since(mark: number): string[] };
  showSide(what: Lower): void;
  continueWith(s: SessionInfo, account: string): Promise<void>;
}

class No extends Error {}

/** A PNG in base64 as a smaller JPEG in base64. */
async function smaller(png: string): Promise<string> {
  const img = new Image();
  img.src = "data:image/png;base64," + png;
  await img.decode();
  const by = Math.min(1, PICTURE_WIDE / Math.max(img.width, img.height));
  const c = h("canvas", { width: Math.round(img.width * by), height: Math.round(img.height * by) });
  c.getContext("2d")!.drawImage(img, 0, 0, c.width, c.height);
  return c.toDataURL("image/jpeg", 0.85).split(",")[1];
}

const wait = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));
const text = (s: Step, k: string): string => {
  const v = s[k];
  if (typeof v !== "string" || !v.trim()) throw new Error(`"${s.do}" needs "${k}".`);
  return v;
};

/** Does what sessions want of this window. */
export function startDrive(ctx: AppCtx, parts: DriveParts): void {
  /** Sessions the person said "always" to, until they end. */
  const always = new Set<string>();
  let typed = 0;
  window.addEventListener("keydown", (e) => e.isTrusted && (typed = Date.now()), true);
  /** What came last: something the person did here, or a session's press. Counted, for a clock can show the same time for both. */
  let count = 0;
  let hand = 0;
  let pressed = 0;
  // A button does its work when it is let go, and a session may press something until then.
  for (const ev of ["keydown", "pointerdown", "pointerup", "click"]) window.addEventListener(ev, (e) => e.isTrusted && (hand = ++count), true);
  /** Dialogs that steps of a session opened, and which session. Every other one is the person's. */
  const opened = new WeakMap<Element, string>();

  const quiet = async () => {
    for (const end = Date.now() + QUIET_MOST_MS; Date.now() - typed < QUIET_MS && Date.now() < end; ) await wait(300);
  };

  /** Asks the person in a corner of the window; nothing they do is held up by it. */
  const mayI = async (who: Who, t: Tier, what: string, more = ""): Promise<void> => {
    if (t === "free" || (t === "ask" && always.has(who.key))) return;
    if (t === "never") throw new No("This is the person's alone. Ask them in your reply, or put it on the shelf.");
    const yes = await new Promise<boolean | null>((done) => {
      const end = (a: boolean | null) => {
        window.clearTimeout(timer);
        card.remove();
        done(a);
      };
      const b = (label: string, cls: string, run: () => void) => {
        const el = h("button", { class: "ses-btn ses-small " + cls, type: "button" }, label);
        // only a real click of the person counts
        el.addEventListener("click", (e) => e.isTrusted && run());
        return el;
      };
      const timer = window.setTimeout(() => end(null), ASK_MS);
      const card = h(
        "div",
        { class: "drv-ask", role: "dialog", "aria-label": "A session asks" },
        h("div", { class: "drv-who" }, who.title + (who.machine === "local" ? "" : " · " + machineName(who.machine))),
        h("div", null, "May it " + what + "?"),
        more && h("pre", null, more),
        h(
          "div",
          { class: "drv-end" },
          b("Yes", "ses-primary", () => end(true)),
          b("No", "", () => end(false)),
          t === "ask" && b("Always for this session", "", () => (always.add(who.key), end(true))),
        ),
      );
      card.dataset.agent = "never";
      asks.appendChild(card);
      watch();
    });
    if (yes === null) throw new No("The person did not answer in time. Do not try again at once; go on with something else, or put it on the shelf.");
    if (!yes) throw new No("The person said no.");
  };
  const asks = h("div", { class: "drv-asks" });
  document.body.appendChild(asks);
  const watch = onlyStill(asks, "button");

  const mark = (el: HTMLElement) => {
    el.scrollIntoView({ block: "nearest" });
    el.classList.add("drv-hit");
    window.setTimeout(() => el.classList.remove("drv-hit"), 700);
  };

  const sessions = async (): Promise<SessionInfo[]> => {
    const machines = (await api.listMachines()).filter((m) => m.kind !== "ssh");
    const each = machines.map((m) => {
      const all = api.listSessions(m.id).catch(() => [] as SessionInfo[]);
      return m.id === "local" ? all : Promise.race([all, wait(6000).then(() => [] as SessionInfo[])]);
    });
    return (await Promise.all(each)).flat().sort((a, b) => b.updatedAt - a.updatedAt);
  };
  const home = () => api.fsHome("local").catch(() => "");
  const line = (s: SessionInfo, dir: string) => sessionLine(s, machineName(s.machine), dir);

  const one = async (what: string): Promise<SessionInfo> => {
    const some = findSessions(await sessions(), what);
    if (some.length === 1) return some[0];
    if (!some.length) throw new Error(`No session is called "${what}". See {"do":"sessions"}.`);
    const dir = await home();
    throw new Error(`Several sessions fit "${what}". Use the beginning of an id:\n${some.slice(0, 10).map((s) => line(s, dir)).join("\n")}`);
  };

  /** What comes to the front by this was brought there by the session: the keyboard stays where it is. */
  const by = <T>(who: Who, run: () => T): T => as({ person: false, name: who.title }, run);
  const press = async (who: Who, el: HTMLElement) => {
    if ((el as HTMLButtonElement).disabled) throw new Error(`"${nameOf(el)}" cannot be used now.`);
    if (isField(el)) throw new Error('That is a field. Use "fill".');
    const { what, more } = about(el);
    await mayI(who, tier(el), what, more);
    // The person's click on the card closes a menu, which was open when they were asked.
    const entry = el.matches(".ses-menu-item");
    const gone = () => !entry && (!el.isConnected || !seen(el));
    if (gone()) throw new Error("It is not on screen any more. Look again.");
    await quiet();
    if (gone()) throw new Error("It is not on screen any more. Look again.");
    mark(el);
    pressed = ++count;
    by(who, () => el.click());
    await wait(250);
    return `Pressed "${nameOf(el)}".`;
  };

  const fill = async (who: Who, el: HTMLElement, value: string) => {
    if (!isField(el)) throw new Error("That is no field.");
    // In a dialog that this session opened nothing happens before its button. In one of the person's they
    // press that themselves, and may not see what changed. Elsewhere a choice may count at once.
    const box = el.closest(".ses-modal");
    if (tier(el) === "never" || !box) await mayI(who, tier(el), `set "${nameOf(el)}"`, value);
    else if (opened.get(box) !== who.key) {
      await mayI(who, "each", `set "${nameOf(el)}" in "${box.getAttribute("aria-label") ?? "this dialog"}", which you have open`, value);
      await quiet();
      if (!el.isConnected || !seen(el)) throw new Error("It is not on screen any more. Look again.");
    }
    if (el instanceof HTMLSelectElement) {
      const o = [...el.options].find((x) => x.text.trim().toLowerCase() === value.trim().toLowerCase()) ?? [...el.options].find((x) => x.text.toLowerCase().includes(value.trim().toLowerCase()));
      if (!o || !value.trim()) throw new Error(`Choose one of: ${[...el.options].map((x) => x.text).join(", ")}`);
      el.value = o.value;
    } else {
      (el as HTMLInputElement | HTMLTextAreaElement).value = value;
      // these are not the person's words
      el.dataset.filledBy = who.title;
    }
    mark(el);
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    await wait(150);
    return `Filled "${nameOf(el)}".`;
  };

  /** The newest picture of the steps that run now. */
  let picture: string | null = null;
  /** A dialog that was open before belongs to whoever opened it. */
  let theirs: HTMLElement | null = null;
  /** Where the messages were when the steps began. */
  let began = 0;
  const front = () => [...document.querySelectorAll<HTMLElement>(".ses-modal, .ses-menu")].pop() ?? null;

  const run = async (who: Who, s: Step): Promise<string> => {
    const mine = (dialog: Element) => opened.get(dialog) === who.key;
    switch (s.do) {
      case "help":
        return HELP;
      case "look":
        return look(typeof s.part === "string" ? s.part : null, mine);
      case "picture": {
        const nothingPrivate = () => {
          if (privateOnShow()) throw new No("Something is on screen that is between the person and Tether alone. There is no picture while it is.");
        };
        nothingPrivate();
        await mayI(who, "ask", "take a picture of this window", "Terminals and open files are in it.");
        // the card that asked is not part of it
        await wait(120);
        nothingPrivate();
        const png = await api.drivePicture();
        // it may have come to the front meanwhile
        nothingPrivate();
        picture = await smaller(png);
        return "The picture is below.";
      }
      case "show": {
        const v = VIEWS[text(s, "what").trim().toLowerCase()];
        if (!v) throw new Error(`"what" is one of: ${Object.keys(VIEWS).join(", ")}.`);
        if (v.side) parts.showSide(v.side);
        else {
          const b = [...document.querySelectorAll<HTMLElement>(".ses-toggle button")].find((x) => x.textContent === v.sessions);
          if (!b || !seen(b)) throw new Error("The list of sessions is not on screen.");
          b.click();
        }
        await wait(300);
        return "Shown.";
      }
      case "tab":
        return press(who, find(s, mine, (el) => el.matches(".term-tab, .ed-tab")));
      case "sessions": {
        const [all, dir] = await Promise.all([sessions(), home()]);
        const want = typeof s.find === "string" ? s.find.toLowerCase().split(/\s+/).filter(Boolean) : [];
        const some = all.filter((x) => want.every((w) => [x.title, x.profileName, x.cwd, x.sessionId, machineName(x.machine)].join(" ").toLowerCase().includes(w)));
        return some.length ? some.slice(0, MOST_LISTED).map((x) => line(x, dir)).join("\n") + (some.length > MOST_LISTED ? `\n… and ${some.length - MOST_LISTED} more. Use "find".` : "") : "None fits.";
      }
      case "open": {
        const machine = typeof s.machine === "string" ? await machineId(s.machine) : "local";
        if (s.session !== undefined) {
          const x = await one(text(s, "session"));
          // A closed one is started for it.
          if (!x.live) await mayI(who, "each", `open the closed session "${x.title}"`, "Claude starts in a new tab and goes on with that conversation.");
          await quiet();
          by(who, () => ctx.openSession(x));
          await wait(400);
          return `Opened "${x.title}".`;
        }
        if (s.file !== undefined) {
          ctx.openFile(machine, text(s, "file"), typeof s.line === "number" ? { line: s.line } : undefined);
          return "Opened.";
        }
        if (s.folder !== undefined) {
          ctx.setWorkspace({ machine, root: text(s, "folder").replace(/(.)\/+$/, "$1") });
          parts.showSide("files");
          return "Opened.";
        }
        const url = new URL(text(s, "url"));
        if (url.protocol !== "https:" && !(url.protocol === "http:" && ["localhost", "127.0.0.1"].includes(url.hostname))) throw new Error("Only https pages, and pages of this computer.");
        await mayI(who, "ask", "open this page in a tab", url.href);
        await quiet();
        by(who, () => ctx.emit("page-open", { configDir: "", name: url.host, url: url.href, site: url.href }));
        return "Opened.";
      }
      case "account": {
        const [x, to] = [await one(text(s, "session")), text(s, "to")];
        // A closed one is started for it.
        await mayI(who, x.live ? "ask" : "each", `continue "${x.title}" with the account "${to}"`, "The conversation becomes part of that account's history. Remote control has to be started again, and permissions of this session do not carry over.");
        await quiet();
        // One that runs in a tab here is closed by the move, and has to be in front for it.
        if (x.live) {
          by(who, () => ctx.openSession(x));
          await wait(800);
        }
        await by(who, () => parts.continueWith(x, to));
        return `"${x.title}" goes on with "${to}".`;
      }
      case "idea":
        if (front()) throw new Error("A dialog is open already.");
        await quiet();
        pressed = ++count;
        await openIdea(ctx, { text: plain(text(s, "text")), by: who.title });
        return 'The dialog is open. Press "Find its place", or "Start new".';
      case "give": {
        const [x, words] = [await one(text(s, "session")), plain(text(s, "text"))];
        await mayI(who, "ask", `type this into the prompt of "${x.title}", without sending it`, words);
        await quiet();
        return (await by(who, () => ctx.handTask(x, words))) ? "It stands at the prompt, or in the clipboard when that session is busy. The person sends it." : "It could not be typed there.";
      }
      case "press":
        return press(who, find(s, mine));
      case "menu": {
        const el = find(s, mine, (e) => !isField(e));
        if (tier(el) === "never") throw new No("This is the person's alone.");
        mark(el);
        const r = el.getBoundingClientRect();
        by(who, () => el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + Math.min(40, r.width / 2), clientY: r.top + r.height / 2 })));
        await wait(100);
        const m = front();
        if (!m?.matches(".ses-menu")) throw new Error("It has no menu.");
        opened.set(m, who.key);
        return look("dialog", mine);
      }
      case "fill":
        return fill(who, find(s, mine, isField), typeof s.text === "string" ? plain(s.text) : "");
      case "close": {
        const el = front();
        if (!el) return "Nothing is open.";
        if (el === theirs) await mayI(who, "each", `close "${el.getAttribute("aria-label") ?? "the menu"}"`);
        el.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
        await wait(100);
        return el.isConnected ? "It did not close." : "Closed.";
      }
      case "wait": {
        const ms = Math.min(20_000, Math.max(0, Number(s.ms ?? 20_000) || 0));
        if (typeof s.for !== "string") return await wait(ms), "Waited.";
        const word = s.for.toLowerCase();
        // A message can be cut, or have been there and gone.
        const there = () => look(null, mine).toLowerCase().includes(word) || parts.messages.since(began).some((t) => t.toLowerCase().includes(word));
        for (const end = Date.now() + ms; Date.now() < end; await wait(250)) if (there()) return "It is there.";
        throw new Error(`"${s.for}" did not appear.`);
      }
      case "call":
        if (who.machine !== "local") throw new Error("Only a session on this computer can call.");
        return api.callSay(who.tab, text(s, "text"));
      case "toast":
        ctx.heard("session " + who.key, who.title + ": " + quoted(text(s, "text")));
        return "Shown.";
      default:
        throw new Error(`There is no step "${s.do}". See {"do":"help"}.`);
    }
  };

  const machineId = async (name: string): Promise<string> => {
    const m = (await api.listMachines()).find((x) => x.id === name || x.label.toLowerCase() === name.toLowerCase());
    if (!m) throw new Error(`No machine is called "${name}".`);
    return m.id;
  };

  const all = async (w: Wanted, machine: string): Promise<{ text: string; wrong: boolean }> => {
    const who = { key: `${machine}|${w.tab}|${w.pid}`, tab: w.tab, title: w.title.trim() || "A session", machine };
    const out: string[] = [];
    theirs = front();
    began = parts.messages.mark();
    picture = null;
    pressed = 0;
    const end = (wrong: boolean) => ({ text: out.join("\n").slice(0, MOST_TEXT) + (picture ? "\n\u0001jpeg:" + picture : ""), wrong });
    for (const [i, s] of w.steps.entries()) {
      const head = w.steps.length > 1 ? `${i + 1}. ` : "";
      try {
        const bad = wrongStep(s);
        if (bad) throw new Error(bad);
        const was = front();
        out.push(head + (await run(who, s as Step)));
        const now = front();
        // It came after this session pressed something, and the person has done nothing since.
        if (now && now !== was && pressed > hand) opened.set(now, who.key);
      } catch (e) {
        const left = w.steps.length - i - 1;
        out.push(head + (e instanceof No ? e.message : "Failed: " + errText(e)) + (left ? ` The ${left === 1 ? "step" : left + " steps"} after this ${left === 1 ? "was" : "were"} not done.` : ""));
        return end(true);
      }
    }
    return end(false);
  };

  // One list of steps at a time: two sessions must not press into each other's dialogs.
  let turn: Promise<unknown> = Promise.resolve();
  const serve = async (machine: string): Promise<void> => {
    for (;;) {
      let got: Wanted | null | false;
      try {
        got = await api.driveFetch(machine, POLL_MS);
      } catch {
        // away, or an older Tether
        if (machine !== "local") return;
        await wait(5000);
        continue;
      }
      if (got === false) return;
      if (!got) continue;
      const w = got;
      const mine = turn.then(() => all(w, machine));
      turn = mine.catch(() => undefined);
      void mine
        .catch((e: unknown) => ({ text: errText(e), wrong: true }))
        .then((r) => api.driveDone(machine, w.id, r.text, r.wrong))
        .catch((e: unknown) => void api.log("error", "app steps: " + errText(e)));
    }
  };

  void serve("local");
  // Paired machines are asked only while one of their terminals is open here.
  const far = new Map<string, number>();
  const round = async () => {
    for (const m of await api.listMachines()) {
      if (m.kind !== "peer" || (far.get(m.id) ?? 0) > Date.now()) continue;
      far.set(m.id, Infinity);
      void serve(m.id).finally(() => far.set(m.id, Date.now() + 5000));
    }
  };
  window.setInterval(() => void round().catch(() => {}), 5000);
  void round().catch(() => {});
}
