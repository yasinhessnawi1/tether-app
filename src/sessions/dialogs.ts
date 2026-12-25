import { api } from "../api";
import type { Machine, Profile, SessionInfo, Paired } from "../api";
import { openPairDialog } from "../devices/pair";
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

/** What is read and saved of the accounts to switch between, for each machine in the order of the clicks. */
const switchTurn = inTurn();

let uid = 0;
const nextId = (p: string) => `ses-${p}-${++uid}`;

function field(label: string, ...children: (Node | null)[]): HTMLElement {
  const name = h("label", null, label);
  const box = h("div", { class: "ses-field" }, name, ...children);
  const of = box.querySelector<HTMLElement>("input, select, textarea");
  if (of) name.htmlFor = of.id ||= nextId("field");
  return box;
}

function fillSelect(sel: HTMLSelectElement, opts: { value: string; label: string }[], selected?: string): void {
  clear(sel);
  for (const o of opts) {
    const el = h("option", null, o.label);
    el.value = o.value;
    sel.appendChild(el);
  }
  if (selected != null && opts.some((o) => o.value === selected)) sel.value = selected;
}

function fillDatalist(dl: HTMLElement, values: string[]): void {
  clear(dl);
  for (const v of values) {
    const o = h("option", null);
    o.value = v;
    dl.appendChild(o);
  }
}

/** Paths, arguments and host names: no spell check, no automatic correction or capitals. */
function plainInput(el: HTMLInputElement): void {
  for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) el.setAttribute(a, "off");
  el.setAttribute("spellcheck", "false");
}

