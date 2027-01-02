// Where the person writes to a session: the box with its menus and pictures, what waits until Claude has
// finished, Stop, and under the box how Claude works now.
import { h } from "../dom";
import { IS_MAC, mainKey } from "../platform";
import { commandsOf, files, folderOf, isForeign, isLong, mayWalk, mention, modeName, nearest, ownWay, pick, tokens, when, wordAt, wordsOf, type Command, type Now, type Said } from "./lists";
import { Menu } from "./menu";
import type { Facts } from "./pure";
import type { Picture, Queue } from "./queue";
import { quoteView } from "../say";
import { quoteOf, unquoted, type Said as Quoted } from "../say/pure";
import { isPlain, NOT_PLAIN, seen } from "../unseen";

export interface Saying { text: string; run?: boolean; pictures?: string[] }

export interface BoxHands {
  send(what: Saying): void;
  stop(): void;
  /** what stands in Claude's own box goes away */
  empty(): void;
  /** Something of the page: a list, a menu, or what a command of the same name does here. */
  sheet(which: string, words?: string): void;
  /** Claude's commands; null when it does not say. */
  commands(): Promise<unknown>;
  /** What lies in a folder, seen from where the session runs. */
  folder(path: string): Promise<{ name: string; isDir: boolean }[]>;
  history(): Promise<Said[]>;
  /** Lays a picture where the session can read it. Its name. */
  picture(data: string): Promise<string>;
  /** Into what stands under the box. False: nothing is there. */
  down(): boolean;
  give(what: { path: string } | { name: string; data: string }): Promise<{ path?: string; picture?: string; data?: string }>;
  pickFiles(): Promise<string[]>;
  /** Speaking: the button, and Space held in the empty box. */
  voice: { el: HTMLElement; byKey: boolean; speaks: boolean; press(): Promise<void>; end(): void };
}

const LATER = IS_MAC ? "⌘⏎" : "Ctrl+Shift+⏎";
/** A box of more lines scrolls. */
const MOST_PX = 240;
const MOST_BYTES = 10 * 1024 * 1024;
const KINDS = ["image/png", "image/jpeg", "image/gif", "image/webp"];

const base64 = (f: Blob): Promise<string> =>
  new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(String(r.result).replace(/^[^,]*,/, ""));
    r.onerror = () => fail(new Error("it could not be read"));
    r.readAsDataURL(f);
  });

export class Box {
  readonly el: HTMLElement;
  private readonly field = h("textarea", { class: "tk-write", placeholder: "Message Claude", "aria-label": "Message Claude" });
  private readonly menu = new Menu(this.field);
  private readonly note = h("div", { class: "tk-note-line", role: "status", hidden: true });
  private readonly theirs = h("div", { class: "tk-note-line", role: "status", hidden: true });
  private readonly list = h("div", { class: "tk-waiting", hidden: true });
  private readonly chips = h("div", { class: "tk-chips", hidden: true });
  private readonly quoted = h("div", { class: "tk-quoted", hidden: true });
  private readonly hint = h("span", { class: "tk-faint" });
  private readonly go = h("button", { class: "btn btn-primary", type: "button", "data-agent": "never" }, "Send");
  private readonly stopIt = h("button", { class: "btn", type: "button", "data-agent": "never", hidden: true, title: "Stop this answer (Esc)" }, "Stop");
  private readonly row = h("div", { class: "tk-row", role: "group", "aria-label": "How Claude works here" });
  private whose = "";
  private busy = false;
  private facts: Facts | null = null;
  private now: Now | null = null;
  private shown = "";
  private rowIs = "";
  private all: Command[] = commandsOf(null);
  private asked = false;
  /** How often the menu was asked for: an answer that comes late is for a word that is gone. */
  private round = 0;
  private past: Said[] = [];
  private pastAt = -1;
  private readonly sets: (text: string) => void;
  /** Files on their way to the session. */
  private readonly comes: string[] = [];

