import type { AppCtx } from "../ctx";

/** What a viewer gets from the tab that hosts it. */
export interface ViewerHost {
  ctx: AppCtx;
  machine: string;
  path: string;
  name: string;
  /**
   * The folder a web page belongs to when a link led to it: that of the page the person opened
   * first. Its files and links may lie anywhere in it. Without one it is the page's own folder.
   */
  root?: string;
  /** Content area of the tab (position: relative, fills the pane). */
  body: HTMLElement;
  /** Slim toolbar on the right of the tab strip, visible while the tab is active. */
  toolbar: HTMLElement;
  setDirty(dirty: boolean): void;
  /** Replace the current viewer with the binary fallback. */
  showBinary(): void;
  /** Build this tab's viewer again from the file on disk (discards the current one). */
  reload(): void;
}

export interface Viewer {
  dispose(): void;
  gotoLine?(line: number): void;
  /** Called when the tab becomes visible again. */
  shown?(): void;
  /** The file may have changed on disk: look, and show the current content. One stat, no timer. */
  refresh?(): void;
  /** Cmd+S while the editor itself does not have the focus (Preview mode). */
  save?(): void;
  /** Saves the document as a PDF; null while it cannot be. */
  pdf?(): (() => void) | null;
}
