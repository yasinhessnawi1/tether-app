// What opens over the box: how Claude works here, its lists, and what was said before. Each is a small list
// that only shows, until the person presses something in it. What has no safe way here goes to the terminal.
import { api } from "../api";
import { h } from "../dom";
import { IS_MAC } from "../platform";
import { files, firstLine, HOW, lastOf, lookOf, placesOf, wentOf, type Change as Moved, type Cut, type Left, type Went } from "./back";
import { asksOf, changes, COLOURS, EFFORTS, findOffers, findSaid, findSettings, isWide, modeName, MODELS, MODES, oneWord, placeOf, pluginsOf, rulesOf, saidOf, serversOf, settingsOf, signs, skillsOf, staysFor, tokens, useOf, when, type Asks, type Command, type Limit, type ListName, type Now, type Offer, type Plugin, type Rules, type Said, type Server, type Setting, type Use } from "./lists";
import type { Facts, Outcome, Row } from "./pure";
import { seen } from "./text";

/** Everything `to` in `compat/claude-code.json` may name. The last ones are parts of the page or the box. */
export const CONTROLS = ["mode", "model", "effort", "fast", "style", "settings", "usage", "servers", "plugins", "skills", "status", "theme", "color", "rules", "memory", "history", "help", "export", "copy", "fold", "now", "work", "pictures", "menu", "aside", "send", "line", "stop", "beside", "back", "diff"] as const;

export interface PanelHands {
  pty: string;
  facts(): Facts | null;
  now(): Now | null;
  commands(): readonly Command[];
  /** Runs a command. The page itself tells what went wrong. "works": it waits for the end of the answer. */
  run(line: string): Promise<Outcome | null>;
  /** The terminal, with this line in Claude's box for the person's own Enter. */
  terminal(line?: string): void;
  fill(text: string): void;
  focus(): void;
  open(path: string): void;
  /** All that was said, as text. Rejects when a part is missing. */
  everything(): Promise<string>;
  copy(text: string): void;
  save(text: string): Promise<boolean>;
  /** The mode that Claude has just named. Null: it did not, and is asked once more. */
  told(mode: string | null): Promise<void>;
  /** What runs beside the session. */
  work(): void;
  /** Questions beside the talk, the last one at the end. They outlive the page, and no restart. */
  besides: Beside[];
  /** All that the page has of the talk. */
  said(): readonly Row[];
  /** The talk ends at this message now. The page shows it there. */
  cut(said: string, went: Went): void;
  /** The files of the last going back are as they were before it. */
  undone(id: string): void;
  /** Into the box, if nothing stands there. */
  draft(text: string): void;
  /** Claude's words, as the page shows them. */
  words(text: string): HTMLElement;
}

const BACK = "Go back to an earlier message";
const errText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const ran = (o: Outcome | null): boolean => o === "sent" || o === "handed";
const notYet = (o: Outcome | null): string => (o === "works" ? "It goes when Claude has finished." : "Nothing was changed.");
export interface Beside { id: string; question: string; /** null: it has not come yet */ answer: string | null; /** there is none, and this is why */ why?: string }
type Change = Parameters<typeof api.talkPlugin>[1];
type Part = Node | string | null | false;

export class Panels {
  readonly el = h("div", { class: "tk-sheet", role: "dialog", tabIndex: -1, "data-agent": "never", hidden: true });
  /** What is open; "" is nothing. An answer for one that was closed is not drawn. */
  private is = "";
  private round = 0;
  /** What was said here, or everywhere. */
  private other = () => {};

  constructor(private readonly hands: PanelHands) {
    this.el.addEventListener("keydown", (e) => this.key(e));
  }

  get isOpen(): boolean {
    return !this.el.hidden;
  }

  shut(): void {
    this.is = "";
    this.round++;
    const had = this.el.contains(document.activeElement);
    this.el.hidden = true;
    this.el.replaceChildren();
    if (had) this.hands.focus();
  }

  show(which: string, words = ""): void {
    if (this.is === which) return this.shut();
    this.is = which;
    this.round++;
    switch (which) {
      case "mode": return this.mode();
      case "model": return this.model();
      case "effort": return this.effort();
      case "fast": return this.fast();
      case "style": return this.settings("output style");
      case "settings": return this.settings(words);
      case "usage": return this.usage();
      case "servers": return this.servers();
      case "plugins": return this.plugins();
      case "skills": return this.skills();
      case "status": return this.status();
      case "theme": return this.settings("theme");
      case "color": return this.colour();
      case "stay": return this.stay(words);
      case "rules": return this.rules();
      case "memory": return this.memory();
      case "history": return this.history(words);
      case "help": return this.help();
      case "export": return this.export();
      case "beside": return this.beside(words);
      case "back": return void this.places();
    }
    this.is = "";
  }

  // -------------------------------------------------------------- pieces

  private draw(title: string, ...parts: Part[]): void {
    const again = this.isOpen && this.el.getAttribute("aria-label") === title;
    // A button that was switched off has let go of the keyboard.
    const had = again && (document.activeElement === document.body || this.el.contains(document.activeElement));
    const shut = h("button", { class: "tk-quiet", type: "button", title: "Close (Esc)", "aria-label": "Close" }, "×");
    shut.addEventListener("click", () => this.shut());
    this.el.setAttribute("aria-label", title);
    this.el.hidden = false;
    this.el.replaceChildren(h("div", { class: "tk-sheet-head" }, h("h2", null, title), shut), h("div", { class: "tk-sheet-in" }, ...parts));
    if (again && !had) return;
    const first = this.el.querySelector<HTMLElement>("[data-first]") ?? this.el.querySelector<HTMLElement>('.tk-sheet-in [aria-pressed="true"]') ?? this.el.querySelector<HTMLElement>(".tk-sheet-in button:not(:disabled), .tk-sheet-in input:not(:disabled)");
    (first ?? this.el).focus({ preventScroll: true });
  }

