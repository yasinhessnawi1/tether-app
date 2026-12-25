import { api, type PersonaShown } from "../api";
import { clear, h, relTime } from "../dom";
import { errText } from "../sessions/modal";
import { draftOf, EFFORTS, folderLine, folderList, missing, MODELS, NAME_MOST, setupTexts, signedOut, sorted, withOwn } from "./pure";

export interface Setup {
  el: HTMLElement;
  /** New projects join the list. What the person has chosen and typed stays. */
  update(s: PersonaShown): void;
}

type Account = PersonaShown["accounts"][number];

/** Where the person chooses the account, the name and the projects. `done` is called after saving, or to leave. */
export function mountSetup(first: PersonaShown, done: (saved: boolean) => void, login: (a: Account) => void): Setup {
  const draft = { ...draftOf(first), open: new Set(draftOf(first).open) };
  const quiet = first.bounds?.quiet.includes("still") ?? false;
  let busy = false;
  let shown = first;

  const why = h("span", { class: "psn-dim" });
  const problem = h("div", { class: "psn-problem", role: "alert" });
  const save = h("button", { class: "ses-btn ses-primary", type: "button" }, "Save");
  const fit = () => {
    const m = missing(draft);
    save.disabled = busy || m !== null;
    why.textContent = m ?? signedOut(shown, draft.account) ?? "";
  };

  const accounts = h("div", { class: "psn-list", role: "radiogroup", "aria-label": "Account" });
  let accountsAs = "";
  const drawAccounts = (s: PersonaShown) => {
    const as = JSON.stringify(s.accounts);
    if (as === accountsAs) return;
    accountsAs = as;
    if (!s.accounts.some((a) => a.configDir === draft.account)) draft.account = null;
    clear(accounts);
    if (!s.accounts.length) accounts.append(h("div", { class: "psn-dim" }, "No account was found on this computer."));
    for (const a of s.accounts) {
      const box = h("input", { type: "radio", name: "psn-account", checked: a.configDir === draft.account });
      box.addEventListener("change", () => {
        draft.account = a.configDir;
        fit();
      });
      const row = h("label", { class: "psn-row" }, box, h("span", null, a.name), !a.loggedIn && h("span", { class: "psn-dim" }, "signed out"));
      accounts.append(a.loggedIn ? row : h("div", { class: "psn-row" }, row, h("button", { class: "ses-btn ses-small", type: "button", "aria-label": `Log in to ${a.name}`, onClick: () => login(a) }, "Log in")));
    }
  };

  const name = h("input", { class: "ses-input", type: "text", maxLength: NAME_MOST, "aria-label": "Name" });
  name.value = draft.name;
  name.spellcheck = false;
  name.addEventListener("input", () => {
    draft.name = name.value;
    fit();
  });

  const pick = (label: string, all: string[], now: string, set: (v: string) => void) => {
    const el = h("select", { class: "ses-select" }, withOwn(all, now).map((v) => h("option", { value: v }, v)));
    el.value = now;
    el.addEventListener("change", () => set(el.value));
    return h("label", { class: "psn-field" }, h("span", { class: "ses-label" }, label), el);
  };

  const projects = h("div", { class: "psn-list" });
  let projectsAs = "";
  const drawProjects = (s: PersonaShown) => {
    const as = JSON.stringify(s.projects.map((p) => [p.id, p.name, p.folders]));
    if (as === projectsAs) return;
    projectsAs = as;
    const there = new Set(s.projects.map((p) => p.id));
    for (const id of draft.open) if (!there.has(id)) draft.open.delete(id);
    clear(projects);
    if (!s.projects.length) projects.append(h("div", { class: "psn-dim" }, "No session has worked in a folder in the last month."));
    for (const p of sorted(s.projects)) {
      const box = h("input", { type: "checkbox", checked: draft.open.has(p.id) });
      box.addEventListener("change", () => {
        if (box.checked) draft.open.add(p.id);
        else draft.open.delete(p.id);
        fit();
      });
      projects.append(h("label", { class: "psn-row", title: folderList(p) }, box, h("span", null, p.name), h("span", { class: "psn-dim psn-cut" }, folderLine(p)), h("span", { class: "psn-dim psn-end" }, relTime(p.seen))));
    }
  };

  const still = h("input", { type: "checkbox", checked: !quiet });

  save.addEventListener("click", () => {
    if (busy || missing(draft) !== null || draft.account === null) return;
    const { account, model, effort } = draft;
    busy = true;
    problem.textContent = "";
    fit();
    void (async () => {
      try {
        await api.personaProjects([...draft.open]);
        await api.personaBounds({ id: first.id, account, name: draft.name.trim(), model, effort });
        if (still.checked === quiet) await api.personaQuiet("still", !still.checked);
        done(true);
      } catch (e) {
        problem.textContent = errText(e);
      } finally {
        busy = false;
        fit();
      }
    })();
  });

  const back = first.setUp && h("button", { class: "ses-btn", type: "button", onClick: () => done(false) }, "Cancel");
  const el = h(
    "div",
    { class: "psn-page" },
    h("h2", null, first.setUp ? "Settings" : "An overview of your projects"),
    setupTexts(first.on).map((t) => h("p", { class: "psn-dim" }, t)),
    h("h3", null, "Account"),
    accounts,
    h("h3", null, "Name"),
    h("div", { class: "psn-field" }, name),
    h("h3", null, "Projects"),
    h("p", { class: "psn-dim" }, "It sees only the ones with a tick. Of the others it learns how many there are, and nothing else. When you take a tick away, the talk ends and the next one begins without what was read of that project."),
    projects,
    h("h3", null, "How it thinks"),
    h("div", { class: "psn-two" }, pick("Model", MODELS, draft.model, (v) => (draft.model = v)), pick("Effort", EFFORTS, draft.effort, (v) => (draft.effort = v))),
    h("label", { class: "psn-row" }, still, h("span", null, "Show a line when sessions stand still")),
    problem,
    h("div", { class: "psn-foot" }, save, back, why),
  );
  const update = (s: PersonaShown) => {
    shown = s;
    drawAccounts(s);
    drawProjects(s);
    fit();
  };
  update(first);
  return { el, update };
}
