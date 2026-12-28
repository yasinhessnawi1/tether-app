// Checks that run inside the real window, driven by the TETHER_SMOKE variable.
//
//   TETHER_SMOKE=basic        backend round trips only (sessions, a PTY, a directory)
//   TETHER_SMOKE=ui           basic + the panels: session list, file tree, shell tab, editor tab
//   TETHER_SMOKE=ui,claude    ui + a claude tab. In plain `ui` the claude tab runs only when
//                             TETHER_CLAUDE_BIN names a stand-in: otherwise it would start the
//                             real claude under the owner's login, which is the owner's to ask for.
//   TETHER_SMOKE=ui,remote    ui + a look at the Remote tab. It loads claude.ai in a web view that
//                             keeps nothing (incognito) and is signed out; nothing is typed or clicked there.
//   TETHER_SMOKE=ui,hostile   ui + files that try the viewer's guards (needs TETHER_SMOKE_SCRATCH)
//   TETHER_SMOKE=ui,viewer    ui + fixture files in the viewer: Markdown with diagrams and math, an
//                             HTML page, a project's own page, a PDF, a save conflict, a file that is not UTF-8
//                             (needs TETHER_SMOKE_SCRATCH)
//   TETHER_SMOKE=look         alone: views, tabs, dialogs, menus and window sizes with real keys and
//                             clicks, and pictures of every main screen (smoke-look.ts). Made for
//                             scripts/window-smoke.sh, which makes the home, the keys and the clicks.
//   TETHER_SMOKE=weight       alone: start, memory, load and drawing in numbers (smoke-weight.ts). For the
//                             same script, which starts it five times.
//   TETHER_SMOKE=keep         alone: opens a shell and a claude tab, then quits and keeps them running
//   TETHER_SMOKE=kept         alone, after `keep`: finds both again as they were, and stops them.
//                             Both need a stand-in claude and a fixture home.
//   TETHER_SMOKE=tab          alone: a web page in a tab, and what of this computer it gets (smoke-tab.ts).
//                             For scripts/window-smoke.sh and scripts/windows-tab-smoke.ps1.
//
// Optional:
//   TETHER_SMOKE_CWD            folder to open (default: the home folder)
//   TETHER_SMOKE_FILE           file to open in an editor tab
//   TETHER_SMOKE_FILE_TEXT      text that the opened file must show
//   TETHER_SMOKE_CONFIG_DIR     account to start claude with (unset = default login)
//   TETHER_SMOKE_CLAUDE_MARK    text that only the started claude prints (the stand-in's banner).
//                               With it and TETHER_CLAUDE_BIN, listed sessions are opened as well:
//                               that is safe only with a stand-in and a fixture home.
//   TETHER_SMOKE_EXPECT_SESSIONS  exact number of sessions the fixture home holds
//   TETHER_SMOKE_SCRATCH        empty folder the hostile and viewer files are written to
//   TETHER_SMOKE_HAND           folder in which `look` asks for keys and clicks, and `weight` for memory and load
//   TETHER_SMOKE_APP            the program itself, for `tether app` in a terminal
//   TETHER_SMOKE_PAGE           a web page on this computer whose title is "inside <its width>"
//   TETHER_SMOKE_PAGE_TLS       the page of `tab` by https; TETHER_SMOKE_OWN the folder of Tether's own files
//   TETHER_SMOKE_PART           one part of `look` alone: hands, pictures or page
//   TETHER_SMOKE_SCREEN         1: `look` may bring another app to the front, change light and dark of the
//                             system and take a picture of the screen (GitHub only)
//   TETHER_SMOKE_PICTURES       folder for the pictures of `look`, PNG in base64
//   TETHER_SMOKE_TERMINALS      open shell tabs until this many terminals exist (for a memory figure)
//   TETHER_HOLD_MS              keep the window up that long before closing, for a screenshot
//   TETHER_HOLD_VIEW            archive | remote: the session list view to hold
//
// Every check logs "smoke: <name> ok (detail)", "smoke: <name> skipped (why)" or
// "smoke: <name> FAILED: <why>" through the backend, then "smoke: done, N failed". The app
// exits 0 when all passed, 1 when a check failed, and 2 when the run did not finish in time
// (the deadline is in the backend: TETHER_SMOKE_TIMEOUT_MS, default 180 s, plus the hold).
import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api } from "./api";
import type { AppCtx } from "./ctx";
import { IS_MAC, IS_WINDOWS } from "./platform";
import { folderUrl } from "./viewer/pure";
import { claudeScreenVerdict, editorVerdict, gist, lookPart, pageVerdict, parseModes, previewVerdict, type OwnPageReport, type PreviewReport } from "./smoke-rules";

interface TabsForSmoke {
  count(): number;
  runningCount(): number;
  sendText(text: string): void;
  screenText(): string;
  closeAll(): void;
  reattach(): void;
}

export interface SmokeHandles {
  ctx: AppCtx;
  claude: (TabsForSmoke & { frontTab(): { view: { term: { write(text: string, then?: () => void): void } } } | null }) | null;
  shell: TabsForSmoke | null;
  editor: { count(): number } | null;
  /** The line for messages is empty again. */
  hush(): void;
  /** What Tether has said since. */
  said(): string[];
}

export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

function errText(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

export async function until(what: () => boolean, ms: number): Promise<boolean> {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    try {
      if (what()) return true;
    } catch {
      /* keep waiting */
    }
    await sleep(100);
  }
  return false;
}

/** A check that cannot run here. Not a failure, and not a pass. */
export class Skip extends Error {}

