import { api } from "../api";
import type { Machine, Profile, SessionInfo, Paired } from "../api";
import { machineName } from "../names";
import type { AppCtx } from "../ctx";
import { h, clear, basename, isAbsolute, slashes } from "../dom";
import { openModal, isModalOpen, errText } from "./modal";
import { splitArgs, accountSlug, inTurn } from "./pure";
import { Here, HERE } from "../platform";
import { asNow } from "../ui/who";

export { splitArgs };

export interface DialogData {
  machines(): Machine[];
  profiles(machine: string): Profile[] | null; // cached, null when not loaded
  sessions(): SessionInfo[];
  refresh(): Promise<void>; // full refresh of the panel, profiles included
}

let uid = 0;
export const nextId = (p: string) => `ses-${p}-${++uid}`;

export function field(label: string, ...children: (Node | null)[]): HTMLElement {
  const name = h("label", null, label);
  const box = h("div", { class: "ses-field" }, name, ...children);
  const of = box.querySelector<HTMLElement>("input, select, textarea");
  if (of) name.htmlFor = of.id ||= nextId("field");
  return box;
}

export function fillSelect(sel: HTMLSelectElement, opts: { value: string; label: string }[], selected?: string): void {
  clear(sel);
  for (const o of opts) {
    const el = h("option", null, o.label);
    el.value = o.value;
    sel.appendChild(el);
  }
  if (selected != null && opts.some((o) => o.value === selected)) sel.value = selected;
}

export function fillDatalist(dl: HTMLElement, values: string[]): void {
  clear(dl);
  for (const v of values) {
    const o = h("option", null);
    o.value = v;
    dl.appendChild(o);
  }
}

/** Paths, arguments and host names: no spell check, no automatic correction or capitals. */
export function plainInput(el: HTMLInputElement): void {
  for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) el.setAttribute(a, "off");
  el.setAttribute("spellcheck", "false");
}

export async function expandHome(machine: string, typed: string): Promise<string> {
  const p = slashes(typed);
  if (p === "~" || p.startsWith("~/")) {
    const home = await api.fsHome(machine);
    return p === "~" ? home : home.replace(/\/+$/, "") + p.slice(1);
  }
  return p;
}

function profileLabel(p: Profile): string {
  const who = p.loggedIn ? (p.email ?? "logged in") : "not logged in";
  return `${p.name}  (${who})`;
}

export async function startLogin(ctx: AppCtx, machine: string, name: string, envConfigDir: string | null): Promise<void> {
  const go = asNow();
  try {
    const home = await api.fsHome(machine);
    // a login is not a project: the file tree stays where it is
    go(() => ctx.newSession({ machine, envConfigDir, cwd: home, title: "Log in: " + name, args: ["auth", "login"], keepWorkspace: true, profileName: name }));
  } catch (e) {
    ctx.toast("Could not start log in: " + errText(e), "error");
  }
}

// ---------------------------------------------------------------- new session

