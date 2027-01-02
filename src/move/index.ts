import { api, type Machine, type Profile, type SessionInfo } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { HERE } from "../platform";
import { asNow } from "../ui/who";
import { beforeLine, brokeLine, leftLine, onShelf, proposed, replacedLine, shelfLine } from "./pure";

/** Lays out the files that the last move into this session's folder replaced, and shows them. */
export async function showBefore(ctx: AppCtx, s: SessionInfo): Promise<void> {
  const b = await api.sessionBefore(s.machine, s.cwd);
  if (!b) return ctx.toast("No move has replaced files in this folder.", "hint");
  ctx.setWorkspace({ machine: s.machine, root: b.path });
  ctx.toast(beforeLine(b));
}

/** Asks where a session goes, carries it there, and opens it. `moved` puts the one here away. */
export async function openMove(ctx: AppCtx, s: SessionInfo, to: Machine, moved: () => void): Promise<void> {
  const begun = asNow();
  const [profiles, home, there, shelf, machines] = await Promise.all([
    api.listProfiles(to.id),
    api.fsHome(s.machine),
    api.fsHome(to.id),
    api.shelfShow(s.machine).then((r) => r.all, () => []),
    api.listMachines().catch(() => []),
  ]);
  const from = s.machine === "local" ? HERE : (machines.find((x) => x.id === s.machine)?.label ?? "the machine it is on");
  const waits = shelfLine(onShelf(shelf, s.sessionId), from);
  const accounts = profiles.filter((p) => p.loggedIn);
  if (!accounts.length) return ctx.toast("No account is signed in on " + to.label + ".", "hint");

  const m = begun(() => openModal({ title: "Move to " + to.label, width: 560, agent: "ask" }));
  const who = h("select", { class: "ses-select" });
  who.replaceChildren(...accounts.map((p, i) => Object.assign(h("option", null, p.name), { value: String(i) })));
  const same = accounts.findIndex((p) => p.name === s.profileName);
  who.value = String(Math.max(0, same));
  const dir = h("input", { class: "ses-input", type: "text", spellcheck: "false" });
  dir.value = proposed(s.cwd, home, there);
  const project = h("input", { type: "checkbox" });
  project.checked = true;
  const state = h("div", { class: "ses-hint docs-wrong", role: "status" });
  const cancel = h("button", { class: "ses-btn", type: "button" }, "Cancel");
  cancel.addEventListener("click", () => m.close());
  const start = h("button", { class: "ses-btn ses-primary", type: "submit" }, "Move");
  const form = h(
    "form",
    { class: "idea-form" },
    h("div", null, s.title),
    h("label", null, "Account ", who),
    h("label", null, "Folder there ", dir),
    h("label", null, project, " Bring the project too: this branch with its history, and what is not committed yet"),
    h("div", { class: "ses-hint" }, "A folder without git goes as it is. What looks like a key, or can be made again, stays here and is named."),
    h("div", { class: "ses-hint" }, "Without the project, only the conversation goes, into a folder that is there already. Your folder here stays as it is. Nothing is overwritten there."),
    waits ? h("div", { class: "ses-hint" }, waits) : null,
    state,
    h("div", { class: "docs-form-end" }, cancel, start),
  );
  let busy = false;
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const toDir = dir.value.trim();
    if (busy) return;
    if (!toDir) return void (state.textContent = "Say which folder.");
    const p: Profile = accounts[Number(who.value)];
    busy = start.disabled = true;
    // Closing the window stops nothing from here on.
    cancel.textContent = "Hide";
    state.textContent = "Moving. A large project takes a while. It goes on when you hide this.";
    api
      .sessionMove({ from: s.machine, to: to.id, session: s.sessionId, transcript: s.transcriptPath, dir: s.cwd, toDir, toConfig: p.configDir, project: project.checked })
      .then((r) => {
        m.close();
        moved();
        ctx.toast(["Moved to " + to.label + ".", replacedLine(r.replaced), leftLine(r.left, r.plain)].filter(Boolean).join(" "));
        ctx.openSession({ ...s, machine: to.id, cwd: toDir, cwdMissing: false, configDir: p.configDir, envConfigDir: p.envConfigDir, profileName: p.name, transcriptPath: r.transcript, reachableFrom: [p.configDir], live: null });
      })
      .catch((err: unknown) => {
        state.textContent = errText(err);
        // the dialog may have been closed meanwhile
        if (!form.isConnected) ctx.toast(brokeLine(s.title, to.label, errText(err)), "error");
      })
      .finally(() => {
        busy = start.disabled = false;
        cancel.textContent = "Cancel";
      });
  });
  m.body.appendChild(form);
  m.footer.style.display = "none";
  dir.focus();
}