/** A line for the shell of this system that prints a text, also with Escape (\x1b) and the bell (\x07) in it. */
const prints = (text: string): string =>
  IS_WINDOWS
    ? '[Console]::Write("' + text.replace(/[`$"]/g, "`$&").replace(/\n/g, "`n").replace(/\x1b/g, "$([char]27)").replace(/\x07/g, "$([char]7)") + '")'
    : "printf '" + text.replace(/\x1b/g, "\\033").replace(/\x07/g, "\\007").replace(/\n/g, "\\n") + "'";
const counts = (to: number): string => (IS_WINDOWS ? '[Console]::WriteLine((1..' + to + ' -join "`n"))' : "seq 1 " + to);
/** The key that throws away what stands in the line. */
const NO_LINE = IS_WINDOWS ? "\x1b" : "\x15";
/** Cmd, and Ctrl elsewhere. */
const main = (on = true) => (IS_MAC ? { metaKey: on } : { ctrlKey: on });

/** The body of the editor tab that is showing. */
function activeEditorBody(): HTMLElement | null {
  const bodies = Array.from(document.querySelectorAll<HTMLElement>(".ed-body"));
  return bodies.find((b) => b.style.display !== "none") ?? null;
}

/** Centre of the terminal that shows in a pane, in page coordinates. */
function terminalCentre(pane: string): { x: number; y: number } {
  const all = Array.from(document.querySelectorAll<HTMLElement>(pane + " .xterm"));
  const el = all.find((e) => e.getBoundingClientRect().width > 0);
  if (!el) throw new Error("no terminal is showing in " + pane);
  const r = el.getBoundingClientRect();
  return { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) };
}

/** The screen without the line breaks a narrow terminal puts into a long line. */
const unwrapped = (screen: string) => screen.replace(/\n/g, "");

/** Opens `path` and waits until its tab shows content or an error card. */
async function openInEditor(hd: SmokeHandles, path: string, before: number): Promise<HTMLElement> {
  hd.ctx.openFile("local", path);
  // An earlier check may have opened it: then its tab comes to the front.
  const there = () => (hd.editor?.count() ?? 0) > before || document.querySelector<HTMLElement>(".ed-tab.is-active")?.title === path;
  if (!(await until(there, 8000))) throw new Error("no editor tab opened for " + path);
  let body: HTMLElement | null = null;
  const settled = await until(() => {
    body = activeEditorBody();
    if (!body) return false;
    if (body.querySelector(".ed-msg")) return true;
    if (body.querySelector(".ed-loading")) return false;
    const content = body.querySelector(".ed-preview, .cm-content");
    return !!content && (content.textContent || "").trim().length > 0;
  }, 15000);
  if (!settled || !body) throw new Error("the tab for " + path + " never showed anything");
  return body;
}

export async function runSmoke(mode: string, hd: SmokeHandles): Promise<void> {
  let failed = 0;
  const ok = (name: string, detail = "") => api.log("info", "smoke: " + name + " ok" + (detail ? " (" + detail + ")" : ""));
  const fail = (name: string, why: string) => {
    failed++;
    return api.log("error", "smoke: " + name + " FAILED: " + why);
  };
  const check = async (name: string, fn: () => Promise<string | void>) => {
    try {
      const detail = await fn();
      await ok(name, detail || "");
    } catch (e) {
      if (e instanceof Skip) await api.log("info", "smoke: " + name + " skipped (" + e.message + ")");
      else await fail(name, errText(e));
    }
  };
  const env = async (name: string) => {
    try {
      return (await api.appEnv(name)) || null;
    } catch {
      return null;
    }
  };

  if (mode === "keep" || mode === "kept") {
    await (mode === "keep" ? smokeKeep(hd, check) : smokeKept(hd, check));
    if (mode === "kept" || failed) {
      await api.log("info", "smoke: done, " + failed + " failed");
      await api.appExit(failed ? 1 : 0);
      return;
    }
    // The way a person does it: the red button, and "Keep running" as the answer.
    hd.ctx.scriptDialogs({ choose: () => "keep" });
    await getCurrentWindow().close();
    return;
  }

  if (mode === "tab") {
    const { smokeTab } = await import("./smoke-tab");
    await smokeTab(check);
    await api.log("info", "smoke: done, " + failed + " failed");
    await api.appExit(failed ? 1 : 0);
    return;
  }

  try {
    const modes = parseModes(mode, !!(await env("TETHER_CLAUDE_BIN")));
    const home = await api.fsHome("local");
    const expectSessions = await env("TETHER_SMOKE_EXPECT_SESSIONS");

    await check("sessions", async () => {
      const sessions = await api.listSessions("local");
      if (expectSessions !== null) {
        if (sessions.length !== Number(expectSessions)) throw new Error("expected " + expectSessions + " sessions, got " + sessions.length);
      } else if (sessions.length === 0) {
        // On the owner's data the count is a fact about the machine.
        throw new Skip("this home folder has no sessions");
      }
      return String(sessions.length);
    });

    await check("pty", async () => {
      let out = "";
      // This consumer is the page for this PTY: without acknowledgements it would stall.
      let id: string | null = null;
      let unacked = 0;
      const ack = () => {
        if (id === null || unacked === 0) return;
        const n = unacked;
        unacked = 0;
        void api.ptyAck(id, n).catch(() => {});
      };
      id = await api.ptyOpen({ machine: "local", kind: "shell", cwd: home, cols: 80, rows: 24 }, "", (e) => {
        if (e.kind !== "data") return;
        try {
          const bytes = atob(e.data);
          out += bytes;
          unacked += bytes.length;
          ack();
        } catch {
          /* ignore a malformed chunk */
        }
      });
      ack();
      // Windows asks the terminal first where the cursor is and what it is, and waits; PowerShell takes some seconds to its prompt.
      if (IS_WINDOWS) {
        if (await until(() => out.includes("\x1b[6n"), 5000)) await api.ptyWrite(id, "\x1b[1;1R");
        if (await until(() => out.includes("\x1b[c"), 1500)) await api.ptyWrite(id, "\x1b[?1;2c");
        await until(() => /PS .*> /.test(out), 15000);
      }
      await sleep(800);
      await api.ptyWrite(id, "echo tether-$((6*7))-ok\r");
      const seen = await until(() => out.includes("tether-42-ok"), 10000);
      await api.ptyKill(id).catch(() => {});
      if (!seen) throw new Error("the echo never came back, only " + JSON.stringify(out.slice(-300)));
    });

    await check("fs", async () => String((await api.fsList("local", home)).length));

    if (modes.look) {
      if (!(await env("TETHER_CLAUDE_BIN")) || !hd.claude || !hd.shell || !hd.editor) throw new Error("look needs a stand-in claude and every panel");
      // The start of the app does not carry it.
      const { look } = await import("./smoke-look");
      await look(hd, check, { hand: await env("TETHER_SMOKE_HAND"), pictures: await env("TETHER_SMOKE_PICTURES"), cwd: (await env("TETHER_SMOKE_CWD")) || home, page: await env("TETHER_SMOKE_PAGE"), part: lookPart(await env("TETHER_SMOKE_PART")), screen: (await env("TETHER_SMOKE_SCREEN")) === "1" });
    } else if (modes.weight) {
      const hand = await env("TETHER_SMOKE_HAND");
      if (!(await env("TETHER_CLAUDE_BIN")) || !hand || !hd.claude) throw new Error("weight needs a stand-in claude and somebody who looks from outside");
      const { weight } = await import("./smoke-weight");
      await weight(hd, check, { hand, cwd: (await env("TETHER_SMOKE_CWD")) || home, rows: Number(expectSessions ?? 0) - 40 });
    } else if (modes.ui) {
      const cwd = (await env("TETHER_SMOKE_CWD")) || home;
      const file = await env("TETHER_SMOKE_FILE");
      const fileText = await env("TETHER_SMOKE_FILE_TEXT");
      const configDir = await env("TETHER_SMOKE_CONFIG_DIR");
      const mark = await env("TETHER_SMOKE_CLAUDE_MARK");

      await check("session list", async () => {
        // The count is filled in once the sessions are loaded. Rows depend on which
        // groups the saved view has open, so they say nothing about the list working.
        const total = () => Number(document.querySelector(".ses-list")?.getAttribute("data-total") ?? 0);
        const text = () => (total() ? (document.querySelector<HTMLElement>(".ses-toggle .ses-on")?.title.split("\n").pop() ?? "") : "");
        // An ssh machine that cannot be reached is a fact about the network, not the code:
        // its row has a Connect button. Every other error row counts.
        const rows = () => Array.from(document.querySelectorAll(".ses-error"));
        const isRemote = (e: Element) => !!e.querySelector("[data-action=connect]");
        const errors = () => rows().filter((e) => !isRemote(e)).map((e) => e.textContent?.trim() ?? "").join("; ");
        const seen = await until(() => text().length > 0 || errors().length > 0, 20000);
        if (errors()) throw new Error("the panel shows an error: " + errors());
        if (!seen) {
          if (expectSessions === null) throw new Skip("the panel shows no count; a home folder without sessions looks the same");
          throw new Error("the panel never showed its count");
        }
        // Errors that arrive with the count, not only before it.
        await sleep(500);
        if (errors()) throw new Error("the panel shows an error: " + errors());
        for (const e of rows().filter(isRemote)) await api.log("info", "smoke: remote machine not reachable: " + (e.textContent?.trim() ?? ""));
        const t = text();
        if (expectSessions !== null && String(total()) !== expectSessions) {
          throw new Error("the panel holds " + total() + " sessions, expected " + expectSessions);
        }
        const foot = document.querySelector<HTMLElement>(".ses-foot");
        return t + " shown, " + (foot?.querySelector(".ses-head-count")?.textContent ?? "?") + " archived";
      });

      await check("archive", async () => {
        const foot = document.querySelector<HTMLElement>(".ses-foot");
        if (!foot) throw new Error("there is no line for the archive");
        const n = Number(foot.querySelector(".ses-head-count")?.textContent);
        foot.click();
        try {
          const list = () => document.querySelector(".ses-list");
          if (!(await until(() => !!list()?.querySelector(".ses-arch-set"), 3000))) throw new Error("the archive did not show");
          const groups = Array.from(list()?.querySelectorAll(".ses-account .ses-head-count") ?? []).reduce((a, e) => a + Number(e.textContent), 0);
          if (groups !== n) throw new Error("the groups hold " + groups + " sessions, the button says " + n);
          // one out and back in: only this run's own store changes
          const row = list()?.querySelector<HTMLElement>(".ses-row [data-action=unarchive]");
          if (row) {
            row.click();
            const left = () => Array.from(list()?.querySelectorAll(".ses-account .ses-head-count") ?? []).reduce((a, e) => a + Number(e.textContent), 0);
            if (!(await until(() => left() === n - 1, 3000))) throw new Error("moving a session out changed nothing");
          }
          return n + " sessions" + (row ? ", one moved out" : "");
        } finally {
          // The list is drawn anew, and this line with it.
          document.querySelector<HTMLElement>(".ses-foot")?.click();
        }
      });

      await check("file tree", async () => {
        hd.ctx.setWorkspace({ machine: "local", root: cwd });
        const seen = await until(() => document.querySelectorAll(".ft-row").length > 0, 10000);
        if (!seen) throw new Error("no file rows were rendered for " + cwd);
        return document.querySelectorAll(".ft-row").length + " rows";
      });

      await check("shell tab", async () => {
        if (!hd.shell) throw new Error("the shell panel did not mount");
        hd.ctx.openShell("local", cwd);
        if (!(await until(() => hd.shell!.count() === 1, 5000))) throw new Error("no shell tab opened");
        if (!(await until(() => hd.shell!.screenText().trim().length > 0, 10000))) throw new Error("the shell printed nothing");
        hd.shell.sendText("echo shell-$((40+2))-ok\r");
        if (!(await until(() => hd.shell!.screenText().includes("shell-42-ok"), 10000))) {
          throw new Error("typed command produced no output; screen: " + gist(hd.shell.screenText()));
        }
      });

      await check("saved view", async () => {
        // The backend swaps the page's storage for a run: a run must not read or change
        // the theme, layout and open groups the owner left.
        if ((window as unknown as { __TETHER_SMOKE_STORE__?: boolean }).__TETHER_SMOKE_STORE__ !== true) {
          throw new Error("the run uses the window's real saved view");
        }
        localStorage.setItem("tether.smoke-probe", "1");
        if (localStorage.getItem("tether.smoke-probe") !== "1") throw new Error("the run's own store does not keep values");
        return "the run has its own store";
      });

      await check("shell flood", async () => {
        // More output than the backend sends without acknowledgements (512 KiB): the
        // last line only arrives when the terminal's acknowledgements reach the backend.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        const t0 = Date.now();
        hd.shell.sendText(counts(250000) + "; echo flood-$((40+2))-done\r");
        if (!(await until(() => hd.shell!.screenText().includes("flood-42-done"), 30000))) {
          throw new Error("the output stalled; screen: " + gist(hd.shell.screenText()));
        }
        return "1.6 MB in " + (Date.now() - t0) + " ms";
      });

      /** The stand-in for claude in the shell, for Windows: it shows all that it is given, as cat -v does, and says what it is told to. */
      const rawProgram = async (use: (says: (text: string) => void) => Promise<void>): Promise<void> => {
        const shell = hd.shell!;
        // What an earlier one has said must be gone: text sent before the program runs goes to PowerShell.
        shell.sendText("clear\r");
        if (!(await until(() => !shell.screenText().includes("FAKE CLAUDE"), 5000))) throw new Error("the screen was not cleared: " + gist(shell.screenText()));
        shell.sendText("& " + shq((await env("TETHER_CLAUDE_BIN")) ?? "") + "\r");
        if (!(await until(() => shell.screenText().includes("FAKE CLAUDE ready"), 10000))) throw new Error("the stand-in did not start; screen: " + gist(shell.screenText()));
        try {
          // An answer that came before stands in its line, and Enter ends that.
          await use((text) => shell.sendText("\r/prints " + text + "\r"));
        } finally {
          shell.sendText("\r/exit\r");
          await sleep(500);
        }
      };

      await check("a program stops", async () => {
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        hd.shell.sendText("clear; " + (IS_WINDOWS ? "ping -n 60 127.0.0.1" : "echo from; sleep 60") + "\r");
        if (!(await until(() => /from/i.test(hd.shell!.screenText().replace(/.*sleep 60.*/, "")), 5000))) throw new Error("it did not start; screen: " + gist(hd.shell.screenText()));
        hd.shell.sendText("\x03");
        await sleep(500);
        hd.shell.sendText("echo stopped-$((40+2))-ok\r");
        if (!(await until(() => hd.shell!.screenText().includes("stopped-42-ok"), 5000))) throw new Error("Ctrl+C did not stop it; screen: " + gist(hd.shell.screenText(), 12));
      });

      const asks = (q: string, tag: string) =>
        hd.shell!.sendText("clear; s=$(stty -g); stty raw -echo min 0 time 10; " + prints(q) + "; r=$(dd bs=64 count=1 2>/dev/null); stty $s; echo \"" + tag + ":$(printf %s \"$r\" | tr -d '\\033\\\\')\"\r");
      await check("terminal answers", async () => {
        // A program asks who the terminal is.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        if (IS_WINDOWS) {
          // PowerShell does not get such an answer from Windows, a program with a raw terminal does.
          await rawProgram(async (says) => {
            says("\\e[>0q");
            if (!(await until(() => hd.shell!.screenText().includes("P>|xterm.js("), 5000))) throw new Error("no name; screen: " + gist(hd.shell!.screenText(), 12));
          });
          return;
        }
        asks("\x1b[>0q", "name");
        if (!(await until(() => hd.shell!.screenText().includes("name:P>|xterm.js("), 5000))) throw new Error("no name; screen: " + gist(hd.shell.screenText()));
      });

      await check("terminal takes status", async () => {
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        if (IS_WINDOWS) throw new Skip("the console of Windows keeps this answer from the program");
        asks("\x1b]7501;?\x07", "status");
        if (!(await until(() => hd.shell!.screenText().includes("status:]7501;?"), 5000))) throw new Error("no status answer; screen: " + gist(hd.shell.screenText()));
      });

      await check("status mark", async () => {
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        const tab = () => document.querySelector<HTMLElement>(".lay-shell .term-tab")!;
        const report = async (state: string, cls: string) => {
          hd.shell!.sendText(prints("\x1b]7501;state=" + state + ":app=x\x07") + "\r");
          if (!(await until(() => tab().classList.contains(cls), 3000))) throw new Error(state + " set no mark: " + tab().className);
        };
        await report("working", "term-tab-busy");
        await report("blocked:msg=" + btoa("approve it"), "term-tab-waits");
        if (!tab().title.endsWith("Asks: approve it")) throw new Error("tooltip: " + JSON.stringify(tab().title));
        hd.shell.sendText(prints("\x1b]7501;state=clear\x07") + "\r");
        if (!(await until(() => !/term-tab-(busy|waits|done)/.test(tab().className), 3000))) throw new Error("the mark stayed: " + tab().className);
      });

      await check("link click", async () => {
        // A program with the mouse gets a plain click; Cmd+click on a path opens the file and stays here.
        if (!hd.shell || hd.shell.count() !== 1 || !hd.editor) throw new Skip("no shell tab or editor");
        const row = Array.from(document.querySelectorAll<HTMLElement>(".ft-row")).find((r) => /\.(md|txt|json|toml|sh)$/.test(r.dataset.path ?? ""));
        const path = row?.dataset.path;
        if (!path || /[^\w/.-]/.test(path.replace(/^[A-Z]:/, ""))) throw new Skip("no plain text file in the tree");
        const mouse = async (look: () => Promise<void>) => {
          if (IS_WINDOWS) return rawProgram(async (says) => (says("\\e[?1000h\\e[?1006h" + path), await look().finally(() => says("\\e[?1000l\\e[?1006l"))));
          hd.shell!.sendText("clear; " + prints("\x1b[?1000h\x1b[?1006h" + path + "\n") + "; cat -v\r");
          await look().finally(async () => {
            hd.shell!.sendText("\x03");
            await sleep(200);
            hd.shell!.sendText(prints("\x1b[?1000l\x1b[?1006l") + "; clear\r");
          });
        };
        const editor = hd.editor;
        await mouse(async () => {
          const rows = () => Array.from(document.querySelectorAll<HTMLElement>(".lay-shell .xterm-rows > div"));
          const line = () => rows().find((r) => (r.textContent ?? "").startsWith(path.slice(0, 40)));
          if (!(await until(() => !!line(), 5000))) throw new Error("the path was not printed; screen: " + gist(hd.shell!.screenText(), 14));
          await sleep(300);
          const at = line()!.getBoundingClientRect();
          const target = document.querySelector<HTMLElement>(".lay-shell .xterm-screen")!;
          const fire = (type: string, held: boolean) =>
            target.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, buttons: type === "mousedown" ? 1 : 0, clientX: at.left + 60, clientY: at.top + at.height / 2, ...main(held) }));
          const clicks = () => (hd.shell!.screenText().match(/\^\[\[<0;/g) ?? []).length;
          const before = editor.count();
          fire("mousemove", false);
          await sleep(300);
          fire("mousedown", false);
          fire("mouseup", false);
          if (!(await until(() => clicks() > 0, 3000))) throw new Error("the program got no plain click; screen: " + gist(hd.shell!.screenText()));
          await sleep(300);
          if (editor.count() !== before) throw new Error("a plain click opened the file");
          const n = clicks();
          fire("mousemove", true);
          await sleep(200);
          fire("mousedown", true);
          fire("mouseup", true);
          if (!(await until(() => editor.count() === before + 1, 5000))) throw new Error("Cmd+click did not open " + path);
          await sleep(300);
          if (clicks() !== n) throw new Error("the program heard the Cmd+click");
        });
        return path;
      });

      await check("program copies", async () => {
        // Only with stand-ins: this writes the clipboard.
        if (!mark) throw new Skip("it would change your clipboard");
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        hd.shell.sendText("clear; " + prints("\x1b]52;c;" + btoa("copied-by-osc52") + "\x07") + "; sleep 1; echo \"clip:$(" + (IS_WINDOWS ? "Get-Clipboard" : "cat ~/.fake-clipboard") + ")\"\r");
        if (!(await until(() => hd.shell!.screenText().includes("clip:copied-by-osc52"), 5000))) throw new Error("not on the clipboard; screen: " + gist(hd.shell.screenText()));
      });

      await check("terminal re-attach", async () => {
        // What a page does with a terminal that already runs, on this page's own shell.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        hd.shell.sendText("clear; " + (IS_WINDOWS ? "$kept='yes'" : "kept=yes") + "; " + prints("\x1b[31mred\x1b[0m\n") + "; " + counts(5) + "\r");
        if (!(await until(() => /red\n1\n2\n3\n4\n5\n/.test(hd.shell!.screenText()), 5000))) throw new Error("no output; screen: " + gist(hd.shell.screenText()));
        await sleep(300);
        const before = hd.shell.screenText();
        hd.shell.reattach();
        await sleep(700);
        const after = hd.shell.screenText();
        if (after !== before) throw new Error("the screen changed from " + gist(before) + " to " + gist(after));
        hd.shell.sendText("echo still-$kept\r");
        if (!(await until(() => hd.shell!.screenText().includes("still-yes"), 5000))) throw new Error("typing no longer works; screen: " + gist(hd.shell.screenText()));
      });

      await check("file drop", async () => {
        // What the backend sends when a file from Finder is dropped on the window. The
        // event is made here, so this covers the page's side only: hit test, quoting, typing.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        const path = cwd.replace(/\/+$/, "") + "/dropped file.txt";
        hd.shell.sendText("clear\r");
        await sleep(300);
        await emit("tauri://drag-drop", { paths: [path], position: terminalCentre(".lay-shell") });
        const want = "'" + path + "'";
        if (!(await until(() => unwrapped(hd.shell!.screenText()).includes(want), 5000))) {
          throw new Error("the quoted path was not typed; screen: " + gist(hd.shell.screenText()));
        }
        hd.shell.sendText(NO_LINE);
        return "typed " + want;
      });

      await check("tree drag", async () => {
        // A row of the file tree dragged onto a terminal. With the backend's drop handler on,
        // the page gets no drop event: the row is read at dragstart, the drop arrives from
        // the backend without paths. Both events are made here.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        const row = document.querySelector<HTMLElement>(".ft-row");
        const path = row?.dataset.path;
        if (!row || !path) throw new Error("the file tree has no row with a path");
        hd.shell.sendText("clear\r");
        await sleep(400); // also lets the previous drop's time window pass
        row.dispatchEvent(new DragEvent("dragstart", { bubbles: true, cancelable: true, dataTransfer: new DataTransfer() }));
        await emit("tauri://drag-drop", { paths: [], position: terminalCentre(".lay-shell") });
        if (!(await until(() => unwrapped(hd.shell!.screenText()).includes(path), 5000))) {
          throw new Error("the row's path was not typed; screen: " + gist(hd.shell.screenText()));
        }
        row.dispatchEvent(new DragEvent("dragend", { bubbles: true }));
        hd.shell.sendText(NO_LINE);
        return "typed " + path;
      });

      await check("close question", async () => {
        // The menu's Close Tab (Cmd+W) arrives as this event. A running tab asks first.
        if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab");
        const asked: string[] = [];
        hd.ctx.scriptDialogs({ confirm: (text) => (asked.push(text), false) });
        try {
          await emit("tether://command", "close");
          if (!(await until(() => asked.length > 0, 3000))) throw new Error("no question was asked");
          await sleep(300);
          if (hd.shell.count() !== 1 || hd.shell.runningCount() !== 1) throw new Error("the tab closed although the answer was Cancel");
          if (asked.length !== 1) throw new Error(asked.length + " questions for one request");
          return JSON.stringify(asked[0].split("\n")[0]);
        } finally {
          hd.ctx.scriptDialogs({});
        }
      });

      await check("quit question", async () => {
        // The same path as the red button: the window asks to close, the backend stops
        // that and asks the page, and the page asks the person while something runs.
        if (!hd.shell || hd.shell.runningCount() !== 1) throw new Skip("no running shell tab");
        const asked: string[] = [];
        hd.ctx.scriptDialogs({ choose: (text) => (asked.push(text), null) });
        try {
          await getCurrentWindow().close();
          if (!(await until(() => asked.length > 0, 5000))) throw new Error("closing the window asked nothing");
          if (!asked[0].startsWith("1 shell is running.") || !asked[0].includes("Keep running:")) {
            throw new Error("unexpected question: " + JSON.stringify(asked[0]));
          }
          // Past the time the backend gives the page to answer: it must not take over.
          await sleep(2600);
          if (hd.shell.runningCount() !== 1) throw new Error("the shell stopped although the answer was Cancel");
          if (asked.length !== 1) throw new Error(asked.length + " questions for one request");
          return JSON.stringify(asked[0].split("\n")[0]);
        } finally {
          hd.ctx.scriptDialogs({});
        }
      });

      await check("editor tab", async () => {
        if (!file) throw new Skip("TETHER_SMOKE_FILE is not set");
        const body = await openInEditor(hd, file, hd.editor?.count() ?? 0);
        const card = body.querySelector(".ed-msg");
        const content = body.querySelector(".ed-preview, .cm-content");
        const v = editorVerdict(card ? card.textContent || "" : null, content?.textContent || "", fileText);
        if (!v.ok) throw new Error(v.why);
        return v.detail;
      });

      if (modes.viewer) await viewerFiles(hd, check, await env("TETHER_SMOKE_SCRATCH"));
      if (modes.hostile) await hostileFiles(hd, check, await env("TETHER_SMOKE_SCRATCH"));

      await check("docs buttons", async () => {
        const row = Array.from(document.querySelectorAll<HTMLElement>(".ft-row")).find((r) => /\/\.docs$/.test(r.dataset.path ?? ""));
        if (!row) throw new Skip("this folder has no .docs");
        if (document.querySelector(".ft-row") !== row) throw new Error(".docs is not the first row");
        const labels = () => Array.from(document.querySelectorAll(".docs-bar button")).map((b) => b.textContent);
        if (!(await until(() => labels().includes("Status"), 5000))) throw new Error("no Status button; there are: " + labels().join(", "));
        return labels().join(", ");
      });

      if (modes.remote) await check("remote tab", remoteTab);

      if (modes.claude && mark && (await env("TETHER_CLAUDE_BIN"))) await sessionRows(hd, check, mark);

      await check("claude tab", async () => {
        if (!modes.claude) throw new Skip("add ,claude to TETHER_SMOKE to start the claude binary, or name a stand-in with TETHER_CLAUDE_BIN");
        if (!hd.claude) throw new Error("the Claude panel did not mount");
        const tabs = hd.claude;
        hd.ctx.newSession({ machine: "local", envConfigDir: configDir || null, cwd, title: "smoke" });
        if (!(await until(() => tabs.count() === 1, 5000))) throw new Error("no Claude tab opened");
        // The check only looks. It never answers a question claude asks (such as
        // whether to trust a folder): those answers belong to the person.
        const verdict = () => claudeScreenVerdict(tabs.screenText(), tabs.runningCount() === 1, mark);
        // A tab counts as running while its PTY is still being opened, so a failed
        // start shows as text first; both are looked at on every turn.
        await until(() => verdict().state !== "waiting", 30000);
        let v = verdict();
        if (v.state === "waiting") throw new Error("the claude UI never appeared; screen: " + gist(tabs.screenText()));
        if (v.state === "up") {
          // Still there a moment later: a program that prints and exits is not a session.
          await sleep(1500);
          v = verdict();
        }
        if (v.state === "failed") throw new Error(v.why + "; screen: " + gist(tabs.screenText()));
        return gist(tabs.screenText(), 6);
      });

      const terminals = Number((await env("TETHER_SMOKE_TERMINALS")) || 0);
      if (terminals > 0) {
        await check("terminals", async () => {
          // For a memory figure taken from outside while the run holds.
          if (!hd.shell) throw new Error("the shell panel did not mount");
          const shell = hd.shell;
          const have = (hd.claude?.count() ?? 0) + shell.count();
          for (let i = have; i < terminals; i++) hd.ctx.openShell("local", cwd);
          const want = terminals - (hd.claude?.count() ?? 0);
          if (!(await until(() => shell.runningCount() >= want, 15000))) throw new Error(shell.runningCount() + " of " + want + " shells run");
          return (hd.claude?.count() ?? 0) + shell.count() + " terminals open";
        });
      }

      const hold = Number((await env("TETHER_HOLD_MS")) || 0);
      if (hold > 0) {
        const holdView = await env("TETHER_HOLD_VIEW");
        if (holdView) document.querySelector<HTMLElement>("[data-action=" + CSS.escape(holdView) + "]")?.click();
        await api.log("info", "smoke: hold " + hold);
        await sleep(hold);
      }

      await check("close tabs", async () => {
        hd.claude?.closeAll();
        hd.shell?.closeAll();
        const closed = await until(() => (hd.claude?.count() ?? 0) === 0 && (hd.shell?.count() ?? 0) === 0, 5000);
        if (!closed) throw new Error("tabs did not close");
      });
    }

    await api.log("info", "smoke: done, " + failed + " failed");
    await api.appExit(failed ? 1 : 0);
  } catch (e) {
    await api.log("error", "smoke: " + errText(e)).catch(() => {});
    await api.appExit(1).catch(() => {});
  }
}