  constructor(private readonly queue: Queue, private readonly hands: BoxHands, private readonly changed: () => void) {
    this.field.rows = 1;
    this.field.value = queue.kept.draft;
    this.field.addEventListener("input", () => {
      this.pastAt = -1;
      if (this.ofFile && !this.field.value) this.say("");
      this.keep();
      void this.look();
    });
    this.field.addEventListener("keydown", (e) => this.key(e));
    this.field.addEventListener("keyup", (e) => e.key === " " && this.letGo());
    this.field.addEventListener("blur", () => (this.menu.shut(), this.letGo()));
    this.field.addEventListener("click", () => void this.look());
    this.field.addEventListener("paste", (e) => this.paste(e));
    // A button that goes away with its press leaves the keyboard here.
    this.go.addEventListener("click", () => (this.focus(), this.send(false)));
    this.stopIt.addEventListener("click", () => (this.focus(), hands.stop()));
    this.el = h("div", { class: "tk-box", "data-agent": "never" }, this.list, this.theirs, this.note, this.menu.el, h("div", { class: "tk-field-box" }, this.quoted, this.chips, this.field, h("div", { class: "tk-box-foot" }, this.hint, hands.voice.el, this.stopIt, this.go)), this.row);
    queue.box = this.sets = (text) => {
      this.field.value = text;
      this.menu.shut();
      this.drawChips();
      this.fit();
      this.changed();
    };
    this.draw();
    this.drawRow();
    this.drawChips();
  }

  focus(): void {
    this.field.focus({ preventScroll: true });
  }

  /** Space is held there and speaks. */
  private spaced = false;

  private letGo(): void {
    if (!this.spaced) return;
    this.spaced = false;
    this.hands.voice.end();
  }

  /** What the person has said, where the mark stands. Nothing that stood there goes away. */
  spoken(text: string): void {
    const words = seen(text);
    if (!this.el.isConnected) return this.later((this.queue.kept.draft && !/\s$/.test(this.queue.kept.draft) ? " " : "") + words);
    const at = this.field.selectionEnd;
    this.field.setSelectionRange(at, at);
    this.put((at && !/\s$/.test(this.field.value.slice(0, at)) ? " " : "") + words + (/^\S/.test(this.field.value.slice(at)) ? " " : ""));
  }

  /** Puts words into the box, where the mark stands. They are not sent. */
  put(text: string): void {
    this.field.setRangeText(text, this.field.selectionStart, this.field.selectionEnd, "end");
    this.keep();
  }

  get isEmpty(): boolean {
    return !this.field.value.trim();
  }

  /** In place of all that stands there: something the person said before, with whatever hides in it made visible. */
  fill(text: string): void {
    this.field.value = seen(text);
    this.field.setSelectionRange(this.field.value.length, this.field.value.length);
    this.menu.shut();
    this.keep();
  }

  /** From a list. What was written is not lost by it. */
  pick(text: string): void {
    this.fill(this.queue.picked(seen(text)));
  }

  /** Escape is for the menu first. */
  escape(): boolean {
    if (!this.menu.isOpen) return false;
    this.menu.shut();
    return true;
  }

  private keep(): void {
    this.queue.write(this.field.value);
    this.fit();
    this.drawChips();
    this.changed();
  }

  /** That line is about a file in the box, and goes with it. */
  private ofFile = false;

  /** A line above the box, with what can be done about it. */
  say(text: string, ...acts: [string, () => void][]): void {
    this.ofFile = false;
    this.note.hidden = !text;
    this.note.replaceChildren(text, ...acts.map(([label, run]) => this.small(label, "", () => {
      this.say("");
      run();
    })));
  }

