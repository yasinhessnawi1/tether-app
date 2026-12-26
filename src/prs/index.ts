import "./prs.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../api";
import type { AppCtx, Workspace } from "../ctx";
import { basename, clear, h, relTime } from "../dom";
import { githubPage } from "../apps/pure";
import { findProject, openOnGithub } from "../docs/bar";
import { mainCheckout } from "../docs/pure";
import { openForm } from "../docs/form";
import { icon, sign } from "../ui/icons";
import { openMenu } from "../ui/menu";
import { asNow } from "../ui/who";
import {
  NO_FILTER, VIEWS, canMerge, checksWords, counted, isReady, methodWords, obstacle, parseRepos, parseUnfinished, repoName, reviewTask, shown, unfinishedWords, withRepo, withoutRepo,
  type Filter, type Pr,
} from "./pure";

const LS_REPOS = "tether.prs.repos";
const LS_FILTER = "tether.prs.filter";
/** Merges that are not finished. What is there at the next start is told, and stays until the person has seen it. */
const LS_UNFINISHED = "tether.prs.unfinished";
/** Between the click and the merge, for a click that was a mistake. */
const UNDO_MS = 5000;
const FRESH_MS = 60_000;
const MOST_FOLDERS = 60;
const NOT_LOOKED_IN = new Set(["node_modules", "target", "dist", "build", "vendor"]);

type Merging = { phase: "waiting"; until: number; timer: number; what: string } | { phase: "merging"; what: string } | { phase: "merged" };

const wrong = (e: unknown): string => (e instanceof Error ? e.message : String(e)).trim() || "unknown error";

function store(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* only remembered until the window closes */
  }
}

async function repoAt(machine: string, dir: string): Promise<string | null> {
  const page = await api.fsReadText(machine, dir + "/.git/config", 65_536).then((t) => githubPage(t.text), () => null);
  return page ? repoName(page) : null;
}

/** The repositories directly in `dir`. A worktree is the same one as its main checkout. */
async function reposIn(machine: string, dir: string): Promise<string[]> {
  const all = await api.fsList(machine, dir, 2000).catch(() => []);
  const dirs = all.filter((e) => e.isDir && !NOT_LOOKED_IN.has(e.name)).slice(0, MOST_FOLDERS);
  const found = await Promise.all(dirs.map((e) => repoAt(machine, e.path)));
  return found.filter((r): r is string => r !== null).reduce<string[]>(withRepo, []);
}