  /** Only a press of the person's own does something. */
  private button(label: string, run: () => void, cls = "btn", more: Record<string, unknown> = {}): HTMLButtonElement {
    const b = h("button", { class: cls, type: "button", ...more }, label);
    b.addEventListener("click", (e) => e.isTrusted && run());
    return b;
  }

  private toTerminal(label: string, line?: string): HTMLButtonElement {
    return this.button(label, () => {
      this.shut();
      this.hands.terminal(line);
    }, "tk-quiet");
  }

  private choice(label: string, about: string, on: boolean, run: () => void): HTMLButtonElement {
    const b = h("button", { class: "tk-choice", type: "button", "aria-pressed": String(on) }, h("span", null, label, about && h("small", null, about)));
    b.addEventListener("click", (e) => e.isTrusted && run());
    return b;
  }

  private p(text: string, cls = ""): HTMLElement {
    return h("p", { class: cls }, text);
  }

  private acts(...all: Part[]): HTMLElement {
    return h("div", { class: "tk-acts" }, ...all);
  }

  /** Fetches one of the lists, and says why when it cannot. Null: it is closed by now, or there is none. */
  private async list(what: ListName, title: string, line?: string): Promise<unknown> {
    const mine = this.round;
    if (!this.isOpen || this.el.getAttribute("aria-label") !== title) this.draw(title, this.p("One moment."));
    try {
      const v = await api.talkList(this.hands.pty, what);
      return mine === this.round ? v : null;
    } catch (e) {
      if (mine === this.round) this.draw(title, this.p(seen(errText(e))), line !== undefined && this.acts(this.toTerminal("Look in the terminal", line)));
      return null;
    }
  }

  /** Runs it and closes. The page itself says what went wrong. */
  private async run(line: string): Promise<boolean> {
    this.shut();
    this.hands.focus();
    return ran(await this.hands.run(line));
  }

  // -------------------------------------------------------------- how Claude works

  private mode(says = ""): void {
    const is = this.hands.now()?.mode ?? null;
    const last = this.hands.facts()?.mode;
    const known = MODES.some(([id]) => id === is);
    this.draw(
      "What Claude asks for",
      says && this.p(says, "tk-warn"),
      !is && !says && this.p("Claude does not say which mode it is in now." + (last ? ` With your last message it was "${modeName(last)}".` : "")),
      is && !known && this.p(`It is in "${modeName(is)}" now. That one can only be chosen in the terminal.`),
      ...MODES.map(([id, label, about]) => this.choice(label, about, id === is, () => void this.toMode(id))),
      this.acts(this.toTerminal("Other modes, in the terminal")),
    );
  }

  private async toMode(want: string): Promise<void> {
    const mine = this.round;
    for (const b of this.el.querySelectorAll("button")) b.disabled = true;
    let is: string;
    try {
      is = await api.talkMode(this.hands.pty, want);
    } catch (e) {
      // It may have moved all the same: what was read before counts no more.
      await this.hands.told(null);
      if (mine === this.round) this.mode(seen(errText(e)));
      return;
    }
    await this.hands.told(is);
    if (mine !== this.round) return;
    if (is === want) return void (this.shut(), this.hands.focus());
    this.mode(`It is in "${modeName(is)}" now, and not in the one you chose. ${isWide(is) ? "Claude asks less there. " : ""}This session may not have that mode, or the terminal has a question about it.`);
  }