  see(facts: Facts | null): void {
    const live = this.facts?.live;
    this.facts = facts;
    this.busy = this.queue.going;
    // Another program can have other commands.
    if (facts?.live && !live) this.asked = false;
    const who = facts?.theirs ?? "";
    if (who !== this.whose) {
      this.whose = who;
      this.theirs.hidden = !who;
      this.theirs.replaceChildren(...(who ? [`These words in Claude's own box are from ${who}, not yours.`, this.small("Empty the box", "", () => this.hands.empty())] : []));
    }
    this.draw();
    this.drawRow();
  }

  /** Mode, effort, context and limits as Claude says them. */
  tell(now: Now | null): void {
    this.now = now;
    this.drawRow();
  }

  /** Claude has named it, and it is none of its own. */
  foreign(text: string): boolean {
    return isForeign(text, this.all);
  }

  get commands(): readonly Command[] {
    return this.all;
  }

  async loadCommands(): Promise<void> {
    if (this.asked || !this.facts?.live) return;
    this.asked = true;
    const raw = await this.hands.commands().catch(() => null);
    if (raw) this.all = commandsOf(raw);
    else this.asked = false;
  }

  private small(label: string, title: string, run: () => void): HTMLElement {
    const b = h("button", { class: "tk-quiet", type: "button", title, "aria-label": label === "×" ? title : undefined, "data-agent": "never" }, label);
    b.addEventListener("click", () => (this.focus(), run()));
    return b;
  }

  // -------------------------------------------------------------- menus

  private async look(): Promise<void> {
    const mine = ++this.round;
    const word = () => (this.field.selectionStart === this.field.selectionEnd ? wordAt(this.field.value, this.field.selectionStart) : null);
    const w = word();
    if (!w) return this.menu.shut();
    if (w.sign === "/") {
      const show = () => {
        this.menu.show("Commands", pick(this.all, w.word, w.first).map((c) => ({
          label: c.name,
          about: c.about,
          tag: c.way === "terminal" ? "in the terminal" : undefined,
          run: (send) => this.take(w.from, c.name + " ", send && w.first && !c.words),
        })));
      };
      show();
      if (this.asked || !this.facts?.live) return;
      await this.loadCommands();
      if (mine === this.round && document.activeElement === this.field) show();
      return;
    }
    const [dir] = folderOf(w.word);
    const all = await this.hands.folder(dir).catch(() => []);
    if (mine !== this.round || document.activeElement !== this.field) return;
    this.menu.show("Files", files(all, w.word).map((f) => ({
      label: f.name + (f.folder ? "/" : ""),
      run: () => {
        this.take(w.from, mention(f), false);
        // A folder goes on with what is in it.
        if (f.folder) void this.look();
      },
    })));
  }

  /** The word that was written becomes this one. */
  private take(from: number, text: string, send: boolean): void {
    this.field.setRangeText(text, from, this.field.selectionStart, "end");
    this.keep();
    if (send) this.send(false);
  }

  // -------------------------------------------------------------- keys

