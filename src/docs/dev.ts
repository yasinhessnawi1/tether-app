import { api } from "../api";
import type { AppCtx } from "../ctx";
import { basename, h } from "../dom";
import { devServer, findPrompt, foundServer, guessServer, localPort, parseServers, type DevServer } from "./dev-pure";
import { openForm } from "./form";
import { answerFile } from "../idea/pure";
import { HERE } from "../platform";
import type { Entry } from "../ui/fit";

export const LS_DEV = "tether.project.dev";
const LOOK_MS = 4000;
const START_MS = 120_000;
const FIND_MS = 15 * 60_000;

const wait = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));
const servers = () => parseServers(localStorage.getItem(LS_DEV));

/** The site key of a project's pages: they share their sign-ins, with nobody else. */
export const siteOf = (root: string, machine = "local") => "project:" + machine + "|" + root;
const tabKey = (root: string) => "dev:" + root;

/** The Dev button of a project on this Mac: a dot that says whether the server answers, and a click that gets it going. */
export function mountDev(ctx: AppCtx): { button(root: string): Entry; /** The same without the button, for the settings. */ entry(root: string): Entry; stop(): void } {
  const starting = new Set<string>();
  const finding = new Set<string>();
  let timer = 0;
  let refresh: () => void = () => undefined;

  const isUp = async (s: DevServer): Promise<boolean> => {
    const port = s.url === null ? null : localPort(s.url);
    return port !== null && (await api.localPortOpen(port).catch(() => false));
  };

  const save = (root: string, s: DevServer | null) => {
    const { [root]: _, ...rest } = servers();
    localStorage.setItem(LS_DEV, JSON.stringify(s ? { ...rest, [root]: s } : rest));
    refresh();
    ctx.emit("choices-moved", undefined);
  };

  const openPage = (root: string, url: string) => ctx.emit("page-open", { configDir: "", name: basename(root), url, site: siteOf(root) });

  const start = async (root: string, s: DevServer) => {
    if (starting.has(root)) {
      ctx.toast("It is starting. Its output is in the terminal below.", "hint");
      return;
    }
    if (await isUp(s)) return openPage(root, s.url!);
    starting.add(root);
    refresh();
    try {
      // a tab of an earlier start is gone or stuck: nothing answers on its port
      ctx.closeShell(tabKey(root));
      ctx.openShell("local", root, s.command, tabKey(root));
      if (s.url === null) return;
      for (const end = Date.now() + START_MS; Date.now() < end; ) {
        await wait(700);
        if (!ctx.hasShell(tabKey(root))) return; // the person closed it
        if (await isUp(s)) return openPage(root, s.url);
      }
      ctx.toast("Nothing answers on " + s.url + " yet. The terminal below shows why; the address can be changed with a right-click on Dev.", "error");
    } finally {
      starting.delete(root);
      refresh();
    }
  };

  /** Closing the page stops the server Tether started for it, and no other. */
  ctx.on("page-closed", (page) => {
    for (const [root, s] of Object.entries(servers())) if (page.site === siteOf(root) && page.home === s.url) ctx.closeShell(tabKey(root));
  });

  const ask = (root: string, had: { command: string; address: string }, why = "") =>
    openForm({
      title: "Dev server of " + basename(root),
      fields: [
        { label: "Command", value: had.command, placeholder: "npm run dev", mono: true, max: 1000 },
        { label: "Address", value: had.address, placeholder: "localhost:3000", mono: true },
      ],
      hint: why + "The command runs in this project's folder. Leave the address empty for an app with a window of its own.",
      ok: "Save and start",
      other: { label: "Let Claude find it", run: () => void find(root) },
      submit: ([command, address]) => {
        const s = devServer(command, address);
        if (typeof s === "string") return s;
        save(root, s);
        void start(root, s);
        return null;
      },
    });

  const find = async (root: string) => {
    if (finding.has(root)) {
      ctx.toast("Claude is already looking.", "hint");
      return;
    }
    finding.add(root);
    try {
      const all = await api.listProfiles("local");
      const p = all.find((x) => x.active && x.loggedIn) ?? all.find((x) => x.loggedIn);
      if (!p) return ctx.toast("No account is signed in on " + HERE + ".", "hint");
      const answer = answerFile("tether-dev-" + crypto.randomUUID() + ".json", await api.fsHome("local")).path;
      let ended = false;
      ctx.newSession({
        machine: "local",
        envConfigDir: p.envConfigDir,
        cwd: root,
        title: "Find the dev server",
        profileName: p.name,
        args: ["--model", "haiku", "--", findPrompt(answer)],
        onExit: () => (ended = true),
      });
      for (const end = Date.now() + FIND_MS; Date.now() < end; ) {
        await wait(1500);
        const s = await api.fsReadText("local", answer, 8192).then((t) => foundServer(t.text), () => null);
        if (s) return ask(root, { command: s.command, address: s.url ?? "" }, "Claude found this. Read the command before you start it. ");
        if (ended) return;
      }
    } catch (e) {
      ctx.toast("Claude could not be asked: " + String(e), "error");
    } finally {
      finding.delete(root);
    }
  };

  const guess = async (root: string) => {
    const files = await api.fsList("local", root).then((l) => l.map((e) => e.name), () => [] as string[]);
    const g = files.includes("package.json") ? await api.fsReadText("local", root + "/package.json", 262_144).then((t) => guessServer(t.text, files), () => null) : null;
    ask(root, g ?? { command: "", address: "" }, g ? "Suggested from package.json. " : "");
  };

  const open = (root: string) => {
    const s = servers()[root];
    void (s ? start(root, s) : guess(root));
  };
  const menu = (root: string) => {
    const s = servers()[root];
    return [
      { label: s ? "Edit..." : "Set up...", action: () => (s ? ask(root, { command: s.command, address: s.url ?? "" }) : void guess(root)) },
      { label: "Let Claude find it", action: () => void find(root) },
      { label: "Stop", disabled: !ctx.hasShell(tabKey(root)), action: () => (ctx.closeShell(tabKey(root)), window.setTimeout(refresh, 800)) },
      { label: "Forget the command", disabled: !s, action: () => save(root, null) },
    ];
  };

  return {
    entry: (root) => ({ el: h("span"), label: "Dev server", open: () => open(root), menu: () => menu(root) }),
    stop: () => window.clearTimeout(timer),
    button(root) {
      const dot = h("span", { class: "docs-dot" });
      const el = h("button", { class: "ses-btn ses-small docs-dev", type: "button" }, dot, "Dev");
      const look = async () => {
        window.clearTimeout(timer);
        const s = servers()[root];
        const busy = starting.has(root);
        const up = !!s && !document.hidden && (s.url === null ? ctx.hasShell(tabKey(root)) : await isUp(s));
        if (refresh !== again) return; // another project's button took over
        if (s && document.hidden) return void (timer = window.setTimeout(again, LOOK_MS));
        dot.classList.toggle("is-up", up);
        dot.classList.toggle("is-starting", busy && !up);
        el.title = !s ? "Set up how this project's dev server starts" : up ? "Running: " + (s.url ?? s.command) : busy ? "Starting: " + s.command : "Not running. Click to start: " + s.command;
        window.clearTimeout(timer);
        if (s) timer = window.setTimeout(again, LOOK_MS);
      };
      const again = () => void look();
      refresh = again;
      again();
      return { el, label: "Dev", open: () => open(root), menu: () => menu(root) };
    },
  };
}