export function mountPrs(el: HTMLElement, ctx: AppCtx, onCount: (n: number | null) => void): { setRoot(ws: Workspace): void; show(on: boolean): void } {
  let ws: Workspace | null = null;
  let on = false;
  let turn = 0;
  let loading = false;
  let at = 0;
  let key = "";
  let root = "";
  let own: string[] = [];
  let me: string[] = [];
  let orgs: string[] = [];
  let prs: Pr[] | null = null;
  let more = false;
  let problems: string[] = [];
  let error: string | null = null;
  let filter: Filter = { ...NO_FILTER };
  let again = 0;
  let asks = 0;
  /** What each project had when it was last shown. */
  const before = new Map<string, { root: string; prs: Pr[]; me: string[]; orgs: string[]; own: string[]; more: boolean; problems: string[] }>();
  /** Also of a project that is not shown now: a merge that was started goes on. */
  const merging = new Map<string, Merging>();

  const added = () => parseRepos(localStorage.getItem(LS_REPOS));

  const summary = h("span", { class: "prs-sum" });
  const refreshBtn = h("button", { class: "icon-btn", type: "button", title: "Refresh", "aria-label": "Refresh" }, icon("turn"));
  const reposBtn = h("button", { class: "icon-btn", type: "button", title: "Add or remove repositories", "aria-label": "Add or remove repositories" }, icon("plus"));
  const views = h("div", { class: "prs-views" });
  const repoSel = h("select", { class: "prs-sel", title: "Repository" });
  const authorSel = h("select", { class: "prs-sel", title: "Author" });
  const text = h("input", { class: "prs-find", type: "search", placeholder: "Search" });
  text.spellcheck = false;
  const bar = h("div", { class: "prs-bar", "data-agent": "free" }, views, h("div", { class: "prs-pick" }, repoSel, authorSel, text));
  const list = h("div", { class: "prs-list" });
  clear(el);
  el.appendChild(h("div", { class: "prs-root" }, h("div", { class: "prs-head", "data-agent": "free" }, summary, refreshBtn, reposBtn), bar, list));

  const saveFilter = () => {
    let all: Record<string, Partial<Filter>> = {};
    try {
      all = (JSON.parse(localStorage.getItem(LS_FILTER) ?? "{}") as typeof all) ?? {};
    } catch {
      /* begins anew */
    }
    const { view, repo, author } = filter;
    store(LS_FILTER, { ...all, [key]: { view, repo, author } });
  };
  const readFilter = (): Filter => {
    try {
      const f = (JSON.parse(localStorage.getItem(LS_FILTER) ?? "{}") as Record<string, Partial<Filter>>)[key];
      return {
        view: VIEWS.some(([v]) => v === f?.view) ? f!.view! : "all",
        repo: typeof f?.repo === "string" ? f.repo : "",
        author: typeof f?.author === "string" ? f.author : "",
        text: "",
      };
    } catch {
      return { ...NO_FILTER };
    }
  };

  const copy = (what: string) => navigator.clipboard.writeText(what).then(() => ctx.toast("Copied"), (e) => ctx.toast("Copy failed: " + wrong(e), "error"));

  /** From the last time, and not seen yet. */
  let lost = parseUnfinished(localStorage.getItem(LS_UNFINISHED));
  const nameOf = (p: Pr) => `${p.repo}#${p.number}`;
  const keepUnfinished = () => {
    const now = (phase: "waiting" | "merging") => [...merging.values()].flatMap((m) => (m.phase === phase ? [m.what] : []));
    store(LS_UNFINISHED, { waiting: [...lost.waiting, ...now("waiting")], asked: [...lost.asked, ...now("merging")] });
  };

  const merge = async (p: Pr) => {
    merging.set(p.id, { phase: "merging", what: nameOf(p) });
    keepUnfinished();
    draw();
    try {
      await api.prsMerge({ account: p.account, id: p.id, head: p.head, base: p.base, state: p.state, method: p.method });
      merging.set(p.id, { phase: "merged" });
      ctx.toast(`Merged ${p.repo}#${p.number} into ${p.base}`);
    } catch (e) {
      merging.delete(p.id);
      const why = wrong(e);
      // Nothing else in Tether would tell this one.
      if (why === "NOT_KNOWN") ctx.toast(`Whether ${nameOf(p)} was merged is not known: GitHub's answer was lost. Look at it there.`, "error", () => {});
      else ctx.toast(`${nameOf(p)} was not merged: ${why}`, "error");
    }
    keepUnfinished();
    draw();
    // What was merged changes what can be said of the others.
    window.setTimeout(() => void load(true), 1500);
  };

  const startMerge = (p: Pr) => {
    if (merging.has(p.id) || !canMerge(p)) return;
    const timer = window.setTimeout(() => void merge(p), UNDO_MS);
    merging.set(p.id, { phase: "waiting", until: Date.now() + UNDO_MS, timer, what: nameOf(p) });
    keepUnfinished();
    draw();
  };

  const undo = (p: Pr) => {
    const m = merging.get(p.id);
    if (m?.phase !== "waiting") return;
    window.clearTimeout(m.timer);
    merging.delete(p.id);
    keepUnfinished();
    draw();
  };

  const button = (label: string, title: string, run: () => void, cls = "") => {
    const b = h("button", { class: "ses-btn ses-small " + cls, type: "button", title }, label);
    b.addEventListener("click", (e) => {
      e.stopPropagation();
      run();
    });
    return b;
  };

  /** How long Undo is still there: a number, for nothing here moves. */
  const secondsTo = (until: number) => "in " + Math.max(0, Math.ceil((until - Date.now()) / 1000)) + " s";
  let counting = 0;
  const count = () => {
    const all = list.querySelectorAll<HTMLElement>(".prs-wait");
    for (const el of all) el.textContent = secondsTo(Number(el.dataset.until));
    if (all.length && !counting) counting = window.setInterval(count, 500);
    else if (!all.length) {
      window.clearInterval(counting);
      counting = 0;
    }
  };

  const act = (p: Pr): HTMLElement | null => {
    const m = merging.get(p.id);
    if (m?.phase === "waiting") {
      const wait = h("span", { class: "prs-wait", "data-until": m.until }, secondsTo(m.until));
      return h("span", { class: "prs-act" }, wait, button("Undo", "Do not merge it", () => undo(p)));
    }
    if (m) return h("span", { class: "prs-why" }, m.phase === "merging" ? "Merging…" : "Merged");
    if (canMerge(p)) {
      const ready = isReady(p);
      const how = `Merge into ${p.base} ${methodWords(p.method)}, as ${p.account}` + (ready ? "" : ". Not every check has passed");
      return button("Merge", how, () => startMerge(p), ready ? "prs-ready" : "prs-unsure");
    }
    const why = obstacle(p);
    return why ? h("span", { class: "prs-why" + (why === "Draft" ? "" : " is-stop") }, why) : null;
  };

  const row = (p: Pr): HTMLElement => {
    const checks = checksWords(p.checks);
    const open = (e: MouseEvent) => openOnGithub(ctx, p.url, e);
    const asked = p.asked.some((a) => me.includes(a));
    const el = h(
      "div",
      { class: "prs-row" + (p.draft ? " is-draft" : "") + (merging.get(p.id)?.phase === "merged" ? " is-merged" : ""), tabIndex: 0, "data-agent": "free", title: `${p.title}\n${p.repo}#${p.number}: ${p.branch} into ${p.base}` },
      h("span", { class: "prs-dot is-" + checks.kind, title: checks.text }, checks.kind === "ok" ? icon("tick") : sign(checks.kind === "bad" ? "error" : checks.kind === "wait" ? "work" : "closed")),
      h(
        "div",
        { class: "prs-main" },
        h("div", { class: "prs-title" }, p.title),
        h(
          "div",
          { class: "prs-meta" },
          h("span", { class: "prs-repo" }, basename(p.repo) + " #" + p.number),
          h("span", null, p.author),
          h("span", { title: new Date(p.updated).toLocaleString() }, relTime(Date.parse(p.updated))),
          h("span", null, h("b", { class: "prs-plus" }, "+" + p.added), " ", h("b", { class: "prs-minus" }, "−" + p.removed)),
          p.comments ? h("span", null, p.comments + (p.comments === 1 ? " comment" : " comments")) : null,
          p.review === "APPROVED" ? h("span", { class: "prs-good" }, "Approved") : null,
          asked ? h("span", { class: "prs-asked" }, "Waits for your review") : null,
        ),
      ),
      h("div", { "data-agent": "each" }, act(p)),
    );
    el.dataset.pr = p.id;
    el.addEventListener("click", open);
    el.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target === el) el.click();
    });
    el.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openMenu(e.clientX, e.clientY, [
        { label: "Open", action: () => open(e) },
        { label: "Open in browser", action: () => void openUrl(p.url).catch((e) => ctx.toast("Could not open the browser: " + wrong(e), "error")) },
        { label: "Ask the session in front to review it", action: () => ctx.sendToClaude(reviewTask(p)) },
        { label: "Copy link", separatorBefore: true, action: () => void copy(p.url) },
        { label: "Copy branch name", action: () => void copy(p.branch) },
        { label: "Only " + basename(p.repo), separatorBefore: true, action: () => set({ repo: p.repo }) },
        { label: "Only by " + p.author, action: () => set({ author: p.author }) },
      ]);
    });
    return el;
  };

  const options = (sel: HTMLSelectElement, all: string, names: [string, number][], now: string, show: (n: string) => string) => {
    // One that has none open just now stays chosen, and visible as such.
    const rows = now && !names.some(([n]) => n === now) ? [...names, [now, 0] as [string, number]] : names;
    sel.replaceChildren(h("option", { value: "" }, all), ...rows.map(([n, c]) => h("option", { value: n }, `${show(n)} (${c})`)));
    sel.value = now;
    sel.classList.toggle("is-on", now !== "");
  };

  const note = (msg: string, ...more: HTMLElement[]) => h("div", { class: "prs-note" }, h("div", null, msg), ...more);

  const body = (): HTMLElement[] => {
    if (!ws) return [note("Open a session to see its pull requests")];
    if (error === "NO_GH") return [note("Tether asks GitHub through its own program, gh. Install it from cli.github.com, then run: gh auth login")];
    if (error === "SIGNED_OUT") {
      return [note("gh is not signed in to GitHub.", button("Sign in…", "Runs gh auth login in a terminal", () => ctx.openShell("local", ws?.machine === "local" ? ws.root : "~", "gh auth login")))];
    }
    if (error) return [note(error, button("Try again", "", () => void load(true)))];
    if (!prs) return [note(loading ? "Asking GitHub…" : "")];
    const some = shown(prs, filter, me);
    const out = some.map(row);
    if (!some.length) {
      const any = filter.view !== "all" || filter.repo || filter.author || filter.text;
      out.push(note(prs.length ? "None fits the filter." : "No open pull requests.", ...(prs.length && any ? [button("Show all", "", () => set({ ...NO_FILTER }))] : [])));
    }
    if (more) out.push(note("Only the most recently changed are shown."));
    for (const p of problems) out.push(note("Not asked as " + p));
    return out;
  };

  const draw = () => {
    const top = list.scrollTop;
    const has = prs !== null && !error;
    bar.style.display = has && prs!.length ? "" : "none";
    const repos = new Set(prs?.map((p) => p.repo)).size;
    summary.textContent = has ? `${prs!.length}${more ? "+" : ""} open` + (repos > 1 ? ` in ${repos} repositories` : "") : "";
    summary.title = [...orgs.map((o) => "Every repository of " + o), ...own.filter((r) => !orgs.some((o) => r.toLowerCase().startsWith(o.toLowerCase() + "/")))].join("\n");
    refreshBtn.classList.toggle("is-busy", loading);
    refreshBtn.setAttribute("aria-busy", String(loading));
    onCount(has ? prs!.length : null);
    if (has) {
      views.replaceChildren(
        ...VIEWS.map(([v, name]) => {
          const n = shown(prs!, { ...filter, view: v }, me).length;
          const b = h("button", { class: "prs-view" + (filter.view === v ? " is-on" : ""), type: "button" }, name, h("span", null, n));
          b.addEventListener("click", () => set({ view: v }));
          return b;
        }),
      );
      options(repoSel, "All repos", counted(prs!.map((p) => p.repo)), filter.repo, basename);
      options(authorSel, "Everyone", counted(prs!.map((p) => p.author)), filter.author, (n) => n);
    }
    // The row that had the focus, or its button, has it again: Undo stands where Merge was.
    const at = list.contains(document.activeElement) ? document.activeElement : null;
    const id = at?.closest<HTMLElement>(".prs-row")?.dataset.pr;
    list.replaceChildren(...body());
    count();
    list.scrollTop = top;
    const next = id && [...list.querySelectorAll<HTMLElement>(".prs-row")].find((r) => r.dataset.pr === id);
    if (next) ((at?.localName === "button" && next.querySelector("button")) || next).focus({ preventScroll: true });
  };

  const set = (f: Partial<Filter>) => {
    filter = { ...filter, ...f };
    if (f.text !== undefined && text.value !== f.text) text.value = f.text;
    saveFilter();
    draw();
  };

  const load = async (force: boolean): Promise<void> => {
    window.clearTimeout(again);
    if (!ws || !on || (loading && !force) || (!force && Date.now() - at < FRESH_MS)) return;
    const mine = ++turn;
    const { machine } = ws;
    loading = true;
    draw();
    try {
      const project = await findProject(ws);
      if (mine !== turn) return;
      if (root !== project.root) {
        root = project.root;
        key = machine + "|" + root;
        filter = readFilter();
        text.value = "";
      }
      const first = await repoAt(machine, root);
      // Elsewhere each look is a round trip.
      const inside = machine === "local" && root !== (await api.fsHome(machine)) ? await reposIn(machine, root) : [];
      const repos = [...(first ? [first] : []), ...inside, ...(added()[key] ?? [])].reduce<string[]>(withRepo, []).slice(0, MOST_FOLDERS);
      if (mine !== turn) return;
      own = repos;
      if (!repos.length) {
        [prs, me, orgs, more, problems] = [[], [], [], false, []];
        error = "This project has no repository on GitHub. Add one with +.";
      } else {
        const got = await api.prsList(repos);
        if (mine !== turn) return;
        ({ prs, me, orgs, more, problems } = got);
        error = null;
        for (const [id, m] of merging) if (m.phase === "merged" && !prs.some((p) => p.id === id)) merging.delete(id);
        // It works out whether one can be merged only when somebody asks.
        asks = prs.some((p) => p.state === "UNKNOWN") ? asks + 1 : 0;
        if (asks > 0 && asks < 4) again = window.setTimeout(() => void load(true), 5000 * asks);
        before.set(machine + "|" + ws.root, { root, prs, me, orgs, own, more, problems });
      }
      at = Date.now();
    } catch (e) {
      if (mine !== turn) return;
      error = wrong(e);
    }
    loading = false;
    draw();
  };

  const change = (next: string[]) => {
    const { [key]: _, ...rest } = added();
    store(LS_REPOS, next.length ? { ...rest, [key]: next } : rest);
    void load(true);
  };

  reposBtn.addEventListener("click", async () => {
    if (!ws || !key) return;
    const begun = asNow();
    const { machine } = ws;
    const r = reposBtn.getBoundingClientRect();
    const mine = added()[key] ?? [];
    const up = root.slice(0, root.lastIndexOf("/"));
    // The ones beside the project, unless that is the whole home folder.
    const near = machine === "local" && up && up !== (await api.fsHome(machine)) ? await reposIn(machine, up) : [];
    const known = (x: string) => own.some((o) => o.toLowerCase() === x.toLowerCase()) || orgs.some((o) => x.toLowerCase().startsWith(o.toLowerCase() + "/"));
    begun(() => openMenu(r.left, r.bottom + 2, [
      ...near.filter((x) => !known(x)).slice(0, 12).map((x) => ({ label: "Add " + x, action: () => change(withRepo(mine, x)) })),
      {
        label: "Add another repository...",
        action: () =>
          openForm({
            title: "Add a repository to " + basename(root),
            fields: [{ label: "Repository", value: "", placeholder: "owner/name, or its address", mono: true }],
            hint: "Its pull requests are listed with this project's.",
            ok: "Add",
            submit: ([v]) => {
              const repo = repoName(v);
              if (!repo) return "Write it as owner/name, or paste its address on GitHub.";
              change(withRepo(mine, repo));
              return null;
            },
          }),
      },
      ...mine.map((x, i) => ({ label: "Remove " + x, separatorBefore: i === 0, action: () => change(withoutRepo(mine, x)) })),
    ]));
  });
  refreshBtn.addEventListener("click", () => {
    asks = 0;
    void load(true);
  });
  repoSel.addEventListener("change", () => set({ repo: repoSel.value }));
  authorSel.addEventListener("change", () => set({ author: authorSel.value }));
  text.addEventListener("input", () => set({ text: text.value }));
  window.addEventListener("focus", () => void load(false));
  const words = unfinishedWords(lost);
  if (words) {
    ctx.toast(words, "error", () => {
      lost = { waiting: [], asked: [] };
      keepUnfinished();
    });
  }
  draw();

  return {
    setRoot(next) {
      turn++;
      ws = { machine: next.machine, root: next.root };
      [loading, at, prs, error, root, key] = [false, 0, null, null, "", ""];
      [own, orgs, problems, asks] = [[], [], [], 0];
      window.clearTimeout(again);
      const had = before.get(ws.machine + "|" + ws.root);
      if (had) {
        ({ root, prs, me, orgs, own, more, problems } = had);
        key = ws.machine + "|" + root;
        filter = readFilter();
      } else filter = { ...NO_FILTER };
      text.value = "";
      draw();
      void load(true);
    },
    show(v) {
      on = v;
      void load(false);
    },
  };
}