export function openNewSessionDialog(
  ctx: AppCtx,
  data: DialogData,
  preset?: { machine?: string; configDir?: string; cwd?: string },
): void {
  if (isModalOpen()) return; // one dialog at a time
  const modal = openModal({ title: "New Claude session", width: 560 });
  const machines = data.machines().length ? data.machines() : [{ id: "local", label: Here, kind: "local" as const }];
  const ws = ctx.getWorkspace();
  let machine = preset?.machine ?? ws?.machine ?? "local";
  if (!machines.some((m) => m.id === machine)) machine = machines[0].id;
  let profiles: Profile[] = [];
  let picked: string | null = preset?.configDir ?? null; // the preset or the user's own choice; null = Tether chooses
  let loadSeq = 0;
  let profilesReady: Promise<void> = Promise.resolve(); // settles when the account list of `machine` is known or has failed

  const machineSel = h("select", { class: "ses-select" });
  fillSelect(machineSel, machines.map((m) => ({ value: m.id, label: m.label || m.id })), machine);
  const accountSel = h("select", { class: "ses-select" });
  const accountHint = h("div", { class: "ses-hint" });
  const dlId = nextId("folders");
  const folderList = h("datalist", null);
  folderList.id = dlId;
  const folderIn = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "/path/to/project" });
  folderIn.setAttribute("list", dlId);
  plainInput(folderIn);
  const browseBtn = h("button", { class: "ses-btn", type: "button" }, "Browse...");
  const argsIn = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "--model opus" });
  plainInput(argsIn);
  const startBtn = h("button", { class: "ses-btn ses-primary", type: "button" }, "Start");
  startBtn.setAttribute("data-action", "start-session");
  const cancelBtn = h("button", { class: "ses-btn", type: "button" }, "Cancel");

  function recentFolders(): string[] {
    const seen = new Set<string>();
    const out: string[] = [];
    const list = data.sessions().filter((s) => s.machine === machine).sort((a, b) => b.updatedAt - a.updatedAt);
    for (const s of list) {
      if (!s.cwd || seen.has(s.cwd)) continue;
      seen.add(s.cwd);
      out.push(s.cwd);
      if (out.length >= 40) break;
    }
    return out;
  }

  function renderAccounts(): void {
    if (!profiles.length) {
      fillSelect(accountSel, [{ value: "", label: "Default account" }]);
      accountHint.textContent = "";
      return;
    }
    // the preset or the user's choice; else the account a new terminal would use
    // (AccountDeck's active one); else the first one that is logged in
    const auto = profiles.find((p) => p.active) ?? profiles.find((p) => p.loggedIn) ?? profiles[0];
    const want = picked != null && profiles.some((p) => p.configDir === picked) ? picked : auto.configDir;
    fillSelect(accountSel, profiles.map((p) => ({ value: p.configDir, label: profileLabel(p) })), want);
    updateHint();
  }
  function updateHint(): void {
    const p = profiles.find((x) => x.configDir === accountSel.value);
    accountHint.textContent = p && !p.loggedIn ? "This account is not logged in. Claude will ask you to log in first." : "";
  }

  function loadMachine(): void {
    const seq = ++loadSeq;
    const isLocal = machine === "local";
    browseBtn.disabled = !isLocal;
    browseBtn.title = isLocal ? "" : "Browsing is available for " + HERE + " only";
    const recents = recentFolders();
    fillDatalist(folderList, recents);
    if (!folderIn.value.trim()) {
      if (preset?.cwd && (preset.machine ?? machine) === machine) folderIn.value = preset.cwd;
      else if (ws && ws.machine === machine) folderIn.value = ws.root;
      else if (recents.length) folderIn.value = recents[0];
    }
    profiles = data.profiles(machine) ?? [];
    if (profiles.length) renderAccounts();
    else fillSelect(accountSel, [{ value: "", label: "Loading accounts..." }]);
    // forced: a login finished a moment ago must show here
    profilesReady = api.listProfiles(machine, true).then(
      (ps) => {
        if (seq !== loadSeq || !modal.isOpen()) return;
        profiles = ps;
        renderAccounts();
      },
      (e) => {
        if (seq !== loadSeq || !modal.isOpen()) return;
        // only now, with the list known to be unavailable, "Default account" is offered
        if (!profiles.length) renderAccounts();
        ctx.toast("Could not list accounts on " + machineName(machine) + ": " + errText(e), "error");
      },
    );
  }

  machineSel.addEventListener("change", () => {
    machine = machineSel.value;
    picked = null;
    folderIn.value = "";
    loadMachine();
  });
  accountSel.addEventListener("change", () => {
    picked = accountSel.value || null;
    updateHint();
  });
  browseBtn.addEventListener("click", async () => {
    try {
      const start = folderIn.value.trim();
      const dir = await ctx.pickPath("folder", { title: "Folder for the session", defaultPath: isAbsolute(start) ? start : undefined });
      if (dir && modal.isOpen()) folderIn.value = dir;
    } catch (e) {
      ctx.toast("Could not open the folder picker: " + errText(e), "error");
    }
  });

  let starting = false;
  async function start(): Promise<void> {
    if (starting) return;
    const raw = folderIn.value.trim();
    if (!raw) {
      ctx.toast("Choose a folder for the session.", "hint");
      folderIn.focus();
      return;
    }
    starting = true;
    startBtn.disabled = true;
    const go = asNow();
    const forMachine = machine;
    try {
      // Enter can arrive before the accounts have: without this wait the session would
      // start with no account, which is a login the user did not pick.
      if (!profiles.length) await profilesReady;
      if (!modal.isOpen() || machine !== forMachine) return;
      let cwd = await expandHome(machine, raw);
      if (cwd.length > 1) cwd = cwd.replace(/\/+$/, "");
      if (!isAbsolute(cwd)) {
        ctx.toast("Enter the full path of the folder (starting with / or ~/).", "hint");
        folderIn.focus();
        return;
      }
      try {
        // only whether it exists: the smallest listing
        await api.fsList(machine, cwd, 1);
      } catch (e) {
        // claude must not start somewhere else instead
        const why = errText(e);
        ctx.toast("Folder not found: " + cwd + (/no such file|not found|not a directory|os error 2\b/i.test(why) ? "" : " (" + why + ")"), "hint");
        if (modal.isOpen()) folderIn.focus();
        return;
      }
      if (!modal.isOpen() || machine !== forMachine) return;
      const prof = profiles.find((p) => p.configDir === accountSel.value) ?? null;
      const args = splitArgs(argsIn.value);
      // close first: the new terminal takes the keyboard, and the dialog must not take it back
      modal.close();
      go(() => ctx.newSession({
        machine,
        envConfigDir: prof ? prof.envConfigDir : null,
        cwd,
        title: basename(cwd) || cwd,
        args: args.length ? args : undefined,
        profileName: prof?.name,
      }));
    } catch (e) {
      ctx.toast("Could not start the session: " + errText(e), "error");
    } finally {
      starting = false;
      startBtn.disabled = false;
    }
  }
  startBtn.addEventListener("click", () => void start());
  cancelBtn.addEventListener("click", () => modal.close());
  for (const el of [folderIn, argsIn]) {
    el.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        void start();
      }
    });
  }

  modal.body.append(
    field("Machine", machineSel),
    field("Account", accountSel, accountHint),
    field("Folder", h("div", { class: "ses-inline" }, folderIn, browseBtn), folderList),
    field("Extra arguments (optional)", argsIn),
  );
  modal.footer.append(cancelBtn, startBtn);
  loadMachine();
  setTimeout(() => folderIn.focus(), 0);
}
