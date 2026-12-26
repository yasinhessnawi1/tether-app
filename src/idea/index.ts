import "./idea.css";
import { api, type Profile, type SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { basename, h, shortPath, slashes } from "../dom";
import { openForm } from "../docs/form";
import { errText, openModal } from "../sessions/modal";
import { asNow } from "../ui/who";
import { machineName } from "../names";
import { free } from "../room/pure";
import { askedStrip } from "./asked";
import { askText, candidates, commonParent, handOver, leadPrompt, parsePlan, projects, slug, sortPrompt, type Plan, answerFile } from "./pure";
import { HERE } from "../platform";
import { icon } from "../ui/icons";

const LS_DRAFT = "tether.idea.draft";
/** The session that wrote the draft, where one did. */
const LS_DRAFT_BY = "tether.idea.draft.by";
const ANSWER_MS = 5 * 60_000;

/** The person's text has reached its place, and need not be kept. */
type Done = () => void;
const clearDraft: Done = () => {
  localStorage.removeItem(LS_DRAFT);
  localStorage.removeItem(LS_DRAFT_BY);
};

/** Ideas that are with the room: how each goes on if nobody takes it, as the helper had planned. Gone after a reload. */
const later = new Map<number, () => void>();

function forget(ctx: AppCtx, id: number): void {
  later.delete(id);
  api.roomIdeaDone(id).catch((e: unknown) => ctx.toast(errText(e), "error"));
}

const wait = (ms: number) => new Promise<void>((r) => window.setTimeout(r, ms));

/** The button for anything new. A small helper session says where it belongs; the person decides. */
export function newButton(ctx: AppCtx, key: string): HTMLElement {
  const b = h("button", { class: "ses-btn idea-open", type: "button", "data-agent": "free", title: "A feature, a project, a tool, research, a side quest: say what you want, and it goes to the right place. Or an empty session." }, icon("plus"), h("span", null, "New"), key && h("kbd", null, key));
  b.addEventListener("click", () => void openIdea(ctx).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error")));
  return b;
}

/** What the room does with ideas that were given to it. */
export function askedIdeas(ctx: AppCtx): HTMLElement {
  const strip = askedStrip(ctx, {
    place(i) {
      const go = later.get(i.id);
      if (go) go();
      else openIdea(ctx, i, () => forget(ctx, i.id)).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error"));
    },
    forget: (i) => forget(ctx, i.id),
  });
  return h("div", { class: "idea-place" }, strip);
}

/** `by`: the session that wrote it, null for the person. `done`: for a text that is kept elsewhere than in the draft. */
export async function openIdea(ctx: AppCtx, given?: { text: string; by: string | null }, done: Done = clearDraft): Promise<void> {
  const begun = asNow();
  const accounts = (await api.listProfiles("local")).filter((p) => p.loggedIn);
  if (!accounts.length) {
    ctx.toast("No account is signed in on " + HERE + ".", "hint");
    // Another machine may have one, and the dialog for an empty session leads to signing in.
    return given ? undefined : begun(() => ctx.command("new-session"));
  }
  const m = begun(() => openModal({ title: "New idea or task", width: 560 }));
  const text = h("textarea", { class: "ses-input idea-text", placeholder: "Say it in your own words" });
  text.setAttribute("aria-label", "What do you want?");
  // a closed dialog must not cost a long text
  text.value = given ? given.text : (localStorage.getItem(LS_DRAFT) ?? "");
  const by = given ? given.by : localStorage.getItem(LS_DRAFT_BY);
  // where the steps of a session note it too, when they fill a field
  if (by) text.dataset.filledBy = by;
  text.addEventListener("input", () => {
    // changed by the person it is still not all theirs; begun anew it is
    if (!text.value.trim()) delete text.dataset.filledBy;
    if (done !== clearDraft) return;
    localStorage.setItem(LS_DRAFT, text.value);
    if (text.dataset.filledBy) localStorage.setItem(LS_DRAFT_BY, text.dataset.filledBy);
    else localStorage.removeItem(LS_DRAFT_BY);
  });
  const who = h("select", { class: "ses-select" });
  who.replaceChildren(...accounts.map((p, i) => Object.assign(h("option", null, p.name), { value: String(i) })));
  who.value = String(Math.max(0, accounts.findIndex((p) => p.active)));
  const wrong = h("div", { class: "ses-hint docs-wrong" });
  const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
  cancel.addEventListener("click", () => m.close());
  const direct = h("button", { class: "ses-btn", type: "button", title: "Skip the question and start something new" }, "Start new");
  const empty = h("button", { class: "ses-btn docs-form-other", type: "button", "data-agent": "free", title: "Choose the account, the machine and the folder yourself" }, "Empty session…");
  empty.addEventListener("click", () => {
    m.close(); // what was typed is kept as a draft
    ctx.command("new-session");
  });
  // With nothing to say, the next stop is the session without words.
  text.addEventListener("keydown", (e) => {
    if (e.key !== "Tab" || e.shiftKey || e.isComposing || text.value.trim()) return;
    e.preventDefault();
    e.stopPropagation();
    empty.focus();
  });
  const form = h(
    "form",
    { class: "idea-form" },
    text,
    h("label", null, "Account ", who),
    h("div", { class: "ses-hint" }, "A small Claude session looks at the names of your sessions and projects, and says whether this continues one of them. You decide before anything happens. Sessions in your agents' room can be asked too, if you say so."),
    wrong,
    h("div", { class: "docs-form-end" }, empty, direct, cancel, h("button", { class: "ses-btn ses-primary", type: "submit", "data-agent": "ask" }, "Find its place")),
  );
  const go = (then: (idea: string, p: Profile) => Promise<void>) => {
    const idea = text.value.trim();
    if (!idea) return void (wrong.textContent = "Say what you want first.");
    const p = accounts[Number(who.value)];
    m.close();
    then(idea, p).catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error"));
  };
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    go((idea, p) => findPlace(ctx, idea, text.dataset.filledBy ?? null, p, done));
  });
  direct.addEventListener("click", () => go(async (idea, p) => startNew(ctx, idea, p, await known(), null, done)));
  m.body.appendChild(form);
  m.footer.style.display = "none";
  text.focus();
}

