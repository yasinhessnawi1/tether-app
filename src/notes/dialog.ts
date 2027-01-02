import "./notes.css";
import { api } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { HERE } from "../platform";
import { errText, openModal } from "../sessions/modal";
import type { ProjectGroup } from "../sessions/projects";
import { metText, samePath, sizeText, type NotesCarried, type NotesShare } from "./pure";

const POLL_MS = 2000;

/** The notes of one project on the person's devices: which take part, how it stands, and what waits for a word. */
export function openNotesDialog(ctx: AppCtx, g: ProjectGroup, nameOf: (machine: string) => string): void {
  let timer = 0;
  let share: NotesShare | null = null;
  let drawn = "";
  const can = new Map<string, boolean>();
  let carried: NotesCarried = "no";
  const picked = new Map<string, { on: boolean; folder: string }>();
  // a session must not say yes to this
  const m = openModal({ title: "Notes on all devices: " + g.name, width: 560, agent: "never", onClose: () => window.clearInterval(timer) });
  m.footer.style.display = "none";
  const wrong = h("div", { class: "ses-hint docs-wrong" });
  const states = new Map<string, HTMLElement>();
  const mine = g.places.filter((p) => p.machine === "local" && p.folder && !p.sessions.every((s) => s.cwdMissing));
  const others = [...new Set(g.places.filter((p) => p.machine !== "local" && p.folder).map((p) => p.machine))];
  let folder = mine[0]?.folder ?? "";

  const look = async (): Promise<void> => {
    try {
      const all = await api.notesAbout();
      share = all.find((s) => mine.some((p) => samePath(p.folder, s.folder))) ?? null;
      if (share) folder = share.folder;
    } catch (e) {
      wrong.textContent = errText(e);
    }
    if (m.isOpen()) draw();
  };

  const act = async (button: HTMLButtonElement, what: () => Promise<void>): Promise<void> => {
    button.disabled = true;
    wrong.textContent = "";
    try {
      await what();
      drawn = "";
    } catch (e) {
      wrong.textContent = errText(e);
      button.disabled = false;
    }
    await look();
  };
  const button = (text: string, what: () => Promise<void>, kind = ""): HTMLButtonElement => {
    const b = h("button", { class: "ses-btn" + kind, type: "button" }, text);
    b.addEventListener("click", () => void act(b, what));
    return b;
  };
  const list = (label: string, all: string[]): HTMLElement | null =>
    all.length ? h("details", null, h("summary", null, `${label} (${all.length})`), h("div", { class: "nts-all" }, all.slice(0, 200).map((x) => h("div", null, x)))) : null;

  function draw(): void {
    const now = JSON.stringify([share && [share.id, share.notes, share.gone, share.stay, share.both, share.stuck, share.wrong, share.devices.map((d) => [d.machine, d.folder, d.can])], carried]);
    for (const d of share?.devices ?? []) {
      const line = states.get(d.machine);
      if (line) line.textContent = d.folder + " · " + metText(d, Date.now());
    }
    if (now === drawn) return; // what is ticked and not saved yet stays
    drawn = now;
    const s = share;
    states.clear();
    const machines = [...new Set([...others, ...(s?.devices.map((d) => d.machine) ?? [])])];
    const rows = machines.map((machine) => {
      const d = s?.devices.find((x) => x.machine === machine);
      const at = d?.folder ?? g.places.find((p) => p.machine === machine)!.folder;
      const able = d?.can ?? can.get(machine) ?? false;
      const pick = picked.get(machine) ?? { on: s ? !!d : able, folder: at };
      picked.set(machine, pick);
      const box = h("input", { type: "checkbox" }) as HTMLInputElement;
      box.checked = pick.on;
      box.disabled = !able && !d;
      const save = () => (main.disabled = !changed());
      box.addEventListener("change", () => ((pick.on = box.checked), save()));
      const state = h("div", { class: "ses-hint" }, at + (d ? " · " + metText(d, Date.now()) : able ? "" : " · only two computers that may control each other can take part"));
      states.set(machine, state);
      return h("label", { class: "nts-device" }, box, h("span", null, nameOf(machine)), state);
    });
    const members = (): Record<string, string> => ({ local: folder, ...Object.fromEntries([...picked].filter(([, p]) => p.on).map(([k, p]) => [k, p.folder])) });
    const changed = () => {
      const on = [...picked].filter(([, p]) => p.on).map(([k]) => k).sort().join();
      return on !== (s?.devices.map((d) => d.machine).sort().join() ?? "");
    };
    const set = (who: Record<string, string>) => api.notesSet(s?.id ?? g.key, g.name, who);
    const main = button(s ? "Save" : carried === "own" ? "Let Tether carry them" : "Switch on", () => set(members()), " ses-primary");
    main.disabled = !changed();
    const possible = !!folder && carried !== "project" && machines.length > 0;
    m.body.replaceChildren(
      h(
        "div",
        { class: "nts" },
        h("div", null, "Everything in the project's .docs folder is then the same on the devices you tick, a few seconds after it is saved. It goes straight from one to the other, and a device that was off catches up."),
        !folder ? h("div", null, "This project has no folder on this computer yet. Start a session in it here first.") : null,
        carried === "project" && !s ? h("div", null, "These notes are a part of the project's repository, so they travel with it already. Tether leaves them alone.") : null,
        carried === "own" && !s ? h("div", null, "These notes have a repository of their own that is pushed somewhere. Use one of the two: if Tether carries them, commit and push on one device only.") : null,
        folder && !machines.length ? h("div", null, "No other device has a session in this project yet. Open the project there once, then it is listed here.") : null,
        s?.wrong ? h("div", { class: "docs-wrong" }, s.wrong) : null,
        s?.gone.length
          ? h(
              "div",
              { class: "nts-ask" },
              h("div", null, h("b", null, `${s.gone.length} notes are gone on ${HERE}.`), " Nothing is deleted on your other devices before you say so."),
              list("Which", s.gone),
              h("div", null, button("Bring them back", () => api.notesDecide(s.id, false), " ses-primary"), button("Delete them everywhere", () => api.notesDecide(s.id, true))),
            )
          : null,
        machines.length ? h("h4", null, "Devices") : null,
        folder && machines.length ? h("label", { class: "nts-device" }, h("input", { type: "checkbox", checked: "", disabled: "" }), h("span", null, HERE), h("div", { class: "ses-hint" }, folder + (s ? ` · ${s.notes} files, ${sizeText(s.bytes)}` : ""))) : null,
        rows,
        s ? list("Changed on two devices: both versions are kept, delete the one you do not need", s.both) : null,
        s ? list("Could not be written here", s.stuck.map(([p, why]) => p + ": " + why)) : null,
        s ? list("Stay on this computer: they look like keys, or other devices cannot have the name", s.stay) : null,
        h("div", { class: "ses-hint" }, "If a note is changed on two devices at the same time, you get both versions. What is deleted or replaced by another device is kept here for 30 days. Files that look like keys or passwords never travel, and neither does a .git folder in it."),
        wrong,
        possible || s ? h("div", { class: "docs-form-end" }, s ? button("Switch off", () => set({}).then(() => picked.clear()), " nts-off") : null, main) : null,
      ),
    );
  }

  m.body.replaceChildren(h("div", { class: "ses-hint" }, "Looking…"));
  void (async () => {
    const [own, how] = await Promise.all([api.ownAbout().then((a) => a.machines, () => []), folder ? api.notesCarried(folder).catch((): NotesCarried => "no") : ("no" as const)]);
    for (const x of own) can.set(x.machine, x.state !== "server" && x.state !== "oneWay");
    carried = how;
    await look();
    if (m.isOpen()) timer = window.setInterval(() => void look(), POLL_MS);
  })();
}