  private model(): void {
    const is = this.hands.facts()?.model ?? "";
    const own = h("input", { class: "tk-field", type: "text", placeholder: "Another model, by its name", "aria-label": "Another model, by its name", spellcheck: false, autocomplete: "off" });
    const say = h("p", { class: "tk-warn", role: "status" });
    const take = () => {
      const name = own.value.trim();
      if (oneWord(name)) void this.run("/model " + name);
      else say.textContent = "A name of a model is one word, like claude-opus-4-1.";
    };
    own.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.isComposing && e.isTrusted) (e.preventDefault(), take());
    });
    this.draw(
      "Model",
      is && this.p("The last answer came from " + seen(is) + ". What you choose here is also for new sessions. In the middle of a conversation Claude may ask once more, in the terminal."),
      h("div", { class: "tk-pills" }, ...MODELS.map(([id, label]) => this.choice(label, "", id !== "default" && is.toLowerCase().includes(id), () => void this.run("/model " + id)))),
      h("div", { class: "tk-own" }, own, this.button("Use it", take)),
      say,
      this.acts(this.toTerminal("Only for this session, in the terminal", "/model")),
    );
  }

  private effort(): void {
    const is = this.hands.now()?.effort ?? "";
    this.draw(
      "How hard it thinks",
      this.p("More takes longer and uses more of your limit. Not every model has all of them. What you choose here is also for new sessions."),
      h("div", { class: "tk-pills" }, ...EFFORTS.map((e) => this.choice(e, "", e === is, () => void this.run("/effort " + e)))),
      this.p("Ultracode: Claude shares large work among many agents. It uses much more of your limit."),
      this.acts(this.button("Ultracode on", () => void this.run("/effort ultracode on")), this.button("Ultracode off", () => void this.run("/effort ultracode off")), this.toTerminal("Only for this session, in the terminal", "/effort")),
    );
  }

  private fast(): void {
    this.draw("Fast mode", this.p("The same model answers faster, and it costs more."), this.acts(this.button("On", () => void this.run("/fast on")), this.button("Off", () => void this.run("/fast off")), this.toTerminal("In the terminal", "/fast")));
  }

  // -------------------------------------------------------------- settings

  private settings(words = ""): void {
    void this.list("config", "Settings", "/config").then((raw) => raw && this.drawSettings(settingsOf(raw), words));
  }

  private drawSettings(all: Setting[], words: string, says = ""): void {
    const find = h("input", { class: "tk-field", type: "text", value: words, placeholder: "Find a setting", "aria-label": "Find a setting", spellcheck: false, autocomplete: "off", "data-first": "" });
    const list = h("div", { class: "tk-rows" });
    const note = h("p", { class: "tk-warn", role: "status" }, says);
    const change = async (s: Setting, to: string | boolean, back: () => void) => {
      const line = changes(s, to);
      if (!line) {
        back();
        note.textContent = `This value cannot be set from here. Change "${s.label}" in the terminal.`;
        return;
      }
      const mine = this.round;
      list.inert = true;
      note.textContent = "";
      const out = await this.hands.run(line);
      if (mine !== this.round) return;
      // Claude's own list has the last word.
      await new Promise((r) => window.setTimeout(r, 600));
      const now = ran(out) ? settingsOf(await api.talkList(this.hands.pty, "config").catch(() => null)) : [];
      if (mine !== this.round) return;
      const is = now.find((x) => x.key === s.key);
      if (is && String(is.value) === String(to).trim()) this.drawSettings(now, find.value, "");
      else this.drawSettings(now.length ? now : all, find.value, ran(out) ? `"${s.label}" did not change. It may need a yes in the terminal.` : notYet(out));
    };
    const row = (s: Setting) => {
      let control: HTMLElement;
      if (s.fixed) control = h("span", { class: "tk-fixed" }, h("b", null, seen(String(s.value)) || "not set"), h("small", null, s.fixed));
      else if (s.kind === "boolean") {
        const box = h("input", { type: "checkbox", checked: s.value === true, "aria-label": s.label });
        box.addEventListener("change", (e) => (e.isTrusted ? void change(s, box.checked, () => (box.checked = !box.checked)) : (box.checked = s.value === true)));
        control = box;
      } else if (s.kind === "choice") {
        const options = s.options.includes(String(s.value)) ? s.options : [String(s.value), ...s.options];
        const pick = h("select", { class: "tk-field", "aria-label": s.label }, ...options.map((o) => h("option", { value: o }, seen(o) || "not set")));
        pick.value = String(s.value);
        pick.addEventListener("change", (e) => (e.isTrusted ? void change(s, pick.value, () => (pick.value = String(s.value))) : (pick.value = String(s.value))));
        control = pick;
      } else {
        const field = h("input", { class: "tk-field", type: "text", value: seen(String(s.value)), "aria-label": s.label, spellcheck: false, autocomplete: "off" });
        field.addEventListener("keydown", (e) => {
          if (e.key === "Enter" && !e.isComposing && e.isTrusted) (e.preventDefault(), void change(s, field.value, () => {}));
        });
        control = h("span", { class: "tk-own" }, field, this.button("Set", () => void change(s, field.value, () => {}), "tk-quiet"));
      }
      return h("div", { class: "tk-set" }, h("div", null, s.label, s.about && h("small", null, s.about)), control);
    };
    const fill = () => {
      const some = findSettings(all, find.value);
      list.replaceChildren(...(some.length ? some.map(row) : [this.p("No setting has these words.")]));
    };
    find.addEventListener("input", fill);
    fill();
    this.draw("Settings", find, note, list, this.acts(this.toTerminal("All of it in the terminal", "/config")));
  }

  // -------------------------------------------------------------- context and limits

  private bar(percent: number, says: string): HTMLElement {
    const p = Math.max(0, Math.min(100, percent));
    const bar = h("div", { class: "tk-bar" + (p >= 80 ? " is-full" : ""), role: "meter", "aria-label": says, "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": String(Math.round(p)) }, h("i"));
    (bar.firstElementChild as HTMLElement).style.width = p + "%";
    return bar;
  }

  private limits(all: readonly Limit[]): HTMLElement[] {
    return all.map((l) => h("div", { class: "tk-use" }, h("div", null, h("b", null, l.name), ` ${Math.round(l.percent)}% used`, l.resets ? h("small", null, "new at " + when(l.resets)) : null), this.bar(l.percent, l.name)));
  }

  private usage(): void {
    void this.list("usage", "Context and limits", "/context").then((raw) => {
      if (raw) this.drawUsage(useOf(raw));
    });
  }

  private drawUsage(u: Use): void {
    const most = Math.max(1, ...u.parts.map((p) => p.tokens));
    this.draw(
      "Context and limits",
      u.tokens !== null && h("div", { class: "tk-use" }, h("div", null, h("b", null, "Context"), ` ${tokens(u.tokens)}${u.window ? " of " + tokens(u.window) + " tokens" : " tokens"}`), u.percent !== null && this.bar(u.percent, "Context")),
      u.parts.length > 0 && h("table", { class: "tk-parts" }, h("tbody", null, ...u.parts.map((p) => {
        const i = h("i");
        i.style.width = (p.tokens / most) * 100 + "%";
        return h("tr", null, h("th", { scope: "row" }, p.name), h("td", null, h("span", { class: "tk-part", "aria-hidden": "true" }, i)), h("td", null, tokens(p.tokens)));
      }))),
      ...this.limits(u.limits),
      !u.limits.length && this.p("Claude Code gives no limit for this account."),
      u.usd !== null && this.p(`This session would cost about $${u.usd.toFixed(2)} at the prices of the API.${u.unknown ? " For one of its models the price is not known." : ""}`),
      this.acts(
        this.button("Summarise it to make room", () => void this.run("/compact"), "btn"),
        u.files.length > 0 && this.button("Memory files", () => this.show("memory"), "tk-quiet"),
        this.toTerminal("Your activity, in the terminal", "/stats"),
      ),
    );
  }

  private memory(): void {
    void this.list("usage", "Memory files", "/memory").then((raw) => {
      if (!raw) return;
      const { files } = useOf(raw);
      this.draw(
        "Memory files",
        this.p(files.length ? "Claude reads these in each session here." : "Claude has read no memory file in this session."),
        h("div", { class: "tk-rows" }, ...files.map((f) => {
          const b = this.button("", () => this.hands.open(f.path), "tk-line-button", { title: seen(f.path) });
          b.replaceChildren(h("span", null, seen(f.path)), h("small", null, [f.type, tokens(f.tokens) + " tokens"].filter(Boolean).join(" · ")));
          return b;
        })),
        this.acts(this.toTerminal("Its own list, in the terminal", "/memory")),
      );
    });
  }

  // -------------------------------------------------------------- servers and rules

  private servers(says = ""): void {
    void this.list("servers", "MCP servers", "/mcp").then((raw) => raw && this.drawServers(serversOf(raw), says));
  }

  private drawServers(all: Server[], says: string): void {
    const act = async (line: string) => {
      const mine = this.round;
      for (const b of this.el.querySelectorAll("button")) b.disabled = true;
      const out = await this.hands.run(line);
      if (mine !== this.round) return;
      // It takes a moment until one is there.
      await new Promise((r) => window.setTimeout(r, 1500));
      if (mine === this.round) this.servers(ran(out) ? "" : notYet(out));
    };
    this.draw(
      "MCP servers",
      says && this.p(says, "tk-warn"),
      !all.length && this.p("This session has no MCP server."),
      h("div", { class: "tk-rows" }, ...all.map((s) =>
        h("div", { class: "tk-set" }, h("div", null, h("span", { class: "tk-dot" + (s.state === "connected" ? "" : s.state === "failed" || s.signIn ? " is-failed" : " is-open") }), s.name, h("small", null, [s.says, s.scope].filter(Boolean).join(" · "))),
          h("span", null, s.signIn && this.toTerminal("Sign in, in the terminal", "/mcp"), ...s.acts.filter(([a]) => !(s.signIn && a === "reconnect")).map(([a, label]) => this.button(label, () => void act(`/mcp ${a} ${s.name}`), "tk-quiet", { "aria-label": `${label}: ${s.name}` })))),
      )),
      this.acts(this.button("Look again", () => this.servers(), "tk-quiet"), this.toTerminal("Their tools, in the terminal", "/mcp")),
    );
  }

  // -------------------------------------------------------------- small ones

  private skills(): void {
    const title = "Skills and commands";
    void this.list("commands", title, "/skills").then((raw) => {
      if (!raw) return;
      const all = skillsOf(raw);
      const find = h("input", { class: "tk-field", type: "text", placeholder: "Find a skill", "aria-label": "Find a skill", spellcheck: false, autocomplete: "off", "data-first": "" });
      const rows = h("div", { class: "tk-rows" });
      const fill = () => {
        const words = find.value.toLowerCase().split(/\s+/).filter(Boolean);
        const some = all.filter((s) => words.every((w) => (s.name + " " + s.about).toLowerCase().includes(w)));
        rows.replaceChildren(...some.slice(0, 200).map((s) => {
          const b = this.button("", () => (this.shut(), this.hands.fill(s.name + " "), this.hands.focus()), "tk-line-button is-high", { title: "Puts it into the box" });
          b.replaceChildren(h("span", null, s.name, h("small", null, [s.about, s.from && "from " + s.from].filter(Boolean).join(" · "))));
          return b;
        }), ...(some.length ? [] : [this.p(all.length ? "None has these words." : "Nothing was added to Claude Code's own commands.")]));
      };
      find.addEventListener("input", fill);
      fill();
      this.draw(title, find, rows, this.acts(this.toTerminal("Switch them on or off, in the terminal", "/skills")));
    });
  }

  private status(): void {
    const f = this.hands.facts();
    const now = this.hands.now();
    const row = (what: string, is: string | null | undefined) => is && h("div", { class: "tk-set" }, h("div", null, what), h("span", { class: "tk-fixed" }, seen(is)));
    this.draw(
      "This session",
      h("div", { class: "tk-rows" },
        row("Claude Code", f?.version), row("Model", f?.model), row("Asks for", now?.mode && modeName(now.mode)), row("Effort", now?.effort), row("Folder", f?.cwd), row("Branch", f?.branch), row("Session", f?.session),
        row("Link to this page", f?.live ? "live" : "from its file only")),
      this.acts(this.button("Context and limits", () => this.show("usage"), "tk-quiet"), this.button("MCP servers", () => this.show("servers"), "tk-quiet"), this.toTerminal("Account and connection, in the terminal", "/status")),
    );
  }

  private colour(): void {
    this.draw("Colour of this session", this.p("Claude Code colours its own box in the terminal with it."), h("div", { class: "tk-pills" }, ...COLOURS.map((c) => this.choice(c, "", false, () => void this.run("/color " + c)))));
  }

  /** What has no safe way here says why, and goes there without being sent. */
  private stay(name: string): void {
    this.draw(`${name} is in the terminal`, this.p(staysFor(name)), this.p("It is typed there for you. Press Enter there to run it."), this.acts(this.button("Open in the terminal", () => (this.shut(), this.hands.terminal(name)), "btn", { "data-first": "" })));
  }

  // -------------------------------------------------------------- plugins

  private plugins(says = "", changed = false): void {
    void this.list("plugins", "Plugins", "/plugin").then((raw) => raw && this.drawPlugins(pluginsOf(raw).installed, says, changed));
  }

  private drawPlugins(all: Plugin[], says: string, changed: boolean): void {
    const act = async (p: Plugin, to: "enable" | "disable" | "update") => {
      const mine = this.round;
      this.waits(to === "update" ? `Looks for a newer ${p.name}. This can take a minute.` : "One moment.");
      const got = await this.change({ act: to, id: p.id, ...(to === "update" ? { scope: p.scope } : {}) });
      if (mine !== this.round) return;
      this.became(p.name, got, { act: to, id: p.id, ...(to === "update" ? { scope: p.scope } : {}) }, changed);
    };
    const row = (p: Plugin) => h("div", { class: "tk-set" },
      h("div", null, h("span", { class: "tk-dot" + (p.errors.length ? " is-failed" : p.on ? "" : " is-open") }), p.name,
        h("small", null, [p.on ? "On" : "Off", p.version, placeOf(p.scope), "from " + p.from].filter(Boolean).join(" · ")),
        p.about && h("small", null, p.about),
        ...p.errors.map((e) => h("small", { class: "tk-warn" }, e)), ...p.notes.map((n) => h("small", null, n))),
      h("span", null,
        p.updates && this.button("Update", () => void act(p, "update"), "tk-quiet", { "aria-label": `Update ${p.name}` }),
        p.can && this.button(p.on ? "Switch off" : "Switch on", () => void act(p, p.on ? "disable" : "enable"), "tk-quiet", { "aria-label": `${p.on ? "Switch off" : "Switch on"}: ${p.name}` })));
    this.draw(
      "Plugins",
      h("p", { role: "status" }, says),
      changed && this.acts(this.p("This session goes on with the old ones until it reloads them."), this.button("Reload them now", () => void this.run("/reload-plugins"))),
      !all.length && this.p("No plugin is installed."),
      h("div", { class: "tk-rows" }, ...all.map(row)),
      this.acts(this.button("Add a plugin", () => this.offers(), "btn"), this.button("Look again", () => this.plugins("", changed), "tk-quiet"), this.toTerminal("Marketplaces and more, in the terminal", "/plugin")),
    );
  }

  /** While something is done nothing else is pressed. */
  private waits(says: string): void {
    for (const b of this.el.querySelectorAll<HTMLButtonElement>(".tk-sheet-in button")) b.disabled = true;
    const at = this.el.querySelector('[role="status"]');
    if (at) at.textContent = says;
  }

  private async change(c: Change): Promise<{ ok: boolean; says: string; asks: Asks | null; terminal: boolean }> {
    try {
      const v = (await api.talkPlugin(this.hands.pty, c)) as { ok?: unknown; says?: unknown; asks?: unknown; terminal?: unknown } | null;
      const asks = v?.asks ? asksOf(v.asks) : null;
      const terminal = v?.terminal === true || (!!v?.asks && !asks);
      return { ok: v?.ok === true, says: seen(typeof v?.says === "string" ? v.says : v?.ok === true ? "Done." : "Nothing was changed."), asks, terminal };
    } catch (e) {
      return { ok: false, says: seen(errText(e)), asks: null, terminal: false };
    }
  }

  private offers(words = ""): void {
    const title = "Add a plugin";
    void this.list("plugins offered", title, "/plugin").then((raw) => {
      if (!raw) return;
      const all = pluginsOf(raw).offered;
      const find = h("input", { class: "tk-field", type: "text", value: words, placeholder: "Find a plugin", "aria-label": "Find a plugin", spellcheck: false, autocomplete: "off", "data-first": "" });
      const rows = h("div", { class: "tk-rows" });
      const fill = () => {
        const some = findOffers(all, find.value);
        rows.replaceChildren(
          ...some.slice(0, 60).map((o) => h("div", { class: "tk-set" }, h("div", null, o.name, h("small", null, [o.about, "from " + o.from].filter(Boolean).join(" · "))), this.button("Install …", () => this.install(o, find.value), "tk-quiet", { "aria-label": `Install ${o.name} …` }))),
          ...(some.length > 60 ? [this.p(`${some.length - 60} more. Write a word to find them.`)] : []),
          ...(some.length ? [] : [this.p(all.length ? "No plugin has these words." : "Your marketplaces offer nothing more. A marketplace is added in the terminal.")]),
        );
      };
      find.addEventListener("input", fill);
      fill();
      this.draw(title, find, rows, this.acts(this.button("Back", () => this.plugins(), "tk-quiet"), this.toTerminal("Add a marketplace, in the terminal", "/plugin marketplace add")));
    });
  }

  private install(o: Offer, words: string): void {
    const back = this.button("Back", () => this.offers(words), "tk-quiet", { "data-first": "" });
    const title = `Install ${o.name}?`;
    if (!o.source) return this.draw(title, this.p("Where its files come from cannot be shown here in full. Read it in the terminal, and install it there if you agree."), this.acts(this.toTerminal("Open in the terminal", "/plugin"), back));
    this.draw(
      title,
      o.about && this.p(o.about),
      this.p("Its files come from:"),
      this.exactly(o.source),
      this.p(`This is what the marketplace "${o.from}" says.` + (o.market ? ` The marketplace itself is ${o.market}.` : " Where the marketplace itself comes from is not known here.")),
      this.p("It will be on in all projects of this account. A plugin can run commands on the computer of this session with your rights. Which commands, hooks and servers it brings is not said before it is there, and Tether has not checked it. Install it only if you trust who made it."),
      h("p", { role: "status" }),
      this.acts(this.button("Install", () => void this.put(o.name, { act: "install", id: o.id, scope: "user" })), back),
    );
  }

  /** All of it, and how much there is below what fits. */
  private exactly(text: string): HTMLElement {
    const lines = text.split("\n").length;
    const long = text.length > 300 || lines > 6;
    const box = h("pre", { class: "tk-pre", tabIndex: 0 }, signs(text));
    return h("div", null, box, (long || lines > 1 || text.includes("\t")) && h("small", null, [long && `${text.length} characters${lines > 1 ? ` in ${lines} lines` : ""}: scroll to read all of it.`, lines > 1 && "\u23CE is a new line.", text.includes("\t") && "\u21E5 is a tab."].filter(Boolean).join(" ")));
  }

  private async put(name: string, c: Change): Promise<void> {
    const mine = this.round;
    this.waits("One moment. This can take a minute.");
    const got = await this.change(c);
    if (mine === this.round) this.became(name, got, c);
  }

  private became(name: string, got: Awaited<ReturnType<Panels["change"]>>, c: Change, changed = false): void {
    if (got.asks) this.asksToRun(name, got.asks, c);
    else if (got.terminal) this.draw(`${name} runs a command`, this.p(got.says), this.acts(this.toTerminal("Open in the terminal", "/plugin"), this.button("Back", () => this.plugins("", changed), "tk-quiet")));
    else this.plugins(got.says, changed || got.ok);
  }

  /** Its marketplace wants a command to be run for it. Only this very command is then allowed. */
  private asksToRun(name: string, asks: Asks, c: Change): void {
    this.draw(
      `${name} runs a command`,
      !!c.accept && this.p("This is not the command you said yes to: it has changed since. Read it again.", "tk-warn"),
      this.p("To put this plugin there, its marketplace wants to run this on the computer of this session, with your rights:"),
      this.exactly(asks.command),
      ...asks.more.map(([what, is]) => h("div", null, h("small", null, what), this.exactly(is))),
      h("p", { role: "status" }),
      this.acts(this.button("Run it", () => void this.put(name, { ...c, accept: asks })), this.button("Do not run it", () => this.plugins("Nothing was changed."), "tk-quiet", { "data-first": "" })),
    );
  }

  private rules(): void {
    void this.list("rules", "What Claude may do", "/permissions").then((raw) => raw && this.drawRules(rulesOf(raw)));
  }

  private drawRules(r: Rules): void {
    const line = (what: string, from: string) => h("li", null, h("code", null, what), from && h("small", null, "from " + from));
    this.draw(
      "What Claude may do",
      !r.groups.length && this.p("There is no rule. Claude asks as its mode says."),
      ...r.groups.map((g) => h("section", null, h("h3", null, g.says), h("ul", { class: "tk-rules" }, ...g.rules.map((x) => line(x.rule, x.source))))),
      r.folders.length > 0 && h("section", null, h("h3", null, "Other folders it may use"), h("ul", { class: "tk-rules" }, ...r.folders.map((f) => line(f.path, f.source)))),
      r.more && this.p("There are more rules than are shown here."),
      this.acts(this.toTerminal("Change it in the terminal", "/permissions")),
    );
  }

  // -------------------------------------------------------------- said before

  private history(words = "", all = false): void {
    const mine = this.round;
    const title = "Said before";
    const find = h("input", { class: "tk-field", type: "text", value: words, placeholder: "Find", "aria-label": "Find in what you said before", spellcheck: false, autocomplete: "off", "data-first": "" });
    const list = h("div", { class: "tk-rows" }, this.p("One moment."));
    this.other = () => {
      // An answer for this list comes too late then.
      this.round++;
      this.history(find.value, !all);
    };
    const scope = this.button(all ? "Only this folder" : "All folders", this.other, "tk-quiet", { title: "Ctrl+S" });
    this.draw(title, h("div", { class: "tk-own" }, find, scope), list);
    find.focus();
    let said: Said[] = [];
    const fill = () => {
      const some = findSaid(said, find.value).slice(0, 100);
      list.replaceChildren(
        ...(some.length ? some.map((s) => {
          const b = this.button("", () => (this.shut(), this.hands.fill(s.text), this.hands.focus()), "tk-line-button");
          b.replaceChildren(h("span", null, seen(s.text)), h("small", null, [s.at ? when(s.at) : "", all ? seen(s.folder.split("/").pop() ?? "") : ""].filter(Boolean).join(" · ")));
          return b;
        }) : [this.p(said.length ? "Nothing with these words." : "Nothing was said here before.")]),
      );
    };
    find.addEventListener("input", fill);
    find.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.isComposing || !e.isTrusted) return;
      e.preventDefault();
      const first = findSaid(said, find.value)[0];
      if (first) (this.shut(), this.hands.fill(first.text), this.hands.focus());
    });
    api.talkList(this.hands.pty, all ? "history all" : "history").then((v) => {
      if (mine !== this.round) return;
      said = saidOf(v);
      fill();
    }, (e) => mine === this.round && list.replaceChildren(this.p(seen(errText(e)))));
  }

  // -------------------------------------------------------------- a question beside the talk

  private beside(words = ""): void {
    const mine = this.round;
    const all = this.hands.besides;
    const field = h("textarea", { class: "tk-field tk-beside-ask", rows: 2, placeholder: "Your question", "aria-label": "A question beside the talk", "data-first": "" });
    const rows = h("div", { class: "tk-beside", role: "log", "aria-label": "Questions beside the talk" });
    const drawn = new Map<string, string>();
    const show = () => {
      for (const b of all) {
        const as = JSON.stringify(b);
        if (drawn.get(b.id) === as) continue;
        const had = rows.querySelector(`[data-id="${b.id}"]`);
        const el = h("section", { "data-id": b.id }, h("h3", null, seen(b.question)), b.answer !== null ? this.hands.words(b.answer) : this.p(b.why ?? "Claude thinks about it.", b.why ? "tk-warn" : ""), b.answer !== null && h("div", { class: "tk-under" }, this.button("Copy", () => this.hands.copy(b.answer!), "tk-quiet")));
        if (had) had.replaceWith(el);
        else rows.append(el);
        drawn.set(b.id, as);
        el.scrollIntoView({ block: "nearest" });
      }
    };
    const wait = async (b: Beside) => {
      while (mine === this.round && b.answer === null && !b.why) {
        try {
          const v = (await api.talkBeside(this.hands.pty, b.id)) as { text?: unknown; why?: unknown } | null;
          if (typeof v?.text === "string") b.answer = v.text;
          else if (v) b.why = typeof v.why === "string" ? v.why : "Claude gave no answer.";
        } catch (e) {
          b.why = errText(e);
        }
      }
      if (mine === this.round) show();
    };
    const ask = async () => {
      const question = field.value.trim();
      if (!question) return;
      const b: Beside = { id: crypto.randomUUID().replace(/-/g, ""), question, answer: null };
      field.value = "";
      all.push(b);
      if (all.length > 20) all.shift();
      show();
      try {
        await api.talkBeside(this.hands.pty, b.id, question);
      } catch (e) {
        b.why = errText(e);
        // It is not lost.
        if (mine === this.round && !field.value) field.value = question;
      }
      void wait(b);
    };
    field.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing || !e.isTrusted) return;
      e.preventDefault();
      void ask();
    });
    this.draw(
      "A question beside the talk",
      this.p("A copy of this talk answers, and nothing of it stays in the session. It uses no tools. It does not know the questions that you asked here before. It counts towards your limits like a message."),
      rows,
      h("div", { class: "tk-own" }, field, this.button("Ask", () => void ask(), "btn btn-primary")),
      this.acts(this.toTerminal("Ask in the terminal", "/btw")),
    );
    show();
    for (const b of all) if (b.answer === null && !b.why) void wait(b);
    if (words) {
      field.value = words;
      void ask();
    }
  }

  // -------------------------------------------------------------- back to an earlier message

  /** The person's own messages, and the last time that can be undone. */
  private async places(): Promise<void> {
    const mine = this.round;
    const all = placesOf(this.hands.said());
    this.draw(BACK, this.p("One moment."));
    const last = await api.talkBack(this.hands.pty, { do: "last" }).then(lastOf, () => null);
    if (mine !== this.round) return;
    this.draw(
      BACK,
      last && h("section", { class: "tk-back-last" }, this.p(`You went back at ${new Date(last.at).toLocaleString([], { weekday: "short", hour: "2-digit", minute: "2-digit" })}. The copies of ${files(last.files.length)} from before are still here.`), this.moved(last.files.map((path) => ({ path, says: "" }))), this.acts(this.button("Undo it", () => void this.undo(last.undo)))),
      this.p(all.length ? "Choose a message. You see what would change before anything does." : "You have said nothing here yet that Claude could go back to."),
      h("div", { class: "tk-rows tk-back" }, ...all.map((r) => {
        const b = this.button("", () => this.back(r), "tk-line-button");
        b.replaceChildren(h("span", null, firstLine(r)), h("small", null, r.at ? new Date(r.at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : ""));
        return b;
      })),
      this.acts(this.toTerminal("Go back in the terminal", "/rewind")),
    );
  }

  private moved(all: { path: string; says: string }[]): HTMLElement {
    return h("ul", { class: "tk-back-files", tabIndex: 0, "aria-label": "Files" }, ...all.map((f) => h("li", null, h("code", null, seen(f.path)), f.says && h("small", null, f.says))));
  }

  /** What going back to before this message would change. */
  back(row: Row, other?: unknown): void {
    this.is = "back";
    const mine = ++this.round;
    const quote = h("blockquote", { class: "tk-back-to" }, firstLine(row));
    if (other === undefined) {
      this.draw(BACK, quote, this.p("Claude Code looks what would change."));
      void api.talkBack(this.hands.pty, { do: "look", to: row.id }).then((v) => v ?? {}, (e) => ({ why: errText(e) })).then((v) => mine === this.round && this.back(row, v));
      return;
    }
    const look = lookOf(other);
    const has = "files" in look && look.files.length > 0;
    const talk = this.button("Only the talk", () => void this.go(row, null, true), has ? "btn" : "btn btn-primary");
    this.draw(
      BACK,
      quote,
      (other as { late?: unknown }).late === true && h("p", { class: "tk-warn", role: "alert" }, "Something has changed since you looked, so nothing was done. This is how it stands now."),
      "why" in look && this.p("The files stay as they are. " + seen(look.why)),
      "files" in look && !has && this.p("No file that Claude has changed is different from then."),
      "files" in look && has && h("section", null,
        h("h3", null, `${files(look.files.length)} would change (+${look.inserted} −${look.deleted} lines)`),
        this.moved(look.files.map((f) => ({ path: f.path, says: HOW[f.how][0] }))),
        this.p("Each file goes back whole, also what you or somebody else has written in it since. What commands have done to other files stays. Tether lays a copy aside first, so you can undo this for a week.")),
      this.p("The talk would end before this message, for Claude too. The undo does not bring it back."),
      this.acts(
        "files" in look && has && this.button("Files and talk", () => void this.go(row, look.mark, true), "btn btn-primary"),
        "files" in look && has && this.button("Only the files", () => void this.go(row, look.mark, false)),
        talk,
        this.button("Cancel", () => this.shut(), "btn", { "data-first": "" }),
        this.toTerminal("Go back in the terminal", "/rewind"),
      ),
    );
  }

  private async go(row: Row, mark: string | null, talk: boolean): Promise<void> {
    this.is = "back";
    this.round++;
    this.draw(BACK, this.p("One moment."));
    let v: unknown;
    try {
      v = await api.talkBack(this.hands.pty, { do: "go", to: row.id, mark, talk });
    } catch (e) {
      return this.went(h("p", { class: "tk-warn", role: "alert" }, "Tether does not say that it went back. " + seen(errText(e))), null);
    }
    const now = (v as { other?: object } | null)?.other;
    if (now) return this.back(row, { ...now, late: true });
    const w = wentOf(v);
    if (w?.talk && !row.whole && !row.pictures && row.text) this.hands.draft(row.text);
    if (!w) return this.went(h("p", { class: "tk-warn", role: "alert" }, "Tether could not read what came of it. Look at your files, and in the terminal."), null);
    if (w.talk) {
      this.hands.cut(firstLine(row), w);
      return this.shut();
    }
    this.went(
      h("div", null,
        w.why && h("p", { class: "tk-warn", role: "alert" }, "Claude Code says: " + seen(w.why)),
        ...this.outcome(w.done, w.left),
        talk && h("p", { class: "tk-warn" }, "The talk stays as it is. " + seen(w.talkWhy ?? "Not all of the files went back."))),
      w.undo,
    );
  }

  /** Where the talk ends now, in place of what came after it. */
  ends(cut: Cut): HTMLElement[] {
    const { went, undone } = cut;
    return [
      h("h2", null, "You went back to before this message"),
      h("blockquote", { class: "tk-back-to" }, cut.said),
      ...(undone ? [this.p("The files are again as they were before you went back.")] : this.outcome(went.done, went.left).filter((p) => p instanceof Node) as HTMLElement[]),
      this.p("The talk ends here now, for Claude too." + (went.undo && !undone ? " Undo brings back the files, not the talk." : "")),
      this.p("What was said after it stays in the session's file.", "tk-faint"),
      ...(went.undo && !undone ? [this.acts(this.button("Undo", () => void this.undo(went.undo!)))] : []),
    ];
  }

  private async undo(id: string): Promise<void> {
    this.is = "back";
    this.round++;
    this.draw(BACK, this.p("One moment."));
    try {
      const w = wentOf(await api.talkBack(this.hands.pty, { do: "undo", id }));
      if (w && !w.left.length) this.hands.undone(id);
      this.went(w ? h("div", null, h("h3", null, w.left.length ? "Not all of it could be undone" : "It is undone"), ...this.outcome(w.done, w.left)) : h("p", { class: "tk-warn" }, "Tether could not read what came of it. Look at your files."), w?.undo ?? null);
    } catch (e) {
      this.went(h("p", { class: "tk-warn", role: "alert" }, "Nothing was undone. " + seen(errText(e))), id);
    }
  }

  private outcome(done: Moved[], left: Left[]): Part[] {
    return [
      done.length > 0 && h("h3", null, `Changed: ${files(done.length)}`),
      done.length > 0 && this.moved(done.map((f) => ({ path: f.path, says: HOW[f.how][1] }))),
      left.length > 0 && h("h3", { class: "tk-warn" }, `Not changed: ${files(left.length)}`),
      left.length > 0 && this.moved(left.map((f) => ({ path: f.path, says: seen(f.why) }))),
    ];
  }

  /** It is shown also when the sheet was closed meanwhile: nobody should have to guess what became of the files. */
  private went(what: HTMLElement, undo: string | null): void {
    this.is = "back";
    this.round++;
    this.draw(BACK, what, this.acts(this.button("Done", () => this.shut(), "btn btn-primary", { "data-first": "" }), undo !== null && this.button("Undo", () => void this.undo(undo))));
  }

  // -------------------------------------------------------------- help, and the whole talk

  private help(): void {
    const later = IS_MAC ? "⌘⏎" : "Ctrl+Shift+⏎";
    const keys: [string, string][] = [
      ["⏎", "Send"], [later, "Send when Claude has finished"], ["Shift+⏎", "New line"], ...(IS_MAC ? [] : [["Ctrl+⏎", "Claude reads at once what it has"] as [string, string]]), ["Esc", "Stop the answer"],
      ["/", "Commands"], ["@", "Files"], ["!", "A command of the shell"], ["↑", "What you said before, in an empty box"], ["Ctrl+R", "Find what you said before"],
      ["Ctrl+S", "Put the draft aside, and back"], ["Shift+Tab", "What Claude asks for"], [IS_MAC ? "⌘V" : "Ctrl+V", "Also a picture"], [IS_MAC ? "⌘F" : "Ctrl+Shift+F", "Find on this page"], [IS_MAC ? "⌘J" : "Ctrl+Shift+J", "The terminal, and back"],
    ];
    const go: [string, string][] = [["settings", "Settings"], ["usage", "Context and limits"], ["work", "Work"], ["beside", "Ask beside the talk"], ["back", "Go back"], ["servers", "MCP servers"], ["rules", "What Claude may do"], ["memory", "Memory files"], ["export", "Save this conversation"]];
    const all = this.hands.commands();
    this.draw(
      "Help",
      h("div", { class: "tk-acts" }, ...go.map(([to, label]) => this.button(label, () => (to === "work" ? (this.shut(), this.hands.work()) : this.show(to))))),
      h("dl", { class: "tk-keys" }, ...keys.flatMap(([k, what]) => [h("dt", null, h("kbd", null, k)), h("dd", null, what)])),
      h("details", null, h("summary", null, `Commands (${all.length})`), h("div", { class: "tk-rows" }, ...all.map((c) => {
        const b = this.button("", () => (this.shut(), this.hands.fill(c.name + " "), this.hands.focus()), "tk-line-button");
        b.replaceChildren(h("span", null, c.name), h("small", null, [c.about, c.way === "terminal" && "in the terminal"].filter(Boolean).join(" · ")));
        return b;
      }))),
      this.acts(this.toTerminal("Claude's own help, in the terminal", "/help")),
    );
  }

  private export(says = ""): void {
    const mine = this.round;
    const take = (use: (text: string) => Promise<string>) => async () => {
      for (const b of this.el.querySelectorAll(".tk-sheet-in button")) (b as HTMLButtonElement).disabled = true;
      let out: string;
      try {
        out = await use(await this.hands.everything());
      } catch (e) {
        out = "Nothing was saved. " + errText(e);
      }
      if (mine === this.round) this.export(out);
    };
    this.draw(
      "Save this conversation",
      this.p("All that you and Claude said, as Markdown, with one line for each step. What the steps gave back is not in it."),
      says && this.p(says, "tk-warn"),
      this.acts(
        this.button("Save as a file", () => void take(async (t) => ((await this.hands.save(t)) ? "Saved." : ""))(), "btn btn-primary"),
        this.button("Copy all", () => void take(async (t) => (this.hands.copy(t), "Copied."))()),
        this.toTerminal("Claude's own export, in the terminal", "/export"),
      ),
    );
  }

  // -------------------------------------------------------------- keys

  private key(e: KeyboardEvent): void {
    if (e.isComposing) return;
    const own = (run: () => void) => (e.preventDefault(), e.stopPropagation(), run());
    if (e.key === "Escape") return own(() => this.shut());
    if (this.is === "history" && e.ctrlKey && e.key === "s" && e.isTrusted) return own(this.other);
    if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || e.metaKey || e.ctrlKey || e.altKey || e.target instanceof HTMLSelectElement) return;
    const all = [...this.el.querySelectorAll<HTMLElement>(".tk-sheet-in button:not(:disabled), .tk-sheet-in input:not(:disabled), .tk-sheet-in select, .tk-sheet-in summary")].filter((x) => x.offsetParent);
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = all[at + (e.key === "ArrowDown" ? 1 : -1)];
    if (to) own(() => to.focus());
  }
}