interface Known { sessions: SessionInfo[]; dirs: string[]; home: string; /** those in the room that could be asked now, by their place in `sessions` */ free: ReturnType<typeof free> }

async function known(): Promise<Known> {
  const machines = (await api.listMachines()).filter((x) => x.kind !== "ssh").map((x) => x.id);
  const inRoom = Promise.all([api.roomShow(), api.ptyList()]).catch(() => null);
  const [home, ...lists] = await Promise.all([
    api.fsHome("local"),
    ...machines.map((id) => {
      const all = api.listSessions(id).catch(() => [] as SessionInfo[]);
      // a machine that is away must not hold this up
      return id === "local" ? all : Promise.race([all, wait(4000).then(() => [] as SessionInfo[])]);
    }),
  ]);
  const all = lists.flat();
  const sessions = candidates(all);
  const room = await inRoom;
  return { sessions, dirs: projects(all, home), home, free: room ? free(sessions, room[1], room[0]) : new Map() };
}

async function findPlace(ctx: AppCtx, idea: string, by: string | null, p: Profile, done: Done): Promise<void> {
  const k = await known();
  const askable = new Set(k.free.keys());
  const { path: answer, rule } = answerFile("tether-idea-" + crypto.randomUUID() + ".json", k.home);
  let ended = false;
  const close = ctx.newSession({
    machine: "local",
    envConfigDir: p.envConfigDir,
    // a folder that is trusted already, so that nothing is asked first
    cwd: k.dirs[0] ?? k.home,
    keepWorkspace: true,
    title: "Finding its place",
    profileName: p.name,
    // it can write its answer, and do nothing else
    args: ["--model", "haiku", "--tools", "Write", "--allowedTools", rule, "--strict-mcp-config", "--", sortPrompt(idea, k.sessions, k.dirs, answer, Date.now(), askable)],
    onExit: () => (ended = true),
  });
  let plan: Plan | null = null;
  for (const end = Date.now() + ANSWER_MS; !plan && !ended && Date.now() < end; ) {
    await wait(1000);
    plan = await api.fsReadText("local", answer, 8192).then((t) => parsePlan(t.text, k.sessions.length, k.dirs.length, askable), () => null);
  }
  if (!plan) {
    ctx.toast(ended ? "The helper ended without an answer. Your text is kept." : "The helper did not answer in time. Its tab shows why; your text is kept.", "error");
    return;
  }
  close();
  if (plan.kind === "new") return plan.ask.length ? askRoom(ctx, idea, by, p, k, plan, done) : startNew(ctx, idea, p, k, plan, done);
  const s = k.sessions[plan.session];
  const pick = await ctx.choose(`This looks like a next step for:\n\n${s.title}\n${shortPath(s.cwd, k.home)} · ${s.profileName}\n\n${plan.why}`, {
    title: "Continue or new?",
    choices: [{ id: "new", label: "Start new instead" }, { id: "go", label: "Give it to this session", primary: true }],
  });
  if (pick === "new") return startNew(ctx, idea, p, k, null, done);
  if (pick === "go" && (await ctx.handTask(s, handOver(idea)))) done();
}