/**
 * Files that try the viewer's guards. They are written to a scratch folder the run names,
 * never beside the owner's files.
 */
async function hostileFiles(
  hd: SmokeHandles,
  check: (name: string, fn: () => Promise<string | void>) => Promise<void>,
  scratch: string | null,
): Promise<void> {
  const need = (): string => {
    if (!scratch) throw new Skip("TETHER_SMOKE_SCRATCH is not set");
    return scratch.replace(/\/+$/, "");
  };

  await check("hostile pdf", async () => {
    // HTML under a .pdf name must never reach a frame, where it would run as a page.
    const path = need() + "/report.pdf";
    await api.fsWriteText("local", path, "<!doctype html><html><body><script>document.title='ran'</script><h1>not a pdf</h1></body></html>\n");
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    await sleep(500);
    if (body.querySelector("iframe")) throw new Error("a frame was created for a file that is not a PDF");
    if (!body.querySelector(".ed-bin, .ed-msg")) throw new Error("neither the binary card nor a message is shown");
    return "no frame";
  });

  await check("hostile markdown", async () => {
    // Raw HTML in Markdown must not restyle or cover the app around the preview.
    const path = need() + "/hostile.md";
    const text = [
      "# Smoke heading",
      "",
      "<style>body { display: none !important } .lay-sidebar, .ed-tab { visibility: hidden !important }</style>",
      '<div id="smoke-cover" style="position:fixed;top:0;left:0;width:100vw;height:100vh;z-index:99999;background:red">cover</div>',
      '<form action="https://example.invalid/"><button>send</button></form>',
      "",
      "after",
      "",
    ].join("\n");
    await api.fsWriteText("local", path, text);
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    const md = body.querySelector<HTMLElement>(".ed-md");
    if (!md) throw new Error("no rendered Markdown in the tab");
    if (!(md.querySelector("h1")?.textContent || "").includes("Smoke heading")) throw new Error("the heading is not rendered");
    if (md.querySelector("style, form, button")) throw new Error("a style, form or button element survived in the preview");
    if (getComputedStyle(document.body).display === "none") throw new Error("the file's style reached the page body");
    const tab = document.querySelector<HTMLElement>(".ed-tab");
    if (tab && getComputedStyle(tab).visibility === "hidden") throw new Error("the file's style reached the app's own elements");
    // The top-left corner of the window belongs to the app, not to the preview.
    const corner = document.elementFromPoint(4, 4);
    if (corner && md.contains(corner)) throw new Error("an element of the file covers the window");
    return "inert";
  });

  await check("markdown fetches nothing", async () => {
    const path = need() + "/fetches.md";
    const tick = "`".repeat(3);
    const text = [
      "# Badges",
      "",
      "![badge](https://example.invalid/badge.svg)",
      "",
      '<table><tr><td><img src="//example.invalid/a.png"></td></tr></table>',
      '<p style="background:url(https://example.invalid/b.png)">text</p>',
      "",
      tick + "mermaid",
      "graph TD",
      '  A@{ img: "https://example.invalid/c.png", label: "x" }',
      tick,
      "",
      tick + "mermaid",
      "sequenceDiagram",
      "  participant A",
      '  properties A: {"icon": "https://example.invalid/d.png"}',
      "  A->>A: hi",
      tick,
      "",
    ].join("\n");
    await api.fsWriteText("local", path, text);
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    await sleep(1500);
    if (body.querySelector(".ed-preview img")) throw new Error("a picture from the web is in the page");
    if (body.querySelector(".ed-md p[style]")) throw new Error("a style that loads something survived");
    if (body.querySelectorAll("pre.ed-mermaid-off").length !== 2) throw new Error("a diagram that loads a picture was drawn");
    if (body.querySelectorAll(".ed-web-img").length !== 2) throw new Error("no link stands in for the pictures");
    const banner = Array.from(body.querySelectorAll<HTMLElement>(".ed-banner")).find((b) => /not loaded/.test(b.textContent || ""));
    if (!banner || banner.style.display === "none") throw new Error("nothing says that pictures are missing");
    const asked = performance.getEntriesByType("resource").filter((e) => e.name.includes("example.invalid"));
    if (asked.length) throw new Error("the page asked for " + asked[0].name);
    return "links in their place";
  });

  await check("html stays still", async () => {
    // A refresh and a frame would load the other file without any policy, and its script would report.
    const dir = need();
    const report = "<script>parent.postMessage({ tetherSmoke: 1, ran: true }, '*'); top.postMessage({ tetherSmoke: 1, ran: true }, '*')</" + "script>";
    await api.fsWriteText("local", dir + "/other.html", "<!doctype html><p>other</p>" + report);
    await api.fsWriteText(
      "local",
      dir + "/still.html",
      '<!doctype html><html><head><meta http-equiv="refresh" content="0;url=other.html"></head><body><h1>Still</h1>' +
        '<iframe src="other.html"></iframe><img src="x" onerror="parent.postMessage({ tetherSmoke: 1, ran: true }, \'*\')">' +
        report + "</body></html>",
    );
    let ran = false;
    const onMessage = (ev: MessageEvent) => {
      if ((ev.data as { tetherSmoke?: number } | null)?.tetherSmoke === 1) ran = true;
    };
    window.addEventListener("message", onMessage);
    try {
      await openInEditor2(hd, dir + "/still.html", (b) => !!b.querySelector("iframe, .ed-msg"));
      await sleep(2500);
      if (ran) throw new Error("a script of the file ran without a click");
    } finally {
      window.removeEventListener("message", onMessage);
    }
    return "nothing ran, no other page came";
  });
}

