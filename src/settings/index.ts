// The settings: what can be chosen, gathered in one window. Nothing is kept here. A choice does what its line in the
// menu bar or its own button does, and what has a dialog of its own is a button that opens it.
import "./settings.css";
import { api, type CommandFound } from "../api";
import { COMMANDS, IDS, NAMES, keysText, type CommandId } from "../commands";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { MOST_APART, SIZES } from "../look/pure";
import { look } from "../look";
import { mine, putOwn } from "../own";
import { IS_MAC } from "../platform";
import type { DialogData } from "../sessions/dialogs";
import { errText, isModalOpen, openModal } from "../sessions/modal";
import { ARCHIVE_DAYS, archiveDaysText, parseArchiveDays } from "../sessions/pure";
import type { Entry } from "../ui/fit";
import { openMenu, type MenuLine } from "../ui/menu";
import { commandText } from "./command";
import { manage } from "./manage";
import { partsNav } from "./parts";
import { ENTRIES, PARTS, PART_IDS, entries, type EntryId, type SettingsPart } from "./pure";

/** Tabs that can put the most used first by themselves. */
export interface Sorted { sorted(to?: boolean): boolean }

export interface SettingsHost {
  data: DialogData;
  ticks(): Partial<Record<CommandId, boolean>>;
  cannot(): Partial<Record<CommandId, boolean>>;
  sessions: Sorted | null;
  terminals: Sorted | null;
  apps: { all(): Entry[]; more(): MenuLine[] } | null;
  /** The project in front, null while there is none. */
  project(): { name: string; all: Entry[]; more(): MenuLine[] } | null;
  update(): void;
}

let last: SettingsPart = "look";