/** Sessions of the room may be responsible: only the person's own click offers it to them. */
async function askRoom(ctx: AppCtx, idea: string, by: string | null, p: Profile, k: Known, plan: Plan & { kind: "new" }, done: Done): Promise<void> {
  const lines = plan.ask.map((n) => {
    const s = k.sessions[n];
    return [k.free.get(n)!.name, shortPath(s.cwd, k.home), s.profileName, s.machine === "local" ? "" : machineName(s.machine)].filter(Boolean).join(" · ");
  });
  // Neither is the main one: the dialog comes by itself, and an Enter meant for a terminal must not offer anything.
  const pick = await ctx.choose(askText(idea, by, plan.why, lines), { title: "Ask the room?", choices: [{ id: "new", label: "Start new instead" }, { id: "ask", label: "Ask" }] });
  if (pick === "new") return startNew(ctx, idea, p, k, plan, done);
  if (pick !== "ask") return;
  try {
    const id = await api.roomOffer(idea, by, plan.ask.map((n) => k.free.get(n)!.tab));
    later.set(id, () => startNew(ctx, idea, p, k, plan, () => forget(ctx, id)));
    done();
  } catch (e) {
    ctx.toast(errText(e), "error");
    startNew(ctx, idea, p, k, plan, done);
  }
}

function startNew(ctx: AppCtx, idea: string, p: Profile, k: Known, plan: (Plan & { kind: "new" }) | null, done: Done): void {
  const title = plan?.title ?? idea.split(/\s+/).slice(0, 4).join(" ").slice(0, 60);
  const inside = plan && plan.project !== null ? k.dirs[plan.project] : null;
  const own = commonParent(k.dirs, k.home) + "/" + slug(title);
  openForm({
    title: inside ? "New in " + basename(inside) : "Start something new",
    fields: [
      { label: "Name", value: title, placeholder: "Two to five words", max: 60 },
      { label: "Folder", value: shortPath(inside ?? own, k.home), placeholder: "~/dev/my-idea", mono: true },
    ],
    hint: (plan?.why ? plan.why + " " : "") + "A folder that does not exist is made. The session there leads the work: it writes the notes, asks what it must, and starts.",
    ok: "Start",
    ...(inside ? { other: { label: "Its own folder", run: () => startNew(ctx, idea, p, k, { ...plan!, project: null }, done) } } : {}),
    submit: ([name, folder]) => {
      if (!name) return "Give it a name.";
      const dir = slashes(folder).replace(/^~(?=\/|$)/, () => k.home).replace(/\/+$/, "");
      if (!dir.startsWith(k.home + "/")) return "Choose a folder inside your home folder.";
      const go = asNow();
      void (async () => {
        const at = await api.ideaPlace(dir);
        go(() => ctx.newSession({ machine: "local", envConfigDir: p.envConfigDir, cwd: dir, title: name, profileName: p.name, args: ["--name", name, "--", leadPrompt(idea, at)] }));
        done();
      })().catch((e: unknown) => ctx.toast("Could not start: " + errText(e), "error"));
      return null;
    },
  });
}