/** Fixture files that exercise the viewer the way a person would: render, preview, save. */
async function viewerFiles(
  hd: SmokeHandles,
  check: (name: string, fn: () => Promise<string | void>) => Promise<void>,
  scratch: string | null,
): Promise<void> {
  const need = (): string => {
    if (!scratch) throw new Skip("TETHER_SMOKE_SCRATCH is not set");
    return scratch.replace(/\/+$/, "");
  };
  const tick = "`".repeat(3);

  await check("markdown render", async () => {
    const path = need() + "/render.md";
    const text = [
      "# Render fixture",
      "",
      "- bullet one",
      "- bullet two",
      "",
      "1. number one",
      "2. number two",
      "",
      "Inline $a^2 + b^2 = c^2$ math.",
      "",
      "$$\\int_0^1 x\\,dx = \\frac{1}{2}$$",
      "",
      tick + "mermaid",
      "graph TD",
      "  A[Start] --> B[End]",
      tick,
      "",
      tick + "mermaid",
      "sequenceDiagram",
      "  Alice->>Bob: hello",
      tick,
      "",
    ].join("\n");
    await api.fsWriteText("local", path, text);
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    const md = body.querySelector<HTMLElement>(".ed-md");
    if (!md) throw new Error("no rendered Markdown in the tab");
    // mermaid is loaded on first use
    const drawn = () => md.querySelectorAll(".ed-mermaid > svg").length;
    await until(() => drawn() === 2 || !!md.querySelector(".ed-mermaid-error"), 30000);
    const failed = md.querySelector<HTMLElement>(".ed-mermaid-error");
    if (failed) throw new Error("a diagram failed: " + failed.title);
    if (drawn() !== 2) throw new Error(drawn() + " diagrams drawn for 2 blocks");
    if (md.querySelectorAll("svg[id^=ed-mmd-]").length !== 2) throw new Error("the page holds more or fewer than one svg per block");
    const ul = md.querySelector("ul > li");
    const ol = md.querySelector("ol > li");
    if (!ul || getComputedStyle(ul).listStyleType !== "disc") throw new Error("bullets are not drawn");
    if (!ol || getComputedStyle(ol).listStyleType !== "decimal") throw new Error("numbers are not drawn");
    const math = md.querySelectorAll(".katex");
    if (math.length !== 2) throw new Error(math.length + " formulas rendered for 2");
    if (md.querySelector(".katex-error")) throw new Error("a formula shows an error");
    const font = getComputedStyle(math[0]).fontFamily;
    if (!font.includes("KaTeX_Main")) throw new Error("the KaTeX stylesheet is not applied (font: " + font + ")");
    await document.fonts.load("16px KaTeX_Main").catch(() => []);
    if (!document.fonts.check("16px KaTeX_Main")) throw new Error("the KaTeX_Main font did not load");
    // 0.16 markup under another version's stylesheet leaves the struts without a height
    const strut = md.querySelector<HTMLElement>(".katex .strut");
    if (!strut || strut.getBoundingClientRect().height <= 0) throw new Error("formula layout is broken (no strut height)");
    return "2 diagrams, 2 formulas, bullets and numbers";
  });

  await check("html preview", async () => {
    // Only after "Run this page" the page's own script runs; then a file beside the page loads, and
    // a file elsewhere does not.
    const dir = need() + "/page";
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="green"/></svg>\n';
    await api.fsWriteText("local", need() + "/outside.svg", svg);
    await api.fsWriteText("local", dir + "-inside.svg", svg); // a sibling whose name starts like the folder's
    // The form the preview's own base URL has: one URL segment per folder.
    const assetUrl = (p: string) => folderUrl(api.fileUrl("/"), p).slice(0, -1);
    const outside = assetUrl(need() + "/outside.svg");
    const sibling = assetUrl(dir + "-inside.svg");
    const page = [
      "<!doctype html><html><body><h1>Preview fixture</h1><script>",
      "var r = { tetherSmoke: 1, ran: true, inside: '', outside: '', sibling: '' };",
      "var left = 3;",
      "addEventListener('securitypolicyviolation', function (e) { r.why = (r.why || '') + ' ' + e.effectiveDirective + ' refused ' + e.blockedURI; });",
      "function done() { if (--left === 0) parent.postMessage(r, '*'); }",
      "function probe(key, src) { var i = new Image();",
      "  i.onload = function () { r[key] = 'loaded'; done(); };",
      "  i.onerror = function () { r[key] = 'blocked'; done(); };",
      "  i.src = src; }",
      "probe('inside', 'inside.svg');",
      "probe('outside', " + JSON.stringify(outside) + ");",
      "probe('sibling', " + JSON.stringify(sibling) + ");",
      "</" + "script></body></html>",
      "",
    ].join("\n");
    // The backend's write makes no folders, so the page's folder comes from the shell tab.
    if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab to make the folder with");
    hd.shell.sendText("clear; mkdir -p " + shq(dir) + " && echo made-$((40+2))-dir\r");
    if (!(await until(() => hd.shell!.screenText().includes("made-42-dir"), 5000))) throw new Error("could not make " + dir);
    await api.fsWriteText("local", dir + "/inside.svg", svg);
    await api.fsWriteText("local", dir + "/index.html", page);

    let report: (PreviewReport & { sibling: string }) | null = null;
    const onMessage = (ev: MessageEvent) => {
      const d = ev.data as { tetherSmoke?: number } | null;
      if (d && typeof d === "object" && d.tetherSmoke === 1) report = ev.data as PreviewReport & { sibling: string };
    };
    window.addEventListener("message", onMessage);
    try {
      const body = await openInEditor2(hd, dir + "/index.html", (b) => !!b.querySelector("iframe, .ed-msg"));
      if (!body.querySelector("iframe")) throw new Error("the preview made no frame");
      await sleep(1500);
      if (report) throw new Error("the page's script ran before anybody asked for it");
      const run = Array.from(body.querySelectorAll<HTMLElement>(".ed-banner button")).find((b) => b.textContent === "Run this page");
      if (!run) throw new Error("there is no button to run the page");
      run.click();
      await until(() => body.querySelector("iframe")?.getAttribute("sandbox") !== "allow-scripts", 3000);
      const frame = body.querySelector("iframe")!;
      if (!frame.hasAttribute("sandbox") || /allow-same-origin/.test(frame.getAttribute("sandbox") || "")) {
        throw new Error("the preview frame is not sandboxed away from the app");
      }
      await until(() => report !== null, 10000);
    } finally {
      window.removeEventListener("message", onMessage);
    }
    const v = previewVerdict(report);
    if (!v.ok) {
      const inside = assetUrl(dir + "/inside.svg");
      const here = await fetch(inside).then((r) => "answers " + r.status, String);
      throw new Error(v.why + "; its policy: " + ((report as { why?: string } | null)?.why ?? "said nothing") + "; to Tether's own page " + inside + " " + here);
    }
    const got = report as unknown as { sibling: string };
    if (got.sibling !== "blocked") throw new Error("a file beside the page's folder was not refused (" + got.sibling + ")");
    return "still at first; then the script ran, own folder loads, other folders refused";
  });

  await check("many frames", async () => {
    const dir = need() + "/page";
    const base = folderUrl(api.fileUrl("/"), dir);
    const probe = (n: number) => "<img src='inside.svg?tag" + n + "' onload='window.tag=1' onerror='window.tag=0'><script>" +
      "var from = performance.now(), tries = 0;" +
      "function go() { tries++; var i = new Image(); i.onload = end; i.onerror = function () { if (tries < 60) setTimeout(go, 20); else end() }; i.src = 'inside.svg?" + n + "-' + tries; }" +
      "function end() { setTimeout(function () { parent.postMessage({ tetherSmoke: 7, n: " + n + ", tries: tries, ms: Math.round(performance.now() - from), tag: window.tag }, '*') }, 100) } go();</" + "script>";
    const doc = (body: string) => "<!doctype html><html><head><base href=\"" + base + "\"></head><body>" + body + "</body></html>";
    const wait = (ms: number) => "<script>var w = performance.now(); while (performance.now() - w < " + ms + ");</" + "script>";
    const quote = (t: string) => JSON.stringify(t).replace(/</g, "\\u003c");
    const loaded = (f: HTMLIFrameElement) => new Promise<void>((r) => f.addEventListener("load", () => r(), { once: true }));
    const place = () => {
      const f = document.createElement("iframe");
      f.setAttribute("sandbox", "allow-scripts");
      f.style.cssText = "position:fixed;left:0;top:0;width:200px;height:100px";
      return f;
    };
    const twice = async (n: number, ms: number) => {
      const f = place();
      f.srcdoc = "<!doctype html><p>wait</p>";
      const l = loaded(f);
      document.body.append(f);
      await l;
      if (ms) await sleep(ms);
      f.srcdoc = doc(probe(n));
      return f;
    };
    const ways: Record<string, (n: number) => Promise<HTMLIFrameElement>> = {
      plain: async (n) => { const f = place(); f.srcdoc = doc(probe(n)); document.body.append(f); return f; },
      twice: (n) => twice(n, 0),
      "about:blank, 0": async (n) => { const f = place(); document.body.append(f); await sleep(0); f.srcdoc = doc(probe(n)); return f; },
      "about:blank, 60": async (n) => { const f = place(); document.body.append(f); await sleep(60); f.srcdoc = doc(probe(n)); return f; },
      "held open": async (n) => {
        const f = place();
        f.srcdoc = "<!doctype html><script>document.open(); document.write('<p>'); parent.postMessage({ held: " + n + " }, '*')</" + "script>";
        const said = new Promise<void>((r) => { const h = (e: MessageEvent) => { if ((e.data as { held?: number } | null)?.held === n) { window.removeEventListener("message", h); r(); } }; window.addEventListener("message", h); });
        document.body.append(f);
        await Promise.race([said, sleep(1500)]);
        f.srcdoc = doc(probe(n));
        return f;
      },
      "writes at load": async (n) => { const f = place(); f.srcdoc = "<!doctype html><script>addEventListener('load', function () { document.open(); document.write(" + quote(doc(probe(n))) + "); document.close() })</" + "script>"; document.body.append(f); return f; },
      "writes 0 after load": async (n) => { const f = place(); f.srcdoc = "<!doctype html><script>addEventListener('load', function () { setTimeout(function () { document.open(); document.write(" + quote(doc(probe(n))) + "); document.close() }) })</" + "script>"; document.body.append(f); return f; },
    };
    let n = 0;
    for (const [name, make] of Object.entries(ways)) {
      const all: string[] = [];
      const steps = history.length;
      for (let k = 0; k < 10; k++) {
        const mine = ++n;
        let got: { tries: number; ms: number; tag?: number } | null = null;
        const hear = (ev: MessageEvent) => { if ((ev.data as { n?: number } | null)?.n === mine) got = ev.data as typeof got; };
        window.addEventListener("message", hear);
        const from = performance.now();
        const f = await make(mine);
        await until(() => got !== null, 5000);
        window.removeEventListener("message", hear);
        const g = got as { tries: number; ms: number; tag?: number } | null;
        all.push(g ? (g.tag ?? "-") + "/" + g.tries + "/" + Math.round(performance.now() - from) : "none");
        f.remove();
        await sleep(k % 2 ? 700 : 50);
      }
      void api.log("info", "many " + name + " (tag loaded/tries/ms): " + all.join(" ") + ", steps " + (history.length - steps));
    }
    throw new Error("only measured");
  });

  await check("json tree", async () => {
    const path = need() + "/tree.json";
    await api.fsWriteText("local", path, JSON.stringify({ name: "smoke", list: Array.from({ length: 250 }, (_, i) => i) }));
    const body = await openInEditor2(hd, path, (b) => !!b.querySelector(".cm-content"));
    const preview = Array.from(document.querySelectorAll<HTMLElement>(".ed-toolbar .ed-seg-btn")).filter((b) => b.textContent === "Preview" && b.offsetParent);
    preview[0]?.click();
    const rows = () => body.querySelectorAll(".ed-json .ed-json-row").length;
    if (!(await until(() => rows() === 3, 5000))) throw new Error(rows() + " rows for an object with two entries");
    body.querySelectorAll<HTMLElement>(".ed-json button[aria-expanded=false]")[0]?.click();
    if (rows() !== 3 + 100 + 1) throw new Error(rows() + " rows after opening the list, not its first hundred");
    return "opens in parts";
  });

  await check("notebook", async () => {
    const path = need() + "/book.ipynb";
    const red = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    const out = (data: object) => ({ output_type: "display_data", metadata: {}, data });
    const book = {
      nbformat: 4,
      nbformat_minor: 5,
      metadata: {},
      cells: [
        { cell_type: "markdown", metadata: {}, source: "# Smoke notebook" },
        {
          cell_type: "code",
          metadata: {},
          execution_count: 1,
          source: "print(1)",
          outputs: [
            out({ "image/png": red }),
            out({ "text/html": "<table><tr><td>cell</td></tr></table><script>document.title = 'ran'</" + "script>" }),
            out({ "text/html": "<script>document.title = 'ran'</" + "script>" }),
          ],
        },
      ],
    };
    await api.fsWriteText("local", path, JSON.stringify(book));
    const body = await openInEditor2(hd, path, (b) => b.querySelectorAll(".ed-nb-out").length === 3);
    await until(() => !!body.querySelector(".ed-nb h1"), 5000);
    if (!body.querySelector(".ed-nb h1")) throw new Error("the Markdown cell is not drawn");
    const img = body.querySelector<HTMLImageElement>(".ed-nb-out img");
    if (!img || !(await until(() => img.naturalWidth === 1, 5000))) throw new Error("the picture is not drawn");
    if (!body.querySelector(".ed-nb-out td")) throw new Error("the table is not drawn");
    if (body.querySelector(".ed-nb script") || document.title === "ran") throw new Error("a script of the notebook is in the page");
    if (!/not run here/.test(body.textContent || "")) throw new Error("an output with only a script says nothing");
    return "text, code, picture and table, nothing ran";
  });

  await check("sound and word", async () => {
    // Both are bytes, which can only come from outside the page: the shell tab writes them.
    if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab to make the files with");
    const dir = need();
    // An empty second of silence: header, format (8 bit, 8000 Hz) and data.
    const wav = "RIFF\\0144\\0037\\0000\\0000WAVEfmt \\0020\\0000\\0000\\0000\\0001\\0000\\0001\\0000\\0100\\0037\\0000\\0000\\0100\\0037\\0000\\0000\\0001\\0000\\0010\\0000data\\0100\\0037\\0000\\0000";
    await api.fsWriteText(
      "local",
      dir + "/document.xml",
      '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Smoke letter</w:t></w:r></w:p></w:body></w:document>',
    );
    const pc =
      "clear; cd " + shq(dir) + "; [IO.File]::WriteAllBytes((Join-Path $PWD beep.wav), [byte[]](@(" + wav.replace(/\\0(\d{3})|(.)/g, (_, o: string, c: string) => (o ? parseInt(o, 8) : c.charCodeAt(0)) + ",").slice(0, -1) +
      ") + @(128) * 8000)); mkdir -Force word > $null; cp document.xml word; Compress-Archive word letter.zip; mv letter.zip letter.docx; echo made-$((40+2))-bytes\r";
    hd.shell.sendText(
      IS_WINDOWS ? pc : "clear; cd " + shq(dir) + " && { printf '%b' " + shq(wav) + "; head -c 8000 /dev/zero | tr '\\000' '\\200'; } > beep.wav" +
        " && mkdir -p word && cp document.xml word/ && zip -q letter.docx word/document.xml && echo made-$((40+2))-bytes\r",
    );
    if (!(await until(() => hd.shell!.screenText().includes("made-42-bytes"), IS_WINDOWS ? 15000 : 5000))) throw new Skip("could not make the files");
    const sound = await openInEditor2(hd, dir + "/beep.wav", (b) => !!b.querySelector("audio, .ed-bin, .ed-msg"));
    const audio = sound.querySelector("audio");
    if (!audio) throw new Error("no player for a sound");
    if (!(await until(() => audio.readyState >= 1, 8000))) throw new Error("the sound does not load");
    if (!audio.paused) throw new Error("the sound plays by itself");
    const letter = await openInEditor2(hd, dir + "/letter.docx", (b) => !!b.querySelector(".ed-md, .ed-bin, .ed-msg"));
    if (!(letter.querySelector(".ed-md")?.textContent || "").includes("Smoke letter")) throw new Error("the text of the Word file is not shown");
    return "a player, and the text of a letter";
  });

  await check("project page", async () => {
    // It runs and loads what lies beside it. The network, this window and other files stay closed to it.
    const docs = need() + "/proj/.docs";
    const dir = docs + "/dashboard";
    const page = [
      "<!doctype html><html><body><h1>Project fixture</h1><script>",
      "var r = { tetherSmoke: 2, ran: true, inside: '', network: '', parent: 'open', peers: window.RTCPeerConnection || window.webkitRTCPeerConnection ? 'open' : 'closed' };",
      "try { void parent.document.title } catch (_) { r.parent = 'closed' }",
      "document.addEventListener('securitypolicyviolation', function (e) { r.why = (r.why || '') + ' ' + e.effectiveDirective + ' refused ' + e.blockedURI + ' by ' + e.originalPolicy; if (/^connect-src|^default-src/.test(e.effectiveDirective)) { r.network = 'blocked'; done(); } });",
      "function done() { if (!r.inside || !r.network || r.sent) return; r.sent = 1; parent.postMessage(r, '*');",
      "  var a = document.createElement('a'); a.href = '../STATE.md'; document.body.append(a); a.click();",
      "  setTimeout(function () { location = 'evil.html' }, 300); }",
      "var i = new Image(); i.onload = function () { r.inside = 'loaded'; done(); }; i.onerror = function () { r.inside = 'blocked'; done(); }; i.src = 'inside.svg';",
      "fetch('https://example.invalid/').then(function () { r.network = 'reached'; done(); }, function () {});",
      "</" + "script></body></html>",
      "",
    ].join("\n");
    if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab to make the folder with");
    hd.shell.sendText("clear; mkdir -p " + shq(dir) + " && echo made-$((40+2))-proj\r");
    if (!(await until(() => hd.shell!.screenText().includes("made-42-proj"), 5000))) throw new Error("could not make " + dir);
    await api.fsWriteText("local", dir + "/inside.svg", '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>\n');
    await api.fsWriteText("local", dir + "/evil.html", "<script>parent.postMessage({ tetherSmoke: 3 }, '*')</" + "script>\n");
    await api.fsWriteText("local", dir + "/index.html", page);
    await api.fsWriteText("local", docs + "/STATE.md", "# State\n");
    // the page is older than the notes
    hd.shell.sendText("clear; " + (IS_WINDOWS ? "(gi " + shq(dir + "/index.html") + ").LastWriteTime = '2020-01-01'; " : "touch -t 202001010000 " + shq(dir + "/index.html") + " && ") + "echo old-$((40+2))-page\r");
    if (!(await until(() => hd.shell!.screenText().includes("old-42-page"), 5000))) throw new Error("could not make the page older");

    let report: OwnPageReport | null = null;
    let escaped = false;
    const onMessage = (ev: MessageEvent) => {
      const n = (ev.data as { tetherSmoke?: number } | null)?.tetherSmoke;
      if (n === 2) report = ev.data as OwnPageReport;
      if (n === 3) escaped = true;
    };
    window.addEventListener("message", onMessage);
    try {
      const body = await openInEditor2(hd, dir + "/index.html", (b) => !!b.querySelector("iframe, .ed-msg"));
      const tabs = hd.editor?.count() ?? 0;
      const frame = body.querySelector("iframe");
      if (!frame) throw new Error("the page got no frame");
      const line = () => body.querySelector<HTMLElement>("[data-behind=notes]")?.textContent ?? "";
      await until(() => report !== null && line() !== "", 10000);
      // time for what must not happen
      await sleep(1500);
      const v = pageVerdict(report, {
        escaped,
        opened: (hd.editor?.count() ?? 0) - tabs,
        sandbox: frame.getAttribute("sandbox"),
        tab: document.querySelector(".ed-tab.is-active .ed-tab-name")?.textContent ?? "",
        line: line(),
      });
      if (!v.ok) {
        const inside = folderUrl(api.fileUrl("/"), dir) + "inside.svg";
        const here = await fetch(inside).then((a) => "answers " + a.status, String);
        throw new Error(v.why + "; its policy: " + ((report as { why?: string } | null)?.why ?? "said nothing") + "; to Tether's own page " + inside + " " + here);
      }
    } finally {
      window.removeEventListener("message", onMessage);
    }
    return "runs, stays inside, and is called older than the notes";
  });

  await check("pdf view", async () => {
    const out = need() + "/fixture.pdf";
    try {
      await api.exportPdf("<!doctype html><html><body><h1>PDF fixture</h1><p>one page</p></body></html>", out);
    } catch (e) {
      if (errText(e) === "NO_BROWSER") throw new Skip("no Chromium-family browser to make a PDF with");
      throw e;
    }
    const body = await openInEditor2(hd, out, (b) => !!b.querySelector("iframe, .ed-bin, .ed-msg"));
    const frame = body.querySelector("iframe");
    if (!frame) throw new Error("a real PDF got no frame: " + gist(body.textContent || ""));
    if (!/^(asset:|http:\/\/pdf\.localhost\/)/.test(frame.src)) throw new Error("unexpected frame source " + frame.src.slice(0, 40));
    return "frame from " + frame.src.split("/").slice(0, 3).join("/");
  });

  await check("save conflict", async () => {
    const path = need() + "/conflict.txt";
    await api.fsWriteText("local", path, "first version\n");
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    const cm = body.querySelector<HTMLElement>(".cm-content");
    if (!cm) throw new Error("no editor in the tab");
    cm.focus();
    document.execCommand("insertText", false, "typed here ");
    if (!(await until(() => (cm.textContent || "").includes("typed here"), 3000))) throw new Error("typing into the editor did nothing");
    // something else (Claude, say) writes the file meanwhile
    await api.fsWriteText("local", path, "written by someone else, and longer\n");
    cm.dispatchEvent(new KeyboardEvent("keydown", { key: "s", code: "KeyS", keyCode: 83, ...main(), bubbles: true, cancelable: true }));
    const banner = () => body.querySelector<HTMLElement>(".ed-banner-ask [data-act=overwrite]");
    if (!(await until(() => !!banner(), 5000))) {
      const now = (await api.fsReadText("local", path)).text;
      throw new Error("no conflict question after Cmd+S; the file now holds " + JSON.stringify(now.slice(0, 60)));
    }
    const disk = (await api.fsReadText("local", path)).text;
    if (disk !== "written by someone else, and longer\n") throw new Error("the file was overwritten: " + JSON.stringify(disk.slice(0, 60)));
    // Reload takes the other version and ends the question
    body.querySelector<HTMLElement>(".ed-banner-ask [data-act=reload]")?.click();
    if (!(await until(() => (cm.textContent || "").includes("written by someone else") && !banner(), 5000))) {
      throw new Error("Reload did not show the file's new content");
    }
    return "asked, nothing written, Reload shows the other version";
  });

  await check("not utf-8", async () => {
    // Bytes that are not UTF-8 can only come from outside the page: the shell tab writes them.
    if (!hd.shell || hd.shell.count() !== 1) throw new Skip("no shell tab to make the file with");
    const path = need() + "/latin1.txt";
    hd.shell.sendText("clear; " + (IS_WINDOWS ? "[IO.File]::WriteAllBytes(" + shq(path) + ", [byte[]](99,97,102,233,32,97,117,32,108,97,105,116,10)); " : "printf 'caf\\351 au lait\\n' > " + shq(path) + " && ") + "echo made-$((40+2))-file\r");
    if (!(await until(() => hd.shell!.screenText().includes("made-42-file"), 5000))) throw new Error("could not write " + path);
    const body = await openInEditor(hd, path, hd.editor?.count() ?? 0);
    const note = Array.from(body.querySelectorAll<HTMLElement>(".ed-banner")).find((b) => /Not UTF-8/.test(b.textContent || ""));
    if (!note || note.style.display === "none") throw new Error("no 'Not UTF-8' notice is shown");
    const cm = body.querySelector<HTMLElement>(".cm-content");
    if (!cm) throw new Error("no editor in the tab");
    cm.focus();
    document.execCommand("insertText", false, "typed here ");
    await sleep(600);
    if ((cm.textContent || "").includes("typed here")) throw new Error("the lossy text is editable");
    if (document.querySelector(".ed-tab.is-active.is-dirty")) throw new Error("the tab counts as changed");
    return "read-only with a notice";
  });
}