/** `at`: this part, and there this entry. Without it the one that was open last. */
export function openSettings(ctx: AppCtx, host: SettingsHost, at?: SettingsPart | EntryId): void {
  if (isModalOpen()) return;
  const entry = at !== undefined && at in ENTRIES && !(at in PARTS) ? (at as EntryId) : null;
  let part: SettingsPart = entry ? ENTRIES[entry].part : ((at as SettingsPart | undefined) ?? last);
  const off = (["theme", "text-size", "menu-moved", "choices-moved"] as const).map((ev) => ctx.on(ev, () => refresh()));
  const m = openModal({ title: "Settings", width: 760, onClose: () => off.forEach((f) => f()) });
  m.root.classList.add("set");
  const own = manage(ctx, host.data, m);
  /** Puts what holds now on the controls that stand there. */
  let puts: (() => void)[] = [];
  const refresh = () => {
    for (const put of puts) put();
  };

  const button = (text: string, act: (e: MouseEvent) => void) => {
    const b = h("button", { class: "ses-btn", type: "button" }, text);
    b.addEventListener("click", act);
    return b;
  };
  /** One entry: its name and what it says on the left, what can be pressed on the right. */
  const row = (id: EntryId, hint: string, ...control: (Node | null)[]) => {
    const e = ENTRIES[id];
    return h("div", { class: "set-row", "data-setting": id, "data-agent": e.level }, h("div", { class: "set-name" }, h("div", null, e.name), hint && h("div", { class: "ses-hint" }, hint)), ...control);
  };
  const block = (id: EntryId, hint: string, ...inside: (Node | null)[]) => {
    const e = ENTRIES[id];
    return h("div", { class: "set-block", "data-setting": id, "data-agent": e.level }, h("h3", null, e.name), hint && h("div", { class: "ses-hint" }, hint), ...inside);
  };
  /** One of a few. */
  const pick = <T>(name: string, all: readonly (readonly [T, string])[], now: () => T, put: (to: T) => void) => {
    const bs = all.map(([to, text]) => {
      const b = h("button", { type: "button" }, text);
      b.addEventListener("click", () => put(to));
      puts.push(() => b.setAttribute("aria-pressed", String(now() === to)));
      return b;
    });
    return h("div", { class: "set-pick", role: "group", "aria-label": name }, bs);
  };
  const tick = (name: string, now: () => boolean, put: (to: boolean) => void, fixed: () => boolean = () => false) => {
    const b = h("input", { type: "checkbox", role: "switch", "aria-label": name });
    b.addEventListener("change", () => {
      put(b.checked);
      refresh();
    });
    puts.push(() => {
      b.checked = now();
      b.disabled = fixed();
    });
    return b;
  };
  /** A line of the menu bar that is on or off. */
  const choice = (id: EntryId & CommandId, hint = "") => {
    const asked = h("div", { class: "ses-hint" });
    puts.push(() => (asked.textContent = host.cannot()[id] ? "Your system asks for it, so it is on." : ""));
    const el = row(id, hint, tick(ENTRIES[id].name, () => host.ticks()[id] === true, () => ctx.command(id), () => host.cannot()[id] === true));
    el.querySelector(".set-name")!.append(asked);
    return el;
  };

  const lookPart = () => {
    const theme = () => (["theme-system", "theme-light", "theme-dark"] as const).find((id) => host.ticks()[id]);
    const apart = () => look().apart;
    const step = (by: 1 | -1) => {
      const b = button(by > 0 ? "Larger" : "Smaller", () => ctx.command(by > 0 ? "files-larger" : "files-smaller"));
      // Not `disabled`: the button would lose the keyboard at the last step.
      puts.push(() => b.setAttribute("aria-disabled", String(apart() === by * MOST_APART)));
      return b;
    };
    const steps = h("span", { class: "set-steps", role: "status" });
    puts.push(() => {
      const n = apart();
      steps.textContent = n ? Math.abs(n) + (Math.abs(n) === 1 ? " step " : " steps ") + (n > 0 ? "larger" : "smaller") : "as the rest";
    });
    return [
      row("theme", "", pick<CommandId | undefined>("Theme", [["theme-system", "As the system"], ["theme-light", "Light"], ["theme-dark", "Dark"]], theme, (id) => id && ctx.command(id))),
      row("size", "Of terminal, files and web pages. A web page keeps a size of its own once you change it there.", pick("Text size", SIZES.map((s) => [s, s + "%"] as const), () => look().size as (typeof SIZES)[number], (s) => ctx.command(`size-${s}`))),
      row("apart", "Larger or smaller than the rest.", h("div", { class: "ses-inline" }, step(-1), steps, step(1))),
      choice("contrast"),
      choice("terminal-dark", "In a light window too."),
      choice("colours-before", "As Tether looked before its new design."),
      choice("cursor-blinks"),
      choice("calm", "Nothing fades or slides."),
    ];
  };

  const keysPart = () => {
    const line = (name: string, all: string[]) => h("tr", null, h("th", { scope: "row" }, name), h("td", null, all.map((k) => h("kbd", null, k))));
    const tabs = IDS.filter((id) => /^tab-\d$/.test(id));
    const [first, end] = [tabs[0], tabs[tabs.length - 1]].map((id) => keysText(id, IS_MAC)[0]);
    const rest = IDS.filter((id) => !tabs.includes(id) && keysText(id, IS_MAC).length);
    return [
      block(
        "keys",
        IS_MAC ? "They also work in a web page. All others go to the terminal or the file you are in." : "All others go to the terminal or the file you are in. In a web page none of them works until you click beside it.",
        h("table", { class: "set-keys" }, h("tbody", null, rest.map((id) => line(NAMES[id].replace("…", ""), keysText(id, IS_MAC))), line("A tab by its place", [first + " to " + end]))),
      ),
    ];
  };

  const attentionPart = () => [
    IS_MAC ? row("phone", "Answer questions from a Telegram bot of your own.", button("Your phone…", () => ctx.command("phone"))) : null,
    row("messages", "What stood at the bottom left.", button("Messages…", () => document.querySelector<HTMLElement>(".msg-open")?.click())),
    IS_MAC ? row("calls", "The Mac says it aloud when a session stops or asks something. Each session has its own choice: right-click its tab, \"Call me when it stops\".") : null,
  ];

  const sessionsPart = () => {
    const days = h("select", { class: "ses-select", "aria-label": ENTRIES.archive.name }, ARCHIVE_DAYS.map((d) => h("option", { value: String(d) }, archiveDaysText(d))));
    days.addEventListener("change", () => putOwn([{ kind: "choice", key: "archiveDays", value: parseArchiveDays(days.value) }]));
    puts.push(() => (days.value = String(mine().archiveDays)));
    const sorted = (name: string, of: Sorted | null) => of && h("label", { class: "set-tick" }, tick(name, () => of.sorted(), (to) => of.sorted(to)), name);
    const pages = h("span", { class: "set-steps" });
    puts.push(() => (pages.textContent = host.ticks().pages ? "on" : "off"));
    const into = h("div");
    own.show("sessions", into);
    return [
      row("pages", "Those you choose show as a page instead of a terminal.", pages, button("Change…", () => ctx.command("pages"))),
      row("archive", "They leave the list and stay in the archive below it.", days),
      row("sorted", "The most used comes first. Moving a tab by hand ends it.", h("div", { class: "set-ticks" }, sorted("Sessions", host.sessions), sorted("Terminals", host.terminals))),
      block("switch", "", into),
    ];
  };

  const accountsPart = () => {
    const into = h("div");
    own.show("accounts", into);
    return [block("accounts", "", into), h("div", { class: "set-also" }, h("div", { class: "ses-hint" }, "Which of them go on for each other at a limit:"), button("Switch at a limit", () => go("sessions", "switch")))];
  };

  const machinesPart = () => {
    const into = h("div");
    own.show("machines", into);
    return [
      block("machines", "", into),
      row("connections", "What works between this machine and the others.", button("Check…", () => ctx.command("machines-check"))),
      row("same-settings", "Names, archive, project buttons and theme on all of them.", button("Same settings…", () => ctx.command("same-settings"))),
      IS_MAC
        ? null
        : row(
            "start",
            "Tether without a window, so that your other computers reach this one after a restart.",
            tick(ENTRIES.start.name, () => mine().here.starts, (to) => void api.settingsSet("starts-with-computer", to ? "on" : "off").then((d) => d.note && ctx.toast(d.note, "hint"), (e: unknown) => (ctx.toast(errText(e), "error"), refresh()))),
          ),
    ];
  };

  /** What a line of buttons has, below each other, and what a right click there offers. */
  const buttons = (all: Entry[], more: MenuLine[]) => {
    const under = (e: MouseEvent, lines: MenuLine[]) => {
      const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
      openMenu(r.left, r.bottom + 2, lines);
    };
    return h(
      "div",
      { class: "set-list" },
      all.map((b) => {
        const change = b.menu && button("Change", (e) => under(e, b.menu!()));
        change?.setAttribute("aria-label", "Change " + b.label);
        return h("div", { class: "set-line" }, h("span", null, b.label), change);
      }),
      !all.length && h("div", { class: "ses-hint" }, "None yet."),
      more.length > 0 && h("div", null, button("Add…", (e) => under(e, more))),
    );
  };
  const appsPart = () => {
    const [apps, project] = [h("div"), h("div")];
    puts.push(() => {
      // A button that is replaced under the keyboard would take it along.
      const had = [apps, project].find((x) => x.contains(document.activeElement));
      const p = host.project();
      apps.replaceChildren(buttons(host.apps?.all() ?? [], host.apps?.more() ?? []));
      project.replaceChildren(p ? h("div", null, h("div", { class: "ses-sec-title" }, p.name), buttons(p.all.filter((b) => b.menu), p.more())) : h("div", { class: "ses-hint" }, "No project is in front."));
      had?.querySelector<HTMLElement>("button")?.focus();
    });
    return [block("apps", "They stand at the bottom of the sidebar, the same at every project.", apps), block("project", "Its web pages at the bottom of the sidebar, and its Dev server above the files.", project)];
  };

  /** `tether` in the person's own terminals. Only their click adds it. */
  const commandRow = () => {
    const says = h("div", { class: "ses-hint", role: "status", tabindex: "-1" }, "Looking…");
    const line = h("div");
    const add = button("Add it", () => {
      add.disabled = true;
      void api.commandAdd().then((f) => (show(f), says.focus()), (e: unknown) => {
        add.disabled = false;
        ctx.toast(errText(e), "error");
      });
    });
    const show = (f: CommandFound) => {
      says.textContent = commandText(f);
      line.replaceChildren(...(f.state === "line" ? [h("code", { class: "set-code" }, f.line)] : []));
      if (f.state === "add") el.append(add);
      else add.remove();
    };
    const el = row("command", "");
    el.querySelector(".set-name")!.append(says, line);
    void api.commandLook().then(show, (e: unknown) => (says.textContent = errText(e)));
    return el;
  };

  const aboutPart = () => {
    const version = h("span", { class: "set-steps" });
    void api.updateState().then((s) => (version.textContent = s.version), (e: unknown) => (version.textContent = errText(e)));
    return [row("version", "", version), row(
        "updates",
        "Tether looks by itself, and says when there is a new version.",
        h(
          "div",
          { class: "set-ticks" },
          pick("Updates", [[true, "By themselves"], [false, "Only when I say"]], () => mine().here.updates, (to) => {
            putOwn([{ kind: "here", key: "updates", value: to }]);
            refresh();
          }),
          button("Check now", () => host.update()),
        ),
      ), IS_MAC ? commandRow() : null];
  };

  const draws: Record<SettingsPart, () => (Node | null)[]> = {
    look: lookPart,
    keys: keysPart,
    attention: attentionPart,
    sessions: sessionsPart,
    accounts: accountsPart,
    machines: machinesPart,
    apps: appsPart,
    about: aboutPart,
  };
  const nav = partsNav(PART_IDS.map((id) => [id, PARTS[id]] as const), (id) => go(id as SettingsPart));
  // What has no level of its own is the person's alone.
  const pane = h("section", { "data-agent": "never" });
  m.body.append(nav.el, pane);

  function go(to: SettingsPart, entry?: EntryId | null): void {
    part = last = to;
    puts = [];
    own.show(null, pane);
    nav.mark(part);
    pane.setAttribute("aria-label", PARTS[part]);
    pane.replaceChildren(...draws[part]().filter((x) => x !== null));
    refresh();
    pane.scrollTop = 0;
    if (!entry) return;
    const el = pane.querySelector<HTMLElement>(`[data-setting="${entry}"]`);
    el?.scrollIntoView({ block: "nearest" });
    el?.querySelector<HTMLElement>("button:not(:disabled), input:not(:disabled), select")?.focus();
  }
  nav.focus(part);
  go(part, entry);
}

/** For "Go to anything": those that have no line of their own in the menu bar. */
export const settingsToFind = () => entries(IS_MAC).filter((e) => !e.command);
