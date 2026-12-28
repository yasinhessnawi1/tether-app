// The accounts and machines of the settings, and between which accounts a session may switch at a limit.
import { api } from "../api";
import type { Machine, Paired, Profile } from "../api";
import type { AppCtx } from "../ctx";
import { openAccountsDialog } from "../devices/accounts";
import { openPairDialog } from "../devices/pair";
import { clear, h } from "../dom";
import { HERE } from "../platform";
import { expandHome, field, fillDatalist, fillSelect, nextId, plainInput, startLogin, type DialogData } from "../sessions/dialogs";
import { errText } from "../sessions/modal";
import { accountSlug, inTurn } from "../sessions/pure";

/** What is read and saved of the accounts to switch between, for each machine in the order of the clicks. */
const switchTurn = inTurn();

/** They read and keep the same, so they are one. */
export type Managed = "sessions" | "accounts" | "machines";

/** `show` puts one of them into `into`, or none. `modal`: the window they stand in. */
export function manage(ctx: AppCtx, data: DialogData, modal: { isOpen(): boolean; close(): void }): { show(next: Managed | null, into: HTMLElement): void } {
  let part: Managed | null = null;
  let asked = false;
  let machines: Machine[] = data.machines();
  const profs = new Map<string, Profile[] | { error: string } | null>();
  /** between which accounts sessions may switch by themselves; none for a machine that has not answered */
  const sets = new Map<string, string[][] | { error: string }>();
  let paired: Paired[] = [];
  let justAdded: { machine: string; name: string; configDir: string } | null = null;
  let seq = 0;

  const content = h("div", null); // the list, re-rendered freely
  const addEl = h("div", null); // the add form, rebuilt only when the part or the machine list changes
  const okEl = h("div", null);
  let addKey = "";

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
          if (part !== "machines") render();
        };
        switchTurn(m.id, () => api.switchSets(m.id)).then(show, (e) => show({ error: errText(e) }));
      }
      if (!profs.has(m.id)) profs.set(m.id, data.profiles(m.id));
      api.listProfiles(m.id, true).then(
        (ps) => {
          if (mySeq !== seq || !modal.isOpen()) return;
          profs.set(m.id, ps);
          if (part !== "machines") render();
        },
        (e) => {
          if (mySeq !== seq || !modal.isOpen()) return;
          profs.set(m.id, { error: errText(e) });
          if (part !== "machines") render();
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
      }
    }
  }

  function renderSwitching(): void {
    content.append(
      h("div", { class: "ses-hint" }, "When a session in Tether meets a usage limit, it goes on by itself with another account of the same combination, also while your other devices sleep. The whole conversation then also belongs to that account. Without a combination no session switches."),
      h("div", { class: "ses-hint" }, "Anthropic's terms do not say whether this is allowed. In the worst case an account could be closed. Without a combination, a session goes on once its limit is over."),
    );
    const all = machines.filter(switches);
    for (const m of all) {
      if (all.length > 1) content.appendChild(h("div", { class: "ses-sec-title" }, m.label || m.id));
      const ps = profs.get(m.id);
      if (ps == null) content.appendChild(h("div", { class: "ses-hint" }, "Loading accounts..."));
      else if (!Array.isArray(ps)) content.appendChild(h("div", { class: "ses-error" }, ps.error));
      else if (ps.length < 2) content.appendChild(h("div", { class: "ses-hint" }, "It takes two accounts, and there is " + (ps.length ? "one." : "none.")));
      else content.appendChild(switching(m, ps));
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
        if (part !== "machines") render();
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
      { class: "ses-combos" },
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
        ctx.toast("Give the account a name.", "hint");
        nameIn.focus();
        return;
      }
      if (!configDir) {
        ctx.toast("Enter a config folder for this account.", "hint");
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
      { class: "ses-add", "data-setting": "account-add" },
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
    if (part === "accounts" && justAdded) {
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
      if (m.kind === "peer") {
        const signIn = h("button", { class: "ses-btn ses-small", type: "button", title: "Sign in your Claude accounts on this machine" }, "Accounts…");
        signIn.addEventListener("click", () => openAccountsDialog(ctx, m));
        card.append(signIn, unpairBtn(m.id, m.label));
      }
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
      openPairDialog(ctx, () => {
        changed();
        void loadMachines().then(() => (render(), loadProfiles()));
      });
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
        { class: "ses-add", "data-setting": "machine-add" },
        h("div", { class: "ses-sec-title" }, "Add machine"),
        h("div", { class: "ses-inline", style: { marginBottom: "1rem" } }, pairBtn, h("div", { class: "ses-hint" }, "Tether runs on both. Full access to its terminals, files and sessions, no ssh needed.")),
        h("div", { class: "ses-hint", style: { marginBottom: "0.4rem" } }, "Or a machine without Tether, over ssh:"),
        h("div", { class: "ses-inline" }, hostIn, addBtn),
        dl,
        h("div", { class: "ses-hint", style: { marginTop: "0.8rem" } }, "Uses your ssh config and keys. Nothing is installed on the remote machine."),
      ),
    );
  }

  function render(): void {
    if (!modal.isOpen() || !part) return;
    // A chip that is pressed by key is drawn again, and keeps the keyboard.
    const chips = () => Array.from(content.querySelectorAll<HTMLElement>(".ses-chip"));
    const chip = chips().indexOf(document.activeElement as HTMLElement);
    clear(content);
    if (part === "accounts") renderAccounts();
    else if (part === "sessions") renderSwitching();
    else renderMachines();
    const key = part + "|" + machines.map((m) => m.id).join(",");
    if (key !== addKey) {
      addKey = key;
      clear(addEl);
      if (part === "accounts") buildAddAccount();
      else if (part === "machines") buildAddMachine();
    }
    renderJustAdded();
    chips()[chip]?.focus();
  }

  return {
    show(next, into) {
      part = next;
      if (!part) return;
      into.append(content, addEl, okEl);
      render();
      if (asked) return;
      asked = true;
      void loadMachines().then(() => {
        render();
        loadProfiles();
      });
    },
  };
}
