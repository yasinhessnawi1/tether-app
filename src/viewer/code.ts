import { EditorView, basicSetup } from "codemirror";
import { Compartment, EditorState, Prec, type Extension } from "@codemirror/state";
import { keymap } from "@codemirror/view";
import { indentWithTab } from "@codemirror/commands";
import { LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { api, type TextFile } from "../api";
import { h, clear } from "../dom";
import type { Viewer, ViewerHost } from "./types";
import { codeStyle } from "./hues";
import { lineEndings } from "./lines";
import { button, errText, message, fmtSize } from "./ui";
import { detectEol, sameStamp, toDiskText, toEditorText, type Eol, type Stamp } from "./pure";

export interface LoadInfo {
  /** Only the beginning of the file was read. */
  truncated: boolean;
  /** The file is not valid UTF-8; the text shown is a lossy decoding. */
  lossy: boolean;
  size: number;
}

export interface TextPaneOpts {
  /** After the first load and after every reload from disk. */
  onLoaded?(text: string, info: LoadInfo): void;
  onSaved?(text: string): void;
  onError?(err: string): void;
  /** Where the banners go; default is the top of the pane itself. */
  banners?: HTMLElement;
  /** Read this much of the file; 2 MB when left out. */
  maxBytes?: number;
}

export interface TextPane {
  el: HTMLElement;
  /** true when the text was loaded into an editor. */
  ready: Promise<boolean>;
  /** The editor's text, with "\n" line endings. */
  getText(): string;
  info(): LoadInfo | null;
  isDirty(): boolean;
  gotoLine(line: number): void;
  /** Resolves true when the file was written. */
  save(): Promise<boolean>;
  /** Read the file again and replace the editor's text. Edits that were not saved come back with undo. */
  reload(): Promise<void>;
  /** Compare the file on disk with what was read: a clean pane reloads, a dirty one asks. */
  checkDisk(): Promise<void>;
  measure(): void;
  focus(): void;
  dispose(): void;
}

function themeExt(theme: "dark" | "light"): Extension {
  const chrome = EditorView.theme(
    {
      "&": { backgroundColor: "var(--bg)", color: "var(--fg)" },
      ".cm-gutters": {
        backgroundColor: "var(--bg)",
        color: "var(--fg-faint)",
        borderRight: "1px solid var(--border)",
      },
      ".cm-activeLineGutter": { backgroundColor: "var(--bg-hover)" },
      // see-through, or it hides what is selected in this line
      ".cm-activeLine": { backgroundColor: "color-mix(in srgb, var(--fg) 5%, transparent)" },
      ".cm-cursor": { borderLeftColor: "var(--fg)" },
      "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
        backgroundColor: "var(--t-select)",
      },
      ".cm-panels": { backgroundColor: "var(--bg-elev)", color: "var(--fg)" },
      ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--border)" },
      ".cm-panels.cm-panels-bottom": { borderTop: "1px solid var(--border)" },
      ".cm-textfield": {
        backgroundColor: "var(--bg-input)",
        color: "var(--fg)",
        border: "1px solid var(--border)",
      },
      ".cm-button": {
        backgroundImage: "none",
        backgroundColor: "var(--bg-input)",
        color: "var(--fg)",
        border: "1px solid var(--border)",
      },
      ".cm-tooltip": {
        backgroundColor: "var(--bg-raised)",
        color: "var(--fg)",
        border: "1px solid var(--border)",
      },
    },
    { dark: theme === "dark" },
  );
  return [Prec.highest(chrome), syntaxHighlighting(codeStyle)];
}

