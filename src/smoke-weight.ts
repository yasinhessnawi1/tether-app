// What the window costs: numbers for scripts/window-smoke.sh, which starts it five times on 400 made-up
// sessions and takes the middle one. A new look is measured with the same numbers before and after.
import { emit } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { api } from "./api";
import { type Check, type SmokeHandles, sleep, until } from "./smoke";

export interface WeightEnv { hand: string | null; cwd: string; rows: number }

const TABS = 10;
const LINES = 10_000;
const all = (sel: string): HTMLElement[] => Array.from(document.querySelectorAll<HTMLElement>(sel)).filter((e) => e.getClientRects().length > 0);
const frame = () => new Promise<number>((r) => requestAnimationFrame(() => r(performance.now())));
const middle = (some: number[]) => [...some].sort((a, b) => a - b)[Math.floor(some.length / 2)];

export async function weight(hd: SmokeHandles, check: Check, env: WeightEnv): Promise<void> {
  /** One line, so that the script finds the numbers: "smoke: weight <name> ok (<number> <unit>)". */
  const note = (name: string, run: () => Promise<[number, string]>) =>
    check("weight " + name, async () => {
      const [n, unit] = await run();
      if (!Number.isFinite(n)) throw new Error("no number");
      return (Math.round(n * 10) / 10).toString() + " " + unit;
    });
  let asked = 0;
  /** From outside the page: "<memory of the page in MB> <seconds of the processor, page and app>". */
  const outside = async (): Promise<[number, number]> => {
    const at = env.hand + "/" + String(++asked).padStart(4, "0");
    await api.fsWriteText("local", at + ".ask", "weight\n");
    let said: string | null = null;
    for (const end = Date.now() + 30_000; said === null && Date.now() < end; ) {
      await sleep(100);
      said = await api.fsReadText("local", at + ".end").then((t) => t.text, () => null);
    }
    const [mb, s] = (said ?? "").trim().split(/\s+/).map(Number);
    if (!(mb > 0) || !(s >= 0)) throw new Error("nobody could look from outside: " + said);
    return [mb, s];
  };

  await note("start", async () => [performance.getEntriesByName("ready")[0]?.startTime ?? NaN, "ms from the page's begin to ready"]);

  await check("weight sessions", async () => {
    const more = () => all(".ses-more").find((e) => /Show \d+ more/.test(e.textContent ?? ""));
    if (!(await until(() => all(".ses-row").length > 5, 20_000))) throw new Error("no list");
    for (let i = 0; more() && i < 10; i++) {
      more()!.click();
      await sleep(200);
    }
    const n = all(".ses-row").length;
    if (n < env.rows) throw new Error(n + " rows, not " + env.rows);
    return n + " rows";
  });

  await note("redraw", async () => {
    const took: number[] = [];
    for (let i = 0; i < 20; i++) {
      // Folds an account and opens it again: each draws the whole list anew, at once or in the next frame.
      const head = all(".ses-account").find((e) => /Studio/.test(e.textContent ?? ""))!;
      const a = performance.now();
      head.click();
      const b = performance.now();
      const [from, to] = await Promise.all([frame(), new Promise<number>((r) => requestAnimationFrame(() => requestAnimationFrame(() => (document.querySelector<HTMLElement>(".ses-list")!.offsetHeight, r(performance.now())))))]);
      if (i % 2) took.push(b - a + to - from);
    }
    return [middle(took), "ms for the list with 400 rows"];
  });

  // The number above goes in steps of a frame, and a little more work can cost a whole one. These do not.
  // The clock of the page knows whole ms only, so they are the mean of the middle half.
  const mean = (some: number[]) => [...some].sort((a, b) => a - b).slice(5, 15).reduce((a, b) => a + b, 0) / 10;
  const work: number[] = [], place: number[] = [], paint: number[] = [];
  for (let i = 0; i < 40; i++) {
    const head = all(".ses-account").find((e) => /Studio/.test(e.textContent ?? ""))!;
    const list = document.querySelector<HTMLElement>(".ses-list")!;
    const a = performance.now();
    head.click();
    const b = performance.now();
    list.offsetHeight;
    if (i % 2) work.push(b - a), place.push(performance.now() - b);
    const c = await frame();
    // What waits in the queue comes once the frame is drawn.
    await new Promise<void>((r) => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => r();
      port2.postMessage(0);
    });
    if (i % 2) paint.push(performance.now() - c);
    await frame();
  }
  await note("rows", async () => [mean(work), "ms to make the 400 rows"]);
  await note("places", async () => [mean(place), "ms to style them and find their places"]);
  await note("paint", async () => [mean(paint), "ms to draw them"]);

  await check("weight tabs", async () => {
    for (let i = 0; i < TABS; i++) hd.ctx.newSession({ machine: "local", envConfigDir: null, cwd: env.cwd, title: "Session " + i });
    if (!(await until(() => hd.claude!.count() === TABS && hd.claude!.runningCount() === TABS, 20_000))) throw new Error("the tabs did not start");
    await sleep(6000);
    return String(TABS);
  });

  await note("memory", async () => [(await outside())[0], "MB of the page, with 10 tabs"]);

  await note("load", async () => {
    const ids = (await api.ptyList()).map((p) => p.id);
    if (ids.length !== TABS) throw new Error(ids.length + " terminals");
    for (const id of ids) await api.ptyWrite(id, "\x1b]7501;state=working:app=x\x07\r");
    if (!(await until(() => all(".term-tab-busy").length > 5, 5000))) throw new Error("they do not say that they work");
    await sleep(1000);
    const [, a] = await outside();
    const from = performance.now();
    for (let i = 0; performance.now() - from < 15_000; i++) {
      for (const id of ids) await api.ptyWrite(id, "one more line of work " + i + "\r");
      await sleep(250);
    }
    const [, b] = await outside();
    return [((b - a) / (performance.now() - from)) * 100_000, "% of one processor while ten sessions work"];
  });

  await note("hidden", async () => {
    const ids = (await api.ptyList()).map((p) => p.id);
    let drawn = 0;
    const eye = new MutationObserver((some) => (drawn += some.length));
    const hidden = Array.from(document.querySelectorAll<HTMLElement>(".term-pane .xterm-rows")).filter((e) => !e.getClientRects().length);
    if (hidden.length < TABS - 1) throw new Error(hidden.length + " hidden terminals");
    for (const e of hidden) eye.observe(e, { subtree: true, childList: true });
    for (const id of ids) await api.ptyWrite(id, "written where nobody looks\r");
    await sleep(1500);
    eye.disconnect();
    // Shown again, a terminal has what came meanwhile.
    all(".term-tab").find((e) => /Session 0/.test(e.textContent ?? ""))!.click();
    if (!(await until(() => all(".term-pane .xterm-rows").some((e) => /written where nobody looks/.test(e.textContent ?? "")), 5000))) throw new Error("the terminal shown again is not up to date");
    return [drawn, "changes drawn in terminals that nobody sees"];
  });

  // The choice to correct weak colours in the light: what it costs, side by side in one page.
  const flood = async (ratio: number): Promise<number> => {
    const el = document.createElement("div");
    el.style.cssText = "position:fixed;left:300px;top:60px;width:900px;height:600px;z-index:99999;background:#fff";
    document.body.append(el);
    const t = new Terminal({ cols: 110, rows: 36, scrollback: 5000, fontSize: 13, fontFamily: "ui-monospace, Menlo, monospace", allowProposedApi: true, minimumContrastRatio: ratio, theme: { background: "#f8f9fb", foreground: "#1f2329" } });
    t.open(el);
    try {
      await frame();
      const part: string[] = [];
      for (let i = 0; i < LINES; i++) {
        let line = "";
        for (let c = 0; c < 10; c++) line += `\x1b[38;5;${(i * 7 + c * 23) % 256}mword${c} \x1b[${31 + (c % 7)}mcolour `;
        part.push(line + "\x1b[0m\r\n");
      }
      // Piece by piece as output comes, and each drawn: the time of reading and of drawing, without the waits for a frame.
      let took = 0;
      for (let i = 0; i < part.length; i += 100) {
        const a = performance.now();
        await new Promise<void>((r) => t.write(part.slice(i, i + 100).join(""), r));
        took += performance.now() - a;
        await frame();
        const from = frame();
        t.refresh(0, t.rows - 1);
        const to = frame().then(() => (el.offsetHeight, performance.now()));
        took += (await to) - (await from);
      }
      return took;
    } finally {
      t.dispose();
      el.remove();
    }
  };
  let plain = 0, corrected = 0;
  await note("lines", async () => {
    // The first one also pays for what both need. Then by turns, each as often as the other in either place.
    await flood(1);
    for (const ratio of [1, 4.5, 4.5, 1, 1, 4.5, 4.5, 1]) {
      const ms = await flood(ratio);
      if (ratio === 1) plain += ms / 4;
      else corrected += ms / 4;
    }
    return [plain, "ms for 10,000 coloured lines"];
  });
  await note("lines-corrected", async () => [corrected, "ms for the same with weak colours corrected"]);
  await note("correction", async () => [(corrected / plain - 1) * 100, "% more time for the correction"]);

  hd.claude!.closeAll();
  await until(() => hd.claude!.count() === 0, 5000);

  // Last, so that the numbers above are of a window without it: one long session, as a terminal and then as a page.
  const one = async (sel: string, words = ""): Promise<HTMLElement> => {
    const it = () => all(sel).find((e) => (e.textContent ?? "").includes(words));
    if (!(await until(() => !!it(), 10_000))) throw new Error("not on screen: " + sel + " " + words);
    return it()!;
  };
  await note("page", async () => {
    (await one(".ses-row", "Weigh the harvest")).click();
    if (!(await until(() => hd.claude!.screenText().includes("FAKE CLAUDE ready"), 10_000))) throw new Error("the session did not open");
    const lines: string[] = [];
    let before: string | null = null;
    for (let i = 0; i < 1000; i++) {
      for (const type of ["user", "assistant"]) {
        const uuid = type + "-" + i;
        const content = type === "user" ? "And row " + i + "?" : [{ type: "text", text: "Row **" + i + "** has `beans`.\n\n" + "It was weighed twice, and both were the same. ".repeat(80) }];
        lines.push(JSON.stringify({ type, uuid, parentUuid: before, timestamp: new Date().toISOString(), isSidechain: false, cwd: env.cwd, message: { role: type, content } }));
        before = uuid;
      }
    }
    await api.fsWriteText("local", env.hand + "/long.jsonl", lines.join("\n") + "\n");
    hd.claude!.sendText("/writes " + env.hand + "/long.jsonl\r");
    hd.claude!.sendText("/runs idle\r");
    await sleep(3000);
    const [without] = await outside();
    await emit("tether://command", "pages");
    (await one(".ses-modal .ses-primary", "Switch on")).click();
    if (!(await until(() => all(".tk-text").length > 20, 10_000))) throw new Error("the page did not come");
    await sleep(3000);
    const [mb, a] = await outside();
    const from = performance.now();
    await sleep(10_000);
    const [, b] = await outside();
    const rests = ((b - a) / (performance.now() - from)) * 100_000;
    return [mb - without, "MB more with a session of " + Math.round(lines.join("\n").length / 1e6) + " MB as a page, which takes " + rests.toFixed(1) + " % of one processor at rest"];
  });
  await note("load-page", async () => {
    for (let i = 1; i < TABS; i++) hd.ctx.newSession({ machine: "local", envConfigDir: null, cwd: env.cwd, title: "Session " + i });
    if (!(await until(() => hd.claude!.runningCount() === TABS, 20_000))) throw new Error("the tabs did not start");
    (await one(".term-tab", "Weigh the harvest")).click();
    if (!(await until(() => all(".tk-text").length > 20, 10_000))) throw new Error("the page is not in front");
    const ids = (await api.ptyList()).map((p) => p.id);
    await sleep(6000);
    const [, a] = await outside();
    const from = performance.now();
    for (let i = 0; performance.now() - from < 15_000; i++) {
      for (const id of ids) await api.ptyWrite(id, "one more line of work " + i + "\r");
      await sleep(250);
    }
    const [, b] = await outside();
    return [((b - a) / (performance.now() - from)) * 100_000, "% of one processor while ten sessions write, one of them as a page"];
  });
  // The next start begins without it.
  await api.talkSwitch(false);
  hd.claude!.closeAll();
  await until(() => hd.claude!.count() === 0, 5000);
}
