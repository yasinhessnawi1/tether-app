// The settings of a paired device, in the same window as those of this one. It is asked each time, and a choice
// moves only when that device has said that it is so.
import "./settings.css";
import { api, type Machine, type SettingOf, type SettingsOf } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, isModalOpen, openModal } from "../sessions/modal";
import { controlOf, hintOf, partsOf, shapeOf } from "./of-pure";
import { partsNav } from "./parts";

const LOOK_MS = 5000;

export function openSettingsOf(ctx: AppCtx, machine: Machine): void {
  if (machine.kind === "local") return ctx.settings();
  if (isModalOpen()) return;
  const name = machine.label || machine.id;
  let open = true;
  /** What it said last; null while it has said nothing, or cannot be reached. */
  let all: SettingsOf | null = null;
  let part = "";
  /** An answer to what was asked before the last change says nothing any more. */
  let turn = 0;
  let changing = false;
  let puts: (() => void)[] = [];
  let nav: ReturnType<typeof partsNav> | null = null;

  const m = openModal({
    title: "Settings of " + name,
    width: 760,
    onClose: () => {
      open = false;
      window.clearInterval(timer);
    },
  });
  m.root.classList.add("set");
  const said = h("div", { class: "set-said", role: "status" });
  m.footer.append(said);
  // All in here is the person's alone.
  const pane = h("section", { "data-agent": "never", "aria-label": "Settings of " + name });
  const say = (text: string, bad = false) => {
    said.textContent = text;
    said.classList.toggle("is-error", bad);
  };
  const of = (word: string) => all?.settings.find((s) => s.word === word);
  const refresh = () => puts.forEach((put) => put());

  async function change(s: SettingOf, to: string): Promise<void> {
    refresh(); // the control goes back to what is so until the device answers
    if (changing || to === of(s.word)?.value) return;
    changing = true;
    turn++;
    say("Asking " + name + "…");
    try {
      let done = await api.settingsSetOn(machine.id, s.word, to, false);
      if (done.ask) {
        say("");
        if (!(await ctx.confirm(done.ask, { title: `${s.name} on ${name}`, okLabel: "Change it", cancelLabel: "Cancel", kind: "warning" }))) return;
        say("Asking " + name + "…");
        done = await api.settingsSetOn(machine.id, s.word, to, true);
      }
      say([`${done.name} on ${name} is now: ${done.now}.`, done.note].filter(Boolean).join(" "));
    } catch (e) {
      say(errText(e), true);
    } finally {
      changing = false;
      void look();
    }
  }

  function control(s: SettingOf): HTMLElement {
    const now = () => of(s.word)?.value ?? "";
    switch (controlOf(s)) {
      case "text": {
        const text = h("span", { class: "set-steps" });
        puts.push(() => (text.textContent = of(s.word)?.now ?? ""));
        return text;
      }
      case "tick": {
        const b = h("input", { type: "checkbox", role: "switch", "aria-label": s.name });
        b.addEventListener("change", () => void change(s, b.checked ? "on" : "off"));
        puts.push(() => (b.checked = now() === "on"));
        return b;
      }
      case "pick":
        return h(
          "div",
          { class: "set-pick", role: "group", "aria-label": s.name },
          s.to.map(([word, text]) => {
            const b = h("button", { type: "button" }, text);
            b.addEventListener("click", () => void change(s, word));
            puts.push(() => b.setAttribute("aria-pressed", String(now() === word)));
            return b;
          }),
        );
      case "list": {
        const list = h("select", { class: "ses-select", "aria-label": s.name }, s.to.map(([word, text]) => h("option", { value: word }, text)));
        list.addEventListener("change", () => void change(s, list.value));
        puts.push(() => (list.value = now()));
        return list;
      }
    }
  }

  function go(to: string): void {
    part = to;
    puts = [];
    nav?.mark(part);
    const rows = all!.settings.filter((s) => s.part === part).map((s) => {
      const hint = h("div", { class: "ses-hint" });
      puts.push(() => (hint.textContent = hintOf(of(s.word) ?? s)));
      return h("div", { class: "set-row", "data-setting": s.word }, h("div", { class: "set-name" }, h("div", null, s.name), hint), control(s));
    });
    const changes = part === "about" ? all!.changes.slice(-5).reverse() : [];
    pane.replaceChildren(
      ...(all!.note ? [h("div", { class: "set-block" }, all!.note)] : []),
      ...rows,
      ...(changes.length ? [h("div", { class: "set-block" }, h("h3", null, "Changed by other computers"), changes.map((c) => h("div", { class: "ses-hint" }, c.text)))] : []),
    );
    refresh();
    pane.scrollTop = 0;
  }

  /** One line in the place of everything. */
  function instead(text: string, again: boolean): void {
    const had = m.body.contains(document.activeElement);
    all = null;
    nav = null;
    puts = [];
    const button = h("button", { class: "ses-btn", type: "button" }, "Try again");
    button.addEventListener("click", () => {
      say("");
      instead("Asking " + name + "…", false);
      void look();
    });
    pane.replaceChildren(h("div", { class: "set-instead", role: again ? "alert" : "status" }, h("p", null, text), again && button));
    m.body.replaceChildren(pane);
    if (again && had) button.focus();
  }

  async function look(): Promise<void> {
    const mine = ++turn;
    let next: SettingsOf;
    try {
      next = await api.settingsOf(machine.id);
    } catch (e) {
      if (!open || mine !== turn) return;
      const text = errText(e);
      if (all || pane.querySelector("p")?.textContent !== text) instead(text, true);
      return;
    }
    if (!open || mine !== turn) return;
    const same = all && shapeOf(all.settings) === shapeOf(next.settings) && JSON.stringify([all.changes, all.note]) === JSON.stringify([next.changes, next.note]);
    all = next;
    if (same) return refresh();
    // Something else is there now. The keyboard stays with what it was on.
    const at = document.activeElement?.closest<HTMLElement>("[data-setting]")?.dataset.setting;
    const parts = partsOf(next.settings);
    const to = parts.some(([id]) => id === part) ? part : (parts[0]?.[0] ?? "");
    nav = partsNav(parts, go);
    m.body.replaceChildren(nav.el, pane);
    const top = pane.scrollTop;
    go(to);
    pane.scrollTop = top;
    const el = at === undefined ? undefined : [...pane.querySelectorAll<HTMLElement>("[data-setting]")].find((x) => x.dataset.setting === at);
    const field = el?.querySelector<HTMLElement>('[aria-pressed="true"], input, select, button');
    if (field) field.focus();
    else nav.focus(to);
  }

  instead("Asking " + name + "…", false);
  void look();
  const timer = window.setInterval(() => {
    if (!changing && document.visibilityState === "visible" && document.hasFocus()) void look();
  }, LOOK_MS);
}