const baseTheme = EditorView.theme({
  "&": { height: "100%", fontSize: "var(--text)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "1.5", overflow: "auto" },
  ".cm-content": { fontFamily: "var(--font-mono)" },
  ".cm-gutters": { fontFamily: "var(--font-mono)" },
});

type Ask = "save" | "changed" | "gone";

/**
 * A CodeMirror editor bound to one file. It loads the file, tracks the dirty state, saves with
 * Cmd+S, and never writes over a file that is not the one it read.
 */
export function createTextPane(host: ViewerHost, opts: TextPaneOpts = {}): TextPane {
  const notice = h("div", { class: "ed-banner", style: { display: "none" } });
  const conflict = h("div", { class: "ed-banner ed-banner-ask", style: { display: "none" } });
  const cmHost = h("div", { class: "ed-cm" });
  const el = h("div", { class: "ed-code" }, cmHost);
  if (opts.banners) opts.banners.append(notice, conflict);
  else el.prepend(notice, conflict);

  const themeComp = new Compartment();
  const langComp = new Compartment();
  let lang: Extension = [];
  let view: EditorView | null = null;
  let info: LoadInfo | null = null;
  /** What the file looked like when it was last read or written by this pane. */
  let stamp: Stamp | null = null;
  let eol: Eol = "\n";
  let dirty = false;
  let disposed = false;
  let failed = false;
  let pendingLine: number | null = null;
  let saving = false;
  let busy = false;
  let asking: Ask | null = null;
  /** The state on disk the user chose to ignore, so the same change is not asked about twice. */
  let acked: Stamp | "gone" | null = null;

  const readOnly = (): boolean => !!info && (info.truncated || info.lossy);

  const setDirty = (d: boolean): void => {
    dirty = d;
    host.setDirty(d);
  };

  const hideAsk = (): void => {
    asking = null;
    conflict.style.display = "none";
    clear(conflict);
  };

  const ask = (kind: Ask, seen?: Stamp): void => {
    clear(conflict);
    const act = (label: string, name: string, run: () => void): HTMLElement => {
      const b = button(label, run);
      b.dataset.act = name;
      return b;
    };
    const reloadBtn = act("Reload", "reload", () => void reload());
    let text: string;
    let buttons: HTMLElement[];
    if (kind === "save") {
      text = host.name + " changed on disk after it was opened here. Nothing was written.";
      buttons = [
        act("Overwrite", "overwrite", () => {
          hideAsk();
          void save(true);
        }),
        reloadBtn,
        act("Cancel", "cancel", hideAsk),
      ];
    } else if (kind === "changed") {
      text = host.name + " changed on disk, and it has unsaved edits here.";
      buttons = [
        reloadBtn,
        act("Keep mine", "keep", () => {
          acked = seen ?? null;
          hideAsk();
        }),
      ];
    } else {
      text = host.name + " no longer exists on disk. Saving writes it again.";
      buttons = [
        act("Keep it open", "keep", () => {
          acked = "gone";
          hideAsk();
        }),
      ];
    }
    conflict.append(h("span", { class: "ed-banner-text" }, text), ...buttons);
    conflict.style.display = "";
    asking = kind;
  };

  const save = async (force = false): Promise<boolean> => {
    if (!view || disposed || saving) return false;
    if (readOnly()) {
      host.ctx.toast((info?.lossy ? "Not UTF-8" : "File is truncated") + ": opened read-only, not saved", "hint");
      return false;
    }
    // Nothing to write, unless the file is known to be gone and the user wants it back.
    const gone = asking === "gone" || acked === "gone";
    if (!dirty && !force && !gone) return true;
    saving = true;
    const doc = view.state.doc;
    const text = doc.toString();
    try {
      // It is written again, as the banner says, but not over one that came back meanwhile.
      const anew = force || (gone && !(await api.fsStat(host.machine, host.path)).exists);
      if (disposed) return false;
      const st = await api.fsWriteText(
        host.machine,
        host.path,
        toDiskText(text, eol),
        anew ? undefined : stamp?.mtimeMs,
        anew ? undefined : stamp?.size,
      );
      if (disposed) return true;
      // Without the new stamp the next save would be refused as CHANGED.
      stamp = { mtimeMs: st.mtimeMs, size: st.size };
      acked = null;
      hideAsk();
      if (view && view.state.doc.eq(doc)) setDirty(false);
      opts.onSaved?.(text);
      return true;
    } catch (e) {
      if (disposed) return false;
      const msg = errText(e);
      if (msg === "CHANGED") ask("save");
      else host.ctx.toast("Save failed: " + msg, "error");
      return false;
    } finally {
      saving = false;
    }
  };

  const makeState = (text: string, cursor = 0): EditorState => {
    const exts: Extension[] = [
      basicSetup,
      Prec.high(
        keymap.of([
          {
            key: "Mod-s",
            preventDefault: true,
            run: () => {
              void save();
              return true;
            },
          },
        ]),
      ),
      keymap.of([indentWithTab]),
      baseTheme,
      themeComp.of(themeExt(host.ctx.theme())),
      lineEndings(text),
      langComp.of(lang),
      EditorView.updateListener.of((u) => {
        if (u.docChanged && !readOnly()) setDirty(true);
      }),
    ];
    // Read-only but focusable, so the text can be searched and copied.
    if (readOnly()) exts.push(EditorState.readOnly.of(true));
    return EditorState.create({
      doc: text,
      selection: { anchor: Math.min(Math.max(0, cursor), text.length) },
      extensions: exts,
    });
  };

  /**
   * Put a freshly read file into the editor. A new state also drops the undo history of the old text,
   * but not over unsaved edits: undo brings those back.
   */
  const show = (file: TextFile): void => {
    info = { truncated: !!file.truncated, lossy: !!file.lossy, size: file.size };
    stamp = { mtimeMs: file.mtimeMs, size: file.size };
    eol = detectEol(file.text);
    const text = toEditorText(file.text);
    const notes: string[] = [];
    if (info.lossy) notes.push("Not UTF-8: opened read-only.");
    if (info.truncated) {
      notes.push("This file is large (" + fmtSize(file.size) + "): only the beginning is shown and it is read-only.");
    }
    notice.textContent = notes.join(" ");
    notice.style.display = notes.length ? "" : "none";
    if (!view) {
      clear(cmHost);
      view = new EditorView({ parent: cmHost, state: makeState(text) });
      host.ctx.emit("menu-moved", undefined);
    } else if (view.state.doc.toString() !== text || view.state.readOnly !== readOnly()) {
      const v = view;
      const top = v.scrollDOM.scrollTop;
      const { head } = v.state.selection.main;
      if (dirty && !readOnly() && !text.includes("\r")) {
        v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: text }, selection: { anchor: Math.min(head, text.length) } });
      } else v.setState(makeState(text, head));
      requestAnimationFrame(() => {
        if (view === v) v.scrollDOM.scrollTop = top;
      });
    }
    failed = false;
    acked = null;
    hideAsk();
    setDirty(false);
    opts.onLoaded?.(text, info);
  };

  /** `auto`: a reload nobody asked for, which must not take edits typed while the file was read. */
  const reload = async (auto = false): Promise<void> => {
    if (disposed || busy) return;
    if (!view) {
      if (failed) host.reload();
      return;
    }
    busy = true;
    try {
      const before = stamp;
      const file = await api.fsReadText(host.machine, host.path, opts.maxBytes);
      if (disposed) return;
      if (auto && (dirty || saving || stamp !== before)) {
        if (asking !== "save") ask("changed", { mtimeMs: file.mtimeMs, size: file.size });
        return;
      }
      show(file);
    } catch (e) {
      if (disposed) return;
      const msg = errText(e);
      if (msg === "BINARY") host.showBinary();
      else host.ctx.toast("Could not reload " + host.name + ": " + msg, "error");
    } finally {
      busy = false;
    }
  };

  const checkDisk = async (): Promise<void> => {
    if (disposed || busy || saving) return;
    if (!view) {
      if (failed) host.reload();
      return;
    }
    let changed = false;
    busy = true;
    try {
      const st = await api.fsStat(host.machine, host.path);
      if (disposed) return;
      if (!st.exists) {
        if (acked !== "gone" && asking !== "save") ask("gone");
      } else if (sameStamp(st, stamp)) {
        acked = null;
        if (asking) hideAsk();
      } else if (!dirty) changed = true;
      else if (asking !== "save" && !(acked !== "gone" && sameStamp(acked, st))) {
        ask("changed", { mtimeMs: st.mtimeMs, size: st.size });
      }
    } catch (e) {
      // Not knowing is not "unchanged": the stamp stays, and a save is still checked by the backend.
      console.warn("stat failed", host.path, e);
    } finally {
      busy = false;
    }
    if (changed) await reload(true);
  };

  const gotoLine = (line: number): void => {
    if (!view) {
      pendingLine = line;
      return;
    }
    try {
      const n = Math.max(1, Math.min(Math.floor(line) || 1, view.state.doc.lines));
      const l = view.state.doc.line(n);
      view.dispatch({
        selection: { anchor: l.from, head: l.to },
        effects: EditorView.scrollIntoView(l.from, { y: "center" }),
      });
      view.focus();
    } catch (e) {
      console.warn("gotoLine", e);
    }
  };

  const loadLanguage = async (): Promise<void> => {
    try {
      const { languages } = await import("@codemirror/language-data");
      const name = host.name.toLowerCase().endsWith(".jsonl") ? "x.json" : host.name;
      const desc = LanguageDescription.matchFilename(languages, name);
      if (!desc) return;
      lang = await desc.load();
      if (view && !disposed) view.dispatch({ effects: langComp.reconfigure(lang) });
    } catch (e) {
      console.warn("language load failed", e);
    }
  };

  const offTheme = host.ctx.on("theme", (t) => {
    try {
      view?.dispatch({ effects: themeComp.reconfigure(themeExt(t)) });
    } catch (e) {
      console.warn(e);
    }
  });

  const offSize = host.ctx.on("text-size", () => view?.requestMeasure());

  const fail = (title: string, msg: string): false => {
    failed = true;
    clear(cmHost);
    cmHost.append(message(title, msg));
    opts.onError?.(msg);
    return false;
  };

  const ready = (async (): Promise<boolean> => {
    let file: TextFile;
    try {
      file = await api.fsReadText(host.machine, host.path, opts.maxBytes);
    } catch (e) {
      if (disposed) return false;
      const msg = errText(e);
      if (msg === "BINARY") {
        host.showBinary();
        return false;
      }
      return fail("Could not open " + host.name, msg);
    }
    if (disposed) return false;
    try {
      show(file);
      void loadLanguage();
      if (pendingLine != null) {
        const l = pendingLine;
        pendingLine = null;
        requestAnimationFrame(() => gotoLine(l));
      }
      return true;
    } catch (e) {
      return fail("Could not show " + host.name, errText(e));
    }
  })();

  return {
    el,
    ready,
    getText: () => (view ? view.state.doc.toString() : ""),
    info: () => info,
    isDirty: () => dirty,
    gotoLine,
    save: () => save(),
    reload: () => reload(),
    checkDisk,
    measure: () => view?.requestMeasure(),
    focus: () => view?.focus(),
    dispose() {
      disposed = true;
      offTheme();
      offSize();
      notice.remove();
      conflict.remove();
      try {
        view?.destroy();
      } catch {
        /* ignore */
      }
      view = null;
    },
  };
}

/** Default viewer: the code editor alone. */
export function createCodeViewer(host: ViewerHost): Viewer {
  const pane = createTextPane(host);
  host.body.append(pane.el);
  return {
    dispose: () => pane.dispose(),
    gotoLine: (l) => pane.gotoLine(l),
    shown: () => pane.measure(),
    refresh: () => void pane.checkDisk(),
    save: () => void pane.save(),
  };
}