async function expandHome(machine: string, typed: string): Promise<string> {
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
  const modal = openModal({ title: "New Claude session", width: 520 });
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
      ctx.toast("Choose a folder for the session.", "error");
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
        ctx.toast("Enter the full path of the folder (starting with / or ~/).", "error");
        folderIn.focus();
        return;
      }
      try {
        // only whether it exists: the smallest listing
        await api.fsList(machine, cwd, 1);
      } catch (e) {
        // claude must not start somewhere else instead
        const why = errText(e);
        ctx.toast("Folder not found: " + cwd + (/no such file|not found|not a directory|os error 2\b/i.test(why) ? "" : " (" + why + ")"), "error");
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

// ---------------------------------------------------------------- manage

export function openManageDialog(ctx: AppCtx, data: DialogData, initialTab: "accounts" | "machines" = "accounts"): void {
  if (isModalOpen()) return; // one dialog at a time
  const modal = openModal({ title: "Accounts & machines", width: 600 });
  let tab: "accounts" | "machines" = initialTab;
  let machines: Machine[] = data.machines();
  const profs = new Map<string, Profile[] | { error: string } | null>();
  /** between which accounts sessions may switch by themselves; none for a machine that has not answered */
  const sets = new Map<string, string[][] | { error: string }>();
  let paired: Paired[] = [];
  let justAdded: { machine: string; name: string; configDir: string } | null = null;
  let seq = 0;

  const tabAccounts = h("button", { class: "ses-tab", type: "button" }, "Accounts");
  const tabMachines = h("button", { class: "ses-tab", type: "button" }, "Machines");
  const content = h("div", null); // the list, re-rendered freely
  const addEl = h("div", null); // the add form, rebuilt only when the tab or the machine list changes
  const okEl = h("div", null);
  let addKey = "";
  modal.body.append(h("div", { class: "ses-tabs" }, tabAccounts, tabMachines), content, addEl, okEl);
  const closeBtn = h("button", { class: "ses-btn", type: "button" }, "Close");
  closeBtn.addEventListener("click", () => modal.close());
  modal.footer.append(closeBtn);
  tabAccounts.addEventListener("click", () => {
    tab = "accounts";
    render();
  });
  tabMachines.addEventListener("click", () => {
    tab = "machines";
    render();
  });

  function changed(): void {
    data.refresh().catch(() => undefined);
  }

  async function loadMachines(): Promise<void> {
    try {
      [machines, paired] = await Promise.all([api.listMachines(), api.peerList()]);
    } catch (e) {
      ctx.toast("Could not list machines: " + errText(e), "error");
    }
  }
  function loadProfiles(): void {
    const mySeq = ++seq;
    for (const m of machines) {
      if (switches(m)) {
        const before = sets.get(m.id);
        const show = (s: string[][] | { error: string }) => {
          // a click since then counts, not what was there before it
          if (mySeq !== seq || !modal.isOpen() || sets.get(m.id) !== before) return;
          sets.set(m.id, s);
          if (tab === "accounts") render();
        };
        switchTurn(m.id, () => api.switchSets(m.id)).then(show, (e) => show({ error: errText(e) }));
      }
      if (!profs.has(m.id)) profs.set(m.id, data.profiles(m.id));
      api.listProfiles(m.id, true).then(
        (ps) => {
          if (mySeq !== seq || !modal.isOpen()) return;
          profs.set(m.id, ps);
          if (tab === "accounts") render();
        },
        (e) => {
          if (mySeq !== seq || !modal.isOpen()) return;
          profs.set(m.id, { error: errText(e) });
          if (tab === "accounts") render();
        },
      );
    }
  }

  /** A button that asks once more before it acts. */
  function confirmBtn(label: string, act: () => Promise<void>): HTMLButtonElement {
    const b = h("button", { class: "ses-btn ses-small ses-danger", type: "button" }, label);
    let armed = false;
    let timer = 0;
    b.addEventListener("click", async () => {
      if (!armed) {
        armed = true;
        b.textContent = "Confirm?";
        timer = window.setTimeout(() => {
          armed = false;
          b.textContent = label;
        }, 3000);
        return;
      }
      window.clearTimeout(timer);
      b.disabled = true;
      try {
        await act();
      } finally {
        if (b.isConnected) {
          b.disabled = false;
          armed = false;
          b.textContent = label;
        }
      }
    });
    return b;
  }

  function login(machine: string, name: string, envConfigDir: string | null): void {
    modal.close(); // first, so the login tab keeps the keyboard
    void startLogin(ctx, machine, name, envConfigDir);
  }

  function profileCard(m: Machine, p: Profile): HTMLElement {
    const bits = p.loggedIn ? [p.email, p.org].filter(Boolean).join("  ·  ") || "logged in" : "not logged in";
    const loginBtn = h("button", { class: "ses-btn ses-small", type: "button" }, p.loggedIn ? "Log in again" : "Log in");
    loginBtn.addEventListener("click", () => login(m.id, p.name, p.envConfigDir));
    // accounts from AccountDeck and the default one are not Tether's to remove
    const removeBtn = !p.removable ? null : confirmBtn("Remove", async () => {
      try {
        await api.removeProfile(m.id, p.configDir);
        profs.set(m.id, (profs.get(m.id) as Profile[]).filter((x) => x.configDir !== p.configDir));
        render();
        loadProfiles();
        changed();
      } catch (e) {
        ctx.toast("Could not remove " + p.name + ": " + errText(e), "error");
      }
    });
    if (removeBtn) removeBtn.title = "Removes this account from Tether's list. Its config folder is not deleted.";
    // Remote Control for the sessions Tether starts under this account: kept in
    // Tether's own settings, never in the account's config folder.
    const rcBox = h("input", { type: "checkbox" });
    rcBox.checked = p.remoteControl !== false;
    rcBox.setAttribute("data-action", "remote-control");
    rcBox.addEventListener("change", async () => {
      const on = rcBox.checked;
      rcBox.disabled = true;
      try {
        await api.setRemoteControl(m.id, p.envConfigDir, on);
        p.remoteControl = on;
        changed();
      } catch (e) {
        rcBox.checked = !on;
        ctx.toast("Could not change Remote Control for " + p.name + ": " + errText(e), "error");
      } finally {
        rcBox.disabled = false;
      }
    });
    const rcLabel = h(
      "label",
      {
        class: "ses-card-rc",
        title:
          "Sessions Tether starts under this account join Remote Control, so claude.ai, the desktop app and the phone show the same session. Applies to sessions started from now on.",
      },
      rcBox,
      " Remote Control",
    );
    return h(
      "div",
      { class: "ses-card" },
      h(
        "div",
        { class: "ses-card-main" },
        h(
          "div",
          { class: "ses-card-name" },
          p.name,
          p.plan ? h("span", { class: "ses-badge" }, p.plan) : null,
          !p.loggedIn ? h("span", { class: "ses-badge ses-badge-warn" }, "logged out") : null,
        ),
        h("div", { class: "ses-card-sub" }, bits),
        h("div", { class: "ses-card-path", title: p.configDir }, p.configDir),
      ),
      rcLabel,
      loginBtn,
      removeBtn,
    );
  }

  function renderAccounts(): void {
    for (const m of machines) {
      if (machines.length > 1) content.appendChild(h("div", { class: "ses-sec-title" }, m.label || m.id));
      const ps = profs.get(m.id);
      if (ps == null) content.appendChild(h("div", { class: "ses-hint" }, "Loading accounts..."));
      else if (!Array.isArray(ps)) content.appendChild(h("div", { class: "ses-error" }, ps.error));
      else if (!ps.length) content.appendChild(h("div", { class: "ses-hint" }, "No accounts found."));
      else {
        for (const p of ps) content.appendChild(profileCard(m, p));
        if (switches(m) && ps.length > 1) content.appendChild(switching(m, ps));
      }
    }
  }

  /** Its Tether can let a session go on under another account. */
  const switches = (m: Machine): boolean => m.id === "local" || m.kind === "peer";

  /** Sets of accounts that a session may switch between when it meets a limit. The machine keeps them. */
  function switching(m: Machine, ps: Profile[]): HTMLElement {
    const all = sets.get(m.id);
    const save = async (next: string[][]) => {
      sets.set(m.id, next);
      render();
      try {
        await switchTurn(m.id, () => api.setSwitchSets(m.id, next));
      } catch (e) {
        ctx.toast("Could not save the combination: " + errText(e), "error");
        // what counts is what the machine has, unless another click has come since
        const has = await switchTurn(m.id, () => api.switchSets(m.id)).catch((x: unknown) => ({ error: errText(x) }));
        if (sets.get(m.id) !== next) return;
        sets.set(m.id, has);
        if (modal.isOpen() && tab === "accounts") render();
      }
    };
    const editor = (all: string[][]): HTMLElement[] => {
      const rows = all.map((set, i) => {
        const chips = ps.map((p) => {
          const b = h("button", { class: "ses-chip", type: "button", "aria-pressed": String(set.includes(p.configDir)) }, p.name);
          b.addEventListener("click", () => void save(all.map((x, j) => (j !== i ? x : x.includes(p.configDir) ? x.filter((d) => d !== p.configDir) : [...x, p.configDir]))));
          return b;
        });
        const away = h("button", { class: "ses-btn ses-small", type: "button" }, "Remove");
        away.addEventListener("click", () => void save(all.filter((_, j) => j !== i)));
        return h("div", { class: "ses-combo" }, h("div", { class: "ses-combo-set", role: "group", "aria-label": "Combination " + (i + 1) }, chips), away, set.filter((d) => ps.some((p) => p.configDir === d)).length < 2 && h("div", { class: "ses-hint" }, "Choose at least two."));
      });
      const add = h("button", { class: "ses-btn ses-small", type: "button" }, "Add a combination");
      add.addEventListener("click", () => void save([...all, []]));
      return [...rows, add];
    };
    return h(
      "div",
      { class: "ses-combos", "data-agent": "never" },
      h("div", { class: "ses-sec-title" }, "Switch at a limit"),
      h("div", { class: "ses-hint" }, "When a session in Tether on this machine meets a usage limit, it goes on by itself with another account of the same combination, also while your other devices sleep. The whole conversation then also belongs to that account. Without a combination no session switches."),
      h("div", { class: "ses-hint" }, "Anthropic's terms do not say whether this is allowed. In the worst case an account could be closed. Without a combination, a session goes on once its limit is over."),
      all === undefined ? h("div", { class: "ses-hint" }, "Loading...") : Array.isArray(all) ? editor(all) : h("div", { class: "ses-error" }, all.error),
    );
  }

  function buildAddAccount(): void {
    const machineSel = h("select", { class: "ses-select" });
    fillSelect(machineSel, machines.map((m) => ({ value: m.id, label: m.label || m.id })), "local");
    const nameIn = h("input", { class: "ses-input", type: "text", placeholder: "Name, e.g. work" });
    const dirIn = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "~/.tether/accounts/<name>" });
    for (const el of [nameIn, dirIn]) plainInput(el);
    let dirEdited = false;
    // a name without Latin letters or digits has no folder name: the field stays empty and add() asks for one
    const defaultDir = (name: string) => (accountSlug(name) ? "~/.tether/accounts/" + accountSlug(name) : "");
    nameIn.addEventListener("input", () => {
      if (!dirEdited) dirIn.value = defaultDir(nameIn.value);
    });
    dirIn.addEventListener("input", () => {
      dirEdited = dirIn.value.trim() !== "";
    });
    const addBtn = h("button", { class: "ses-btn ses-primary", type: "button" }, "Add account");
    const add = async () => {
      const name = nameIn.value.trim();
      const machine = machineSel.value || "local";
      const configDir = dirIn.value.trim() || defaultDir(name);
      if (!name) {
        ctx.toast("Give the account a name.", "error");
        nameIn.focus();
        return;
      }
      if (!configDir) {
        ctx.toast("Enter a config folder for this account.", "error");
        dirIn.focus();
        return;
      }
      addBtn.disabled = true;
      try {
        await api.addProfile(machine, configDir, name);
        justAdded = { machine, name, configDir };
        nameIn.value = "";
        dirIn.value = "";
        dirEdited = false;
        try {
          profs.set(machine, await api.listProfiles(machine, true));
        } catch {
          /* the list is reloaded below */
        }
        changed();
        if (modal.isOpen()) render();
      } catch (e) {
        ctx.toast("Could not add the account: " + errText(e), "error");
      } finally {
        addBtn.disabled = false;
      }
    };
    addBtn.addEventListener("click", () => void add());
    for (const el of [nameIn, dirIn]) {
      el.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          void add();
        }
      });
    }
    const addBox = h(
      "div",
      { class: "ses-add" },
      h("div", { class: "ses-sec-title" }, "Add account"),
      machines.length > 1 ? field("Machine", machineSel) : null,
      field("Name", nameIn),
      field("Config folder", dirIn),
      h("div", { class: "ses-inline" }, h("div", { class: "ses-hint", style: { flex: "1" } }, "Each account keeps its own login in its own Claude config folder."), addBtn),
    );
    addEl.appendChild(addBox);
  }

  function renderJustAdded(): void {
    clear(okEl);
    if (tab === "accounts" && justAdded) {
      const ja = justAdded;
      const btn = h("button", { class: "ses-btn ses-small ses-primary", type: "button" }, "Log in now");
      btn.addEventListener("click", async () => {
        // By folder only: another account may carry the same name (AccountDeck's "work").
        let dir: string;
        try {
          dir = await expandHome(ja.machine, ja.configDir);
        } catch (e) {
          ctx.toast("Could not start log in: " + errText(e), "error");
          return;
        }
        if (dir.length > 1) dir = dir.replace(/\/+$/, "");
        const ps = profs.get(ja.machine);
        const found = Array.isArray(ps) ? ps.find((p) => p.configDir === dir) : undefined;
        login(ja.machine, ja.name, found ? found.envConfigDir : dir);
      });
      okEl.appendChild(h("div", { class: "ses-ok-row" }, `Added "${ja.name}".`, btn));
    }
  }

  function renderMachines(): void {
    for (const m of machines) {
      const card = h(
        "div",
        { class: "ses-card" },
        h(
          "div",
          { class: "ses-card-main" },
          h("div", { class: "ses-card-name" }, m.label || m.id, h("span", { class: "ses-badge" }, m.kind === "peer" ? "paired" : m.kind)),
          h("div", { class: "ses-card-path" }, m.kind === "local" ? HERE : m.kind === "peer" ? (controls(m.id) ? "may also control " + HERE : "may not control " + HERE) : "ssh " + m.id),
        ),
      );
      if (m.kind === "ssh") {
        card.appendChild(
          confirmBtn("Remove", async () => {
            try {
              machines = await api.removeMachine(m.id);
              profs.delete(m.id);
              render();
              changed();
            } catch (e) {
              ctx.toast("Could not remove " + m.id + ": " + errText(e), "error");
            }
          }),
        );
      }
      if (m.kind === "peer") card.appendChild(unpairBtn(m.id, m.label));
      content.appendChild(card);
    }
    // the other direction has no place in the lists, and must not go unseen
    for (const p of paired.filter((x) => !x.iControl)) {
      content.appendChild(
        h(
          "div",
          { class: "ses-card" },
          h(
            "div",
            { class: "ses-card-main" },
            h("div", { class: "ses-card-name" }, p.name, h("span", { class: "ses-badge" }, "paired")),
            h("div", { class: "ses-card-path" }, p.controlsMe ? "may control " + HERE : "paired, without access"),
          ),
          unpairBtn(p.machine, p.name),
        ),
      );
    }
  }

  const controls = (id: string): boolean => paired.some((p) => p.machine === id && p.controlsMe);
  function unpairBtn(id: string, name: string): HTMLButtonElement {
    return confirmBtn("Remove", async () => {
      try {
        const { told, signedIn } = await api.peerRemove(id);
        const away = told ? "" : " It could not be reached, so it still lists " + HERE + ", without access.";
        const accounts = signedIn === null ? " Accounts you signed in there stay signed in: run tether uninstall on it." : signedIn.length ? " Still signed in there: " + signedIn.join(", ") + "." : "";
        if (away || accounts) ctx.toast(name + " is removed here." + away + accounts, "error");
        profs.delete(id);
        await loadMachines();
        render();
        changed();
      } catch (e) {
        ctx.toast("Could not remove " + name + ": " + errText(e), "error");
      }
    });
  }

  function buildAddMachine(): void {
    const pairBtn = h("button", { class: "ses-btn ses-primary", type: "button" }, "Pair with a code…");
    pairBtn.addEventListener("click", () => {
      modal.close();
      openPairDialog(ctx, changed);
    });
    const dlId = nextId("hosts");
    const dl = h("datalist", null);
    dl.id = dlId;
    const hostIn = h("input", { class: "ses-input ses-mono", type: "text", placeholder: "ssh host alias, or user@host" });
    hostIn.setAttribute("list", dlId);
    plainInput(hostIn);
    const addBtn = h("button", { class: "ses-btn ses-primary", type: "button" }, "Add machine");
    api.sshConfigHosts().then(
      (hosts) => fillDatalist(dl, hosts.filter((x) => !machines.some((m) => m.id === x))),
      () => undefined,
    );
    const add = async () => {
      const host = hostIn.value.trim();
      if (!host) {
        hostIn.focus();
        return;
      }
      addBtn.disabled = true;
      try {
        machines = await api.addMachine(host);
        hostIn.value = "";
        changed();
        if (modal.isOpen()) {
          render();
          loadProfiles();
        }
      } catch (e) {
        ctx.toast("Could not add " + host + ": " + errText(e), "error");
      } finally {
        addBtn.disabled = false;
      }
    };
    addBtn.addEventListener("click", () => void add());
    hostIn.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        void add();
      }
    });
    addEl.appendChild(
      h(
        "div",
        { class: "ses-add" },
        h("div", { class: "ses-sec-title" }, "Add machine"),
        h("div", { class: "ses-inline", style: { marginBottom: "10px" } }, pairBtn, h("div", { class: "ses-hint" }, "Tether runs on both. Full access to its terminals, files and sessions, no ssh needed.")),
        h("div", { class: "ses-hint", style: { marginBottom: "4px" } }, "Or a machine without Tether, over ssh:"),
        h("div", { class: "ses-inline" }, hostIn, addBtn),
        dl,
        h("div", { class: "ses-hint", style: { marginTop: "8px" } }, "Uses your ssh config and keys. Nothing is installed on the remote machine."),
      ),
    );
  }

  function render(): void {
    if (!modal.isOpen()) return;
    tabAccounts.classList.toggle("ses-on", tab === "accounts");
    tabMachines.classList.toggle("ses-on", tab === "machines");
    clear(content);
    if (tab === "accounts") renderAccounts();
    else renderMachines();
    const key = tab + "|" + machines.map((m) => m.id).join(",");
    if (key !== addKey) {
      addKey = key;
      clear(addEl);
      if (tab === "accounts") buildAddAccount();
      else buildAddMachine();
    }
    renderJustAdded();
  }

  render();
  void loadMachines().then(() => {
    render();
    loadProfiles();
  });
}