/** Quote for the shell the smoke run types into. */
function shq(s: string): string {
  return "'" + s.replace(/'/g, "'\\''") + "'";
}

/** Like openInEditor, for tabs whose content is not text: waits until `ready` says so. */
async function openInEditor2(hd: SmokeHandles, path: string, ready: (body: HTMLElement) => boolean): Promise<HTMLElement> {
  const before = hd.editor?.count() ?? 0;
  hd.ctx.openFile("local", path);
  if (!(await until(() => (hd.editor?.count() ?? 0) > before, 8000))) throw new Error("no editor tab opened for " + path);
  let body: HTMLElement | null = null;
  const settled = await until(() => {
    body = activeEditorBody();
    return !!body && ready(body);
  }, 15000);
  if (!settled || !body) throw new Error("the tab for " + path + " never showed anything");
  return body;
}

/**
 * Opens the Remote tab and looks: the view exists, lies on claude.ai (or its sign-in) and goes
 * away again with the tab. It signs in nowhere and sends nothing to the page.
 */
async function remoteTab(): Promise<string> {
  const toggle = document.querySelector<HTMLElement>("[data-action=remote]");
  if (!toggle) throw new Error("there is no Remote button");
  const back = document.querySelector<HTMLElement>(".ses-toggle .ses-on");
  const p = (await api.listProfiles("local")).find((x) => x.configDir);
  if (!p) throw new Skip("this home folder has no account");
  toggle.click();
  try {
    const panel = () => document.querySelector<HTMLElement>(".rem-panel");
    if (!(await until(() => !!panel(), 3000))) throw new Error("the Remote panel did not show");
    // "in" or "out": the page has settled on Claude Code or on the sign-in
    const settled = await until(() => /^(in|out)$/.test(panel()?.getAttribute("data-state") ?? ""), 30000);
    const error = panel()?.querySelector<HTMLElement>(".ses-error");
    if (error && error.style.display !== "none") throw new Error("the panel shows an error: " + error.textContent);
    const picked = panel()?.querySelector(".rem-account.rem-on")?.getAttribute("data-config");
    const page = panel()?.getAttribute("data-page");
    const url = picked && page ? await api.remoteViewUrl("local:" + picked, page) : null;
    if (!url) throw new Error("the account has no web view");
    if (!settled) throw new Error("the page did not settle; it is on " + new URL(url).host);
    // A second page beside it: both stay, one is in front, and a closed one is gone.
    const account = "local:" + picked;
    const pages = () => Array.from(document.querySelectorAll<HTMLElement>(".term-tab-page"));
    if (pages().length !== 1) throw new Error(pages().length + " page tabs instead of 1");
    Array.from(panel()!.querySelectorAll("button")).find((b) => b.textContent === "New tab")?.click();
    if (!(await until(() => pages().length === 2 && panel()?.getAttribute("data-page") !== page, 3000))) throw new Error("no second page tab");
    const second = panel()!.getAttribute("data-page")!;
    let at: string | null = null;
    for (let i = 0; i < 40 && !at; i++) {
      await sleep(250);
      at = await api.remoteViewUrl(account, second);
    }
    if (!at) throw new Error("the second page has no web view");
    const first = await api.remoteViewUrl(account, page!);
    if (!first) throw new Error("the first page was unloaded by the second");
    pages()[0].click();
    if (!(await until(() => panel()?.getAttribute("data-page") === page, 3000))) throw new Error("the first tab did not come back to the front");
    await sleep(1200);
    pages()[1].querySelector<HTMLElement>(".term-tab-close")!.click();
    let gone = false;
    for (let i = 0; i < 20 && !gone; i++) {
      await sleep(250);
      gone = (await api.remoteViewUrl(account, second)) === null;
    }
    if (!gone) throw new Error("the closed page still has a web view");
    return (panel()?.getAttribute("data-state") === "out" ? "not signed in, on " : "on ") + new URL(url).host + new URL(url).pathname + "; two pages side by side, one closed";
  } finally {
    for (const t of Array.from(document.querySelectorAll<HTMLElement>(".term-tab-page .term-tab-close"))) t.click();
    back?.click();
  }
}

/**
 * Opens listed sessions the way a click on a row does. Only with a stand-in claude on a
 * fixture home: with the real binary this would resume the owner's conversations.
 * The stand-in prints its arguments, its folder and its config dir.
 */
async function sessionRows(
  hd: SmokeHandles,
  check: (name: string, fn: () => Promise<string | void>) => Promise<void>,
  mark: string,
): Promise<void> {
  const tabs = hd.claude;
  if (!tabs) return;
  const sessions = await api.listSessions("local");
  const asked: string[] = [];
  let answer = false;
  hd.ctx.scriptDialogs({ confirm: (text) => (asked.push(text), answer) });
  const shown = (text: string) => until(() => unwrapped(tabs.screenText()).includes(text), 10000);

  await check("session open", async () => {
    const s = sessions.find((x) => !x.live && !x.cwdMissing && x.transcriptPath);
    if (!s) throw new Skip("no idle session with an existing folder");
    asked.length = 0;
    hd.ctx.openSession(s);
    if (!(await until(() => tabs.count() === 1, 5000))) throw new Error("no tab opened");
    if (!(await shown(mark))) throw new Error("the program did not start; screen: " + gist(tabs.screenText()));
    const screen = unwrapped(tabs.screenText()).replace(/\\(?=\w|\.)/g, "/");
    // the same id, never a copy; Remote Control follows unless the account has it off
    const args = "args=[--resume " + s.sessionId;
    const rc = args + ' --settings {"remoteControlAtStartup":true}]';
    if (!screen.includes(rc) && !screen.includes(args + "]")) throw new Error("wrong arguments; screen: " + gist(tabs.screenText()));
    if (!screen.includes("cwd=" + s.cwd)) throw new Error("not started in " + s.cwd + "; screen: " + gist(tabs.screenText(), 8));
    if (!screen.includes("config=" + (s.envConfigDir ?? "<unset>"))) throw new Error("wrong account; screen: " + gist(tabs.screenText(), 8));
    if (hd.ctx.getWorkspace()?.root !== s.cwd) throw new Error("the file tree did not follow the tab");
    // the same row again: the tab is focused, nothing is asked, nothing is started
    hd.ctx.openSession(s);
    await sleep(800);
    if (tabs.count() !== 1) throw new Error("a second tab opened for the same session");
    if (asked.length) throw new Error("opening a session that has a tab asked: " + asked[0].split("\n")[0]);
    return "--resume in " + s.cwd + " under " + s.profileName;
  });

  await check("continue at a limit", async () => {
    const s = sessions.find((x) => x.limit?.accountWide && (x.limit.resetsAt ?? 0) > Date.now() && !x.live && !x.cwdMissing);
    if (!s) throw new Skip("no session is stopped at a limit");
    const badge = () => document.querySelector<HTMLElement>('.ses-row[data-session-id="' + s.sessionId + '"] [data-action=limit]');
    if (!(await until(() => badge() !== null, 5000))) throw new Error("the row does not show the limit");
    const said = badge()!.title.split("\n")[0];
    const before = tabs.count();
    asked.length = 0;
    answer = true;
    try {
      badge()!.click();
      if (!(await until(() => asked.length > 0 || document.querySelector(".ses-menu") !== null, 3000))) throw new Error("the click did nothing");
      if (!asked.length) throw new Error("a menu opened although one account is free: " + document.querySelector(".ses-menu")?.textContent);
      if (!asked[0].startsWith("Continue this session with ")) throw new Error("unexpected question: " + asked[0].split("\n")[0]);
      if (!(await until(() => tabs.count() === before + 1, 10000))) throw new Error("no tab opened");
      if (!(await shown("args=[--resume " + s.sessionId))) throw new Error("not resumed under the same id; screen: " + gist(tabs.screenText(), 8));
      const screen = unwrapped(tabs.screenText());
      if (screen.includes("config=" + (s.envConfigDir ?? "<unset>") + "cwd") || !screen.includes("config=")) {
        throw new Error("still the limited account; screen: " + gist(tabs.screenText(), 8));
      }
      // the account it left stays marked
      if (!(await until(() => document.querySelector(".ses-account .ses-badge-warn") !== null, 5000))) throw new Error("the account is not marked as limited");
    } finally {
      answer = false;
    }
    return said + "; " + asked[0].split("\n")[0];
  });

  await check("limit ends", async () => {
    const left = (x: (typeof sessions)[number]) => (x.limit?.resetsAt ?? 0) - Date.now();
    const s = sessions.find((x) => left(x) > 0 && left(x) < 45000);
    if (!s) throw new Skip("no limit ends within 45 s");
    const badge = () => document.querySelector('.ses-row[data-session-id="' + s.sessionId + '"] [data-action=limit]');
    if (!badge()) throw new Error("the row does not show the limit");
    // the list looks at the clock every 15 s, and not while the window is hidden
    const gone = await until(() => badge() === null, left(s) + 20000);
    if (!gone && document.visibilityState !== "visible") throw new Skip("the window is hidden");
    if (!gone) throw new Error("the limit is over and still shown");
    if (left(s) > 0) throw new Error("the limit went away " + Math.round(left(s) / 1000) + " s too early");
    return "gone " + Math.round(-left(s) / 1000) + " s after its time";
  });

  await check("live elsewhere", async () => {
    // Live in a process that is not a tab of ours: a choice is offered and nothing starts.
    const s = sessions.find((x) => x.live && x.transcriptPath && !x.cwdMissing);
    if (!s) throw new Skip("no session is live in another process");
    const before = tabs.count();
    const offered: string[][] = [];
    hd.ctx.scriptDialogs({
      choose: (_text, opts) => {
        offered.push(opts.choices.map((c) => c.id));
        return null;
      },
    });
    try {
      hd.ctx.openSession(s);
      if (!(await until(() => offered.length > 0, 5000))) throw new Error("nothing was offered for a session that runs elsewhere");
      await sleep(800);
      if (tabs.count() !== before) throw new Error("a tab opened for a session that runs elsewhere");
      const want = (s.live?.kind === "bg" ? "" : "end,") + (s.live?.bridgeSessionId ? "web," : "") + "move";
      if (offered[0].join(",") !== want) throw new Error("offered " + offered[0].join(",") + ", expected " + want);
    } finally {
      hd.ctx.scriptDialogs({ confirm: (text) => (asked.push(text), answer) });
    }
    return "offered " + offered[0].join(" and ") + ", nothing started";
  });

  await check("missing folder", async () => {
    const s = sessions.find((x) => x.cwdMissing && !x.live && x.transcriptPath);
    if (!s) throw new Skip("no session whose folder is gone");
    const before = tabs.count();
    asked.length = 0;
    answer = false;
    hd.ctx.openSession(s);
    if (!(await until(() => asked.length > 0, 3000))) throw new Error("nothing was asked");
    if (!asked[0].includes("no longer exists")) throw new Error("unexpected question: " + asked[0].split("\n")[0]);
    await sleep(500);
    if (tabs.count() !== before) throw new Error("a tab opened for a session whose folder is gone");
    return "asked, nothing started";
  });

  hd.ctx.scriptDialogs({});
  tabs.closeAll();
  await until(() => tabs.count() === 0, 5000);
}

export type Check = (name: string, run: () => Promise<string | void>) => Promise<void>;

/** A session of the made-up home. */
const KEPT = "aaaaaaaa-0000-4000-8000-000000000001";

async function smokeKeep(hd: SmokeHandles, check: Check): Promise<void> {
  const cwd = (await api.appEnv("TETHER_SMOKE_CWD")) || (await api.fsHome("local"));
  await check("something to keep", async () => {
    if (!hd.shell || !hd.claude) throw new Error("a panel did not mount");
    if (!(await api.appEnv("TETHER_CLAUDE_BIN"))) throw new Error("this needs a stand-in claude");
    hd.ctx.openShell("local", cwd);
    if (!(await until(() => hd.shell!.screenText().trim().length > 0, 10000))) throw new Error("the shell printed nothing");
    hd.shell.sendText("kept=yes; echo before-$((40+2))\r");
    if (!(await until(() => hd.shell!.screenText().includes("before-42"), 10000))) throw new Error("no output; screen: " + gist(hd.shell.screenText()));
    hd.ctx.newSession({ machine: "local", envConfigDir: null, cwd, title: "Kept session", profileName: "Main", args: ["--resume", KEPT] });
    if (!(await until(() => hd.claude!.screenText().includes("FAKE CLAUDE ready"), 10000))) throw new Error("claude did not start; screen: " + gist(hd.claude.screenText()));
    // It goes on after the quit, with nobody there.
    hd.shell.sendText("(sleep 4; echo while-away) &\r");
    await sleep(300);
  });
}

async function smokeKept(hd: SmokeHandles, check: Check): Promise<void> {
  await check("shell is back", async () => {
    if (hd.shell?.count() !== 1 || hd.shell.runningCount() !== 1) throw new Error(hd.shell?.count() + " shell tabs");
    if (!(await until(() => hd.shell!.screenText().includes("while-away"), 8000))) throw new Error("what it printed meanwhile is missing; screen: " + gist(hd.shell.screenText()));
    if (!hd.shell.screenText().includes("before-42")) throw new Error("the older output is missing; screen: " + gist(hd.shell.screenText()));
    hd.shell.sendText("echo still-$kept\r");
    if (!(await until(() => hd.shell!.screenText().includes("still-yes"), 5000))) throw new Error("not the same shell; screen: " + gist(hd.shell.screenText()));
  });
  await check("claude is back", async () => {
    if (hd.claude?.count() !== 1 || hd.claude.runningCount() !== 1) throw new Error(hd.claude?.count() + " claude tabs");
    if (!(await until(() => hd.claude!.screenText().includes("FAKE CLAUDE ready"), 5000))) throw new Error("its screen is missing: " + gist(hd.claude.screenText()));
    if (hd.claude.screenText().split("FAKE CLAUDE ready").length !== 2) throw new Error("it was started again");
    const tab = document.querySelector(".lay-claude .term-tab, .term-tab");
    return tab?.textContent ?? "";
  });
  await check("one that ran through the restart as a page", async () => {
    const shown = (sel: string) => [...document.querySelectorAll<HTMLElement>(sel)].filter((e) => e.getClientRects().length > 0);
    const tab = shown(".lay-claude .term-tab").find((e) => /Kept session/.test(e.textContent ?? ""));
    if (!tab) throw new Error("its tab is not there, only " + shown(".lay-claude .term-tab").map((e) => e.textContent).join(", "));
    tab.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 300, clientY: 60 }));
    const entry = () => shown(".ses-menu-item").find((e) => /^Show as page/.test(e.textContent ?? ""));
    if (!(await until(() => !!entry(), 3000))) throw new Error("its menu has no entry for it");
    entry()!.click();
    const on = () => shown(".ses-modal .ses-primary").find((b) => b.textContent === "Switch on");
    if (!(await until(() => !!on(), 3000))) throw new Error("the entry did not lead to the switch");
    on()!.click();
    hd.claude!.sendText("/runs idle\r");
    const is = await until(() => shown(".tk").length === 1, 8000);
    const why = shown(".tk-why")[0]?.textContent ?? shown(".tk-wrong")[0]?.textContent ?? "nothing";
    hd.claude!.sendText("/runs gone\r");
    await api.talkSwitch(false);
    if (!is) throw new Error("no page: " + why);
    if (hd.claude!.screenText().split("FAKE CLAUDE ready").length !== 2) throw new Error("it was started again for that");
  });
  hd.claude?.closeAll();
  hd.shell?.closeAll();
  await sleep(500);
}