  private key(e: KeyboardEvent): void {
    if (e.isComposing || this.menu.key(e)) return;
    const only = !e.metaKey && !e.altKey && !e.shiftKey;
    const own = (run: () => void) => (e.preventDefault(), run());
    const empty = !this.field.value;
    if (e.key === " " && only && !e.ctrlKey) {
      if (this.spaced) return own(() => {});
      // The first one was typed before anybody could know that it is held.
      if (e.repeat && this.field.value === " " && e.isTrusted && this.hands.voice.byKey) {
        return own(() => {
          this.field.value = "";
          this.keep();
          this.spaced = true;
          void this.hands.voice.press();
        });
      }
    }
    // On the page alone: Claude sees it once it is sent.
    if (empty && this.suggested && only && !e.ctrlKey && (e.key === "Tab" || e.key === "ArrowRight")) own(() => this.fill(this.suggested));
    else if (e.key === "ArrowDown" && !e.ctrlKey && only && this.pastAt < 0 && this.field.selectionStart === this.field.value.length && this.hands.down()) e.preventDefault();
    else if (e.key === "j" && e.ctrlKey && only) own(() => this.put("\n"));
    else if (e.key === "s" && e.ctrlKey && only) own(() => this.aside());
    else if (e.key === "r" && e.ctrlKey && only) own(() => this.hands.sheet("history", this.field.value));
    // With a question there the keyboard walks back to its card, and no mode can be changed.
    else if (e.key === "Tab" && e.shiftKey && this.facts?.state !== "asks" && !e.ctrlKey && !e.metaKey && !e.altKey) own(() => this.hands.sheet("mode"));
    else if (e.key === "?" && empty && !e.ctrlKey && !e.metaKey) own(() => this.hands.sheet("help"));
    else if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !e.ctrlKey && only && (this.pastAt >= 0 ? mayWalk(this.field.value, this.past, this.pastAt) : empty && e.key === "ArrowUp")) own(() => void this.walk(e.key === "ArrowUp" ? 1 : -1));
    // On a Mac these write letters.
    else if (!IS_MAC && e.altKey && !e.ctrlKey && !e.metaKey && ["p", "o", "t"].includes(e.key)) own(() => this.hands.sheet({ p: "model", o: "fast", t: "settings" }[e.key]!, e.key === "t" ? "thinking" : ""));
    else if (e.key === "Backspace" && empty && this.queue.pictures.length) own(() => this.drop(this.queue.pictures[this.queue.pictures.length - 1]));
    else if (e.key === "Enter") {
      const later = IS_MAC ? e.metaKey : e.ctrlKey && e.shiftKey;
      if (e.ctrlKey && !e.shiftKey && !e.metaKey && !e.altKey) return own(() => !e.repeat && this.hands.sheet("now")); // a Mac opens its own menu with this one
      // A new line.
      if (!later && (e.shiftKey || e.altKey || mainKey(e) || e.ctrlKey)) return;
      own(() => !e.repeat && this.send(later));
    }
  }

  /** Through what was said before in this folder. It only fills the box. */
  private async walk(by: number): Promise<void> {
    if (this.pastAt < 0) this.past = await this.hands.history().catch(() => []);
    // The list took its time, and the person may have written meanwhile, here or on a newer page.
    if (!this.el.isConnected || !mayWalk(this.field.value, this.past, this.pastAt)) return;
    const to = this.pastAt + by;
    if (to >= this.past.length) return;
    this.fill(to < 0 ? "" : this.past[to].text);
    this.pastAt = Math.max(-1, to);
  }

  /** Puts the draft aside, and brings it back into an empty box. */
  private aside(): void {
    const { kept } = this.queue;
    const text = this.field.value;
    if (!text.trim() && !kept.aside) return;
    const back = kept.aside ?? "";
    if (text.trim() && back) return this.say("Something is put aside already.", ["Swap them", () => ((kept.aside = text), this.fill(back))]);
    kept.aside = text.trim() ? text : null;
    this.field.value = back;
    this.keep();
  }

  // -------------------------------------------------------------- pictures and long pastes

  private paste(e: ClipboardEvent): void {
    const data = e.clipboardData;
    const all = [...(data?.files ?? [])];
    const text = data?.getData("text/plain") ?? "";
    // With files a file manager puts their names there. A program that gives text and its picture means the text.
    const names = text.split(/\r\n?|\n/).filter(Boolean).map((l) => l.split(/[\\/]/).pop());
    if (all.length && (!text || names.every((n) => all.some((f) => f.name === n)))) {
      e.preventDefault();
      for (const f of all) void (KINDS.includes(f.type) ? this.addPicture(f) : this.addPasted(f));
    } else if (isLong(text)) {
      e.preventDefault();
      this.put(this.queue.fold(text.replace(/\r\n?/g, "\n")));
    }
  }

  /** Files of this computer: a path for a session here, a copy for one elsewhere, and pictures as pictures. */
  async addFiles(paths: readonly string[]): Promise<void> {
    for (const path of paths) {
      if (!isPlain(path)) {
        this.say(NOT_PLAIN);
        continue;
      }
      const name = path.split("/").pop() || path;
      const done = this.adding(name);
      try {
        const got = await this.hands.give({ path });
        if (got.picture && this.facts?.live) {
          const kind = KINDS.find((k) => k.endsWith(got.picture!.split(".").pop()!.replace("jpg", "jpeg"))) ?? "";
          this.queue.pictures.push({ name: got.picture, title: name, url: `data:${kind};base64,${got.data ?? ""}` });
        } else this.putPath(got.path ?? path);
      } catch (e) {
        this.wrong(name, e);
      }
      done();
    }
  }

  /** Nobody says where it came from, so the session gets a copy. */
  private async addPasted(f: File): Promise<void> {
    const name = seen(f.name);
    if (f.size > MOST_BYTES) return this.say(`${name} is larger than 10 MB. Drop it here, or choose it with "+ File".`);
    const done = this.adding(name);
    try {
      const put = this.putPath((await this.hands.give({ name: f.name, data: await base64(f) })).path ?? "");
      if (put) {
        this.say(`Claude gets a copy of ${name}. Drop the file here if it should work on the file itself.`);
        this.ofFile = true;
      }
    } catch (e) {
      this.wrong(name, e);
    }
    done();
  }

  /** A path that the session knows. False when it could put words there that nobody sees. */
  putPath(path: string): boolean {
    if (!path || !isPlain(path)) return this.say(NOT_PLAIN), false;
    // Another page of the same session is there by now, with the words that were written since.
    if (!this.el.isConnected) return this.later(` "${path}" `), true;
    const at = this.field.selectionStart;
    // In quotes: a path at the beginning would look like a command.
    this.put((at && !/\s$/.test(this.field.value.slice(0, at)) ? " " : "") + `"${path}" `);
    return true;
  }

  private later(words: string): void {
    const { queue } = this;
    queue.write(queue.kept.draft + words);
    // Its own box is not on any page any more, and this sets the one that is.
    if (queue.box !== this.sets) queue.box?.(queue.kept.draft);
  }

  private adding(name: string): () => void {
    this.comes.push(name);
    this.drawChips();
    this.fit();
    return () => {
      this.comes.splice(this.comes.indexOf(name), 1);
      this.drawChips();
      this.fit();
    };
  }

  private wrong(name: string, e: unknown): void {
    this.say(`${name} was not added: ${e instanceof Error ? e.message : String(e)}`);
  }

  private async addPicture(f: File): Promise<void> {
    if (!this.facts?.live) return this.say("Pictures need the live link to this session, which is not there. Paste it in the terminal.", ["Go to the terminal", () => this.hands.sheet("terminal")]);
    if (!KINDS.includes(f.type)) return this.say("Claude Code takes PNG, JPEG, GIF and WebP. This is something else.");
    const p: Picture = { name: "", title: f.name || "Picture", url: URL.createObjectURL(f) };
    this.queue.pictures.push(p);
    this.drawChips();
    this.fit();
    try {
      p.name = await this.hands.picture(await base64(f));
    } catch (e) {
      this.drop(p);
      this.say("The picture was not added: " + (e instanceof Error ? e.message : String(e)));
    }
    this.drawChips();
    this.fit();
  }

  private drop(p: Picture): void {
    const at = this.queue.pictures.indexOf(p);
    if (at < 0) return;
    this.queue.pictures.splice(at, 1);
    URL.revokeObjectURL(p.url);
    this.drawChips();
    this.fit();
  }

  /** The next message is a reply to this one. */
  reply(s: Quoted): void {
    this.queue.quote(quoteOf(s));
    this.drawChips();
    this.fit();
    this.focus();
  }

  private drawQuote(): void {
    const { quote } = unquoted(this.queue.kept.quote ?? "");
    const had = this.quoted.contains(document.activeElement);
    this.quoted.hidden = !quote;
    this.quoted.replaceChildren(...(quote ? [quoteView(quote.mine, quote.on, seen(quote.words)), this.small("×", "Do not reply to it", () => (this.queue.quote(null), this.drawChips(), this.focus()))] : []));
    if (had) this.focus();
  }

  private drawChips(): void {
    this.drawQuote();
    const pictures = this.queue.pictures.map((p) =>
      h("span", { class: "tk-chip" }, h("img", { src: p.url, alt: "" }), h("span", null, p.name ? seen(p.title) : "Adding"), this.small("×", "Remove this picture", () => this.drop(p))),
    );
    const folds = this.queue.folds(this.field.value).map((f) =>
      h("span", { class: "tk-chip" }, h("span", null, f.mark.slice(1, -1)), this.small("Open", "Put the text itself into the box", () => {
        this.field.value = this.field.value.replace(f.mark, () => f.text);
        this.keep();
      })),
    );
    const aside = this.queue.kept.aside ? [h("span", { class: "tk-chip" }, h("span", null, "Put aside"), this.small("Bring back", "Ctrl+S", () => this.aside()))] : [];
    const comes = this.comes.map((name) => h("span", { class: "tk-chip" }, h("span", null, "Adding " + seen(name))));
    const all = [...pictures, ...comes, ...folds, ...aside];
    const had = this.chips.contains(document.activeElement);
    this.chips.hidden = !all.length;
    this.chips.replaceChildren(...all);
    if (had) this.focus();
  }

  // -------------------------------------------------------------- sending

  private send(later: boolean): void {
    const written = this.field.value;
    const pictures = this.queue.pictures.map((p) => p.name);
    if ((!written.trim() && !pictures.length) || this.busy || this.off || this.comes.length || pictures.includes("")) return;
    this.say("");
    this.menu.shut();
    const text = this.queue.unfold(written);
    const own = pictures.length ? null : ownWay(text);
    if (own) {
      this.queue.sent(written);
      return this.hands.sheet(own, own === "stay" ? text.trim() : wordsOf(text) || undefined);
    }
    const whole = this.queue.whole(written);
    if (later && this.facts?.state !== "prompt") {
      this.queue.add(whole, pictures, this.foreign(text));
      this.queue.sent(written);
      this.queue.shown();
      this.drawChips();
      this.draw();
    } else this.hands.send({ text: whole, pictures });
  }

  /** Its height is that of its text. */
  fit(): void {
    this.field.style.height = "auto";
    this.field.style.height = Math.min(MOST_PX, this.field.scrollHeight) + "px";
    const { pictures } = this.queue;
    this.go.disabled = this.busy || (!this.field.value.trim() && !pictures.length) || this.off || !!this.comes.length || pictures.some((p) => !p.name);
  }

  /** Nothing can be sent now. What is written stays. */
  private get off(): boolean {
    return this.facts?.state === "ended" || !!this.facts?.away;
  }

  /** In the empty box, dim. It is only a word of Claude's until the person takes it. */
  private get suggested(): string {
    return this.facts?.state === "prompt" && !this.facts.away ? seen(this.facts.suggests ?? "").trim() : "";
  }

  private draw(): void {
    const s = this.facts?.state;
    this.field.placeholder = this.suggested || "Message Claude";
    this.field.setAttribute("aria-description", this.suggested ? "Suggested: " + this.suggested + ". Tab takes it." : "");
    const { all, held } = this.queue;
    const as = JSON.stringify([s, this.facts?.live, this.facts?.away, this.busy, held, all, this.suggested]);
    if (as === this.shown) return;
    this.shown = as;
    this.stopIt.hidden = s !== "answers" || !!this.facts?.away;
    const next = s === "answers" && this.facts?.live;
    this.go.textContent = this.busy ? "Sending" : (s === "answers" && !next) || s === "asks" ? "When finished" : "Send";
    this.hint.textContent = this.facts?.away ? "No line to the other computer. What you write stays here." : next ? `⏎ Claude reads it next · ${LATER} when finished` : s === "answers" ? `⏎ or ${LATER}: sent when Claude has finished` : s === "asks" ? "Sent after your answer" : s === "ended" ? "This session has ended" : this.suggested ? "Tab takes the suggestion · / commands · @ files" : "/ commands · @ files · ? help";
    this.list.hidden = !all.length;
    const act = (label: string, title: string, run: () => void) => this.small(label, title, () => {
      run();
      this.draw();
    });
    this.list.replaceChildren(
      h("div", { class: "tk-waiting-head" }, held ? "Not sent" : s === "asks" ? "Sent after your answer" : "Sent when Claude has finished", held && act("Send now", "One after the other, each time Claude has finished", () => this.queue.hold(false))),
      ...all.map((w, i) =>
        h("div", { class: "tk-wait" }, h("span", null, (w.pictures?.length ? (w.pictures.length === 1 ? "1 picture " : w.pictures.length + " pictures ") : "") + w.text), i > 0 && act("↑", "Before the one above", () => this.queue.up(w.id)), act("Change", "Back into the box", () => {
          const was = this.queue.take(w.id);
          if (was === null) return;
          for (const name of was.pictures ?? []) this.queue.pictures.push({ name, title: "Picture", url: "" });
          this.put((this.field.value.trim() ? "\n" : "") + was.text);
          this.focus();
        }), act("Remove", "It is not sent", () => void this.queue.take(w.id))),
      ),
    );
    this.fit();
  }

  private drawRow(): void {
    const f = this.facts;
    const n = f?.live ? this.now : null;
    // Only one that Claude has just named: a wrong one would be worse than none.
    const mode = n?.mode ?? null;
    const used = n?.tokens ?? f?.context ?? null;
    const limit = nearest(n?.limits ?? []);
    const off = !f || f.state === "ended" || !!f.away;
    const as = JSON.stringify([mode, f?.model, n, used, off]);
    if (as === this.rowIs) return;
    this.rowIs = as;
    const button = (to: string, label: string, says: string, warn = false) => {
      const b = h("button", { class: "tk-quiet" + (warn ? " is-warn" : ""), type: "button", title: says, "aria-label": says + ": " + label, "aria-haspopup": "dialog", disabled: off, "data-agent": "never" }, label);
      b.dataset.to = to;
      b.addEventListener("click", () => this.hands.sheet(to));
      return b;
    };
    const add = h("button", { class: "tk-quiet", type: "button", title: "Give Claude files or pictures. You can also drop or paste them here.", "aria-label": "Add files or pictures", disabled: off, "data-agent": "never" }, "+ File");
    add.addEventListener("click", (e) => e.isTrusted && void this.hands.pickFiles().then((all) => (this.focus(), this.addFiles(all))));
    const had = this.row.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.to : undefined;
    this.row.replaceChildren(
      button("mode", mode ? modeName(mode) : "Mode", "What Claude asks for", mode === "bypassPermissions"),
      button("model", f?.model ?? "Model", "Model"),
      button("effort", n?.effort ? "Effort " + n.effort : "Effort", "How hard it thinks"),
      button("usage", used === null ? "Context" : tokens(used) + (n?.window ? " of " + tokens(n.window) : " tokens"), "How full its memory is", (n?.percent ?? 0) >= 80),
      ...(limit ? [button("usage", limit.name + " " + Math.round(limit.percent) + "%" + (limit.percent >= 80 && limit.resets ? ", until " + when(limit.resets) : ""), "Your limit", limit.percent >= 80)] : []),
      add,
    );
    if (had) this.row.querySelector<HTMLElement>(`[data-to="${had}"]`)?.focus();
  }
}
