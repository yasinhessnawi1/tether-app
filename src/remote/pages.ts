// A claude.ai page in a tab of its own. The page is a native web view laid over the tab's
// pane, so it is hidden, never unloaded, while another tab is in front. Several accounts
// and several pages of one account can be open together. Only its URL and title are known here.
import { listen } from "@tauri-apps/api/event";
import { api, type ViewRect } from "../api";
import type { AppCtx, PageInfo } from "../ctx";
import { keepSiteSize, siteSize } from "../look";
import { siteName, type Step } from "../look/pure";
import { errText } from "../sessions/modal";
import { covered, type MenuItem } from "../ui/menu";
import { quoted } from "../ui/messages-pure";
import { accountKey, namedTitle, pageTitle, plainTitle } from "./pure";

const POLL_MS = 1000;

export interface PageHooks {
  onTitle(title: string): void;
  onUrl(url: string): void;
}

const byLabel = new Map<string, PageView>();
let front: PageView | null = null;
let placed = "";
let queue: Promise<void> = Promise.resolve();

/** Calls run one after another, each for the state at its turn. */
function enqueue(run: () => Promise<void>, failed: (e: unknown) => void): void {
  queue = queue.then(run).catch((e) => {
    placed = "";
    failed(e);
  });
}

/** Show, move or hide the native view to match what the window shows. */
function sync(): void {
  enqueue(
    async () => {
      // the view lies over the page, dialogs and menus included: it steps aside for them
      const p = front;
      const r = p?.rect() ?? null;
      if (!p || !r || covered(r)) {
        if (placed !== "hidden") await api.remoteViewHide(document.hasFocus());
        placed = "hidden";
        return;
      }
      const want = p.info.id + " " + JSON.stringify(r);
      if (want === placed) return;
      if (placed.startsWith(p.info.id + " ")) await api.remoteViewPlace(p.account, p.info.id, r);
      else byLabel.set(await api.remoteViewShow(p.account, p.info.id, p.info.url, r), p);
      placed = want;
    },
    (e) => front?.fail(errText(e)),
  );
}

/** Another size for the site in front. False when no page is there to be seen. */
export function sizePage(step: Step): boolean {
  if (!front?.rect()) return false;
  front.size(step);
  return true;
}

let noSize: (why: string) => void = () => {};
let started = false;
/** Once per page load. `open` gets a link of claude.ai's own that asks for a new tab. */
export function startPages(ctx: AppCtx, open: (from: PageInfo, url: string) => void): void {
  if (started) return;
  started = true;
  const failed = (e: unknown) => void api.log("error", "page views: " + errText(e)).catch(() => undefined);
  listen<[string, string]>("tether://remote-title", ({ payload }) => byLabel.get(payload[0])?.titled(payload[1])).catch(failed);
  listen<[string, string]>("tether://remote-new-tab", ({ payload }) => {
    const from = byLabel.get(payload[0]);
    if (from) open(from.info, payload[1]);
  }).catch(failed);
  listen<[string, string]>("tether://remote-blocked", ({ payload }) => {
    // A page can try this again and again.
    const page = byLabel.get(payload[0])?.info;
    const site = page?.site && (siteName(page.url) || page.name);
    if (site) ctx.heard("page " + site, site + ": not opened, because it is not a secure page: " + quoted(payload[1].slice(0, 120)));
  }).catch(failed);
  noSize = (why) => ctx.toast("The size of web pages cannot be changed here: " + why, "error");
  ctx.on("text-size", () => front?.fitSize());
  window.addEventListener("resize", sync);
  document.addEventListener("tether:modal", sync);
  ctx.on("page-go", (url) => front?.go(url));
  sync(); // a reload of this page must not leave a view lying over it
}

/** What a tab needs from its content; the terminal has the same methods. */
export class PageView {
  readonly running = false;
  readonly ptyId = null;
  readonly taken = false;
  private timer = 0;
  /** The size its page is shown at, in percent; a view starts with the page's own. */
  private shownAt = 100;
  private readonly resized: ResizeObserver | null = null;

  constructor(
    private readonly host: HTMLElement,
    readonly info: PageInfo,
    private readonly hooks: PageHooks,
  ) {
    if (typeof ResizeObserver !== "undefined") {
      this.resized = new ResizeObserver(() => front === this && sync());
      this.resized.observe(host);
    }
  }

  get account(): string {
    return this.info.site ? "web:" + this.info.site : accountKey("local", this.info.configDir);
  }

  rect(): ViewRect | null {
    const r = this.host.getBoundingClientRect();
    if (r.width < 2 || r.height < 2) return null;
    return { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height), viewport: window.innerHeight };
  }

  show(): void {
    front = this;
    this.host.textContent = "";
    sync();
    this.fitSize();
    this.poll();
  }

  size(step: Step): void {
    keepSiteSize(siteName(this.info.url), step);
    this.fitSize();
  }

  /** The size of its site, which a link may have changed. */
  fitSize(): void {
    enqueue(
      async () => {
        const size = siteSize(siteName(this.info.url));
        if (size === this.shownAt || front !== this) return;
        this.shownAt = size;
        await api.remoteViewZoom(this.account, this.info.id, size / 100);
      },
      (e) => noSize(errText(e)),
    );
  }

  /** For the menu of its tab. */
  sizes(): MenuItem[] {
    return [
      { label: "Larger", action: () => this.size(1), separatorBefore: true },
      { label: "Smaller", action: () => this.size(-1) },
      { label: "100%", on: siteSize(siteName(this.info.url)) === 100, action: () => this.size(0) },
    ];
  }

  hide(): void {
    window.clearTimeout(this.timer);
    if (front !== this) return;
    front = null;
    sync();
  }

  go(url: string): void {
    enqueue(() => api.remoteViewNavigate(this.account, this.info.id, url), (e) => this.fail(errText(e)));
  }

  titled(raw: string): void {
    const { site, home, name } = this.info;
    this.hooks.onTitle(!site ? pageTitle(raw) : home ? namedTitle(name, raw) : plainTitle(raw) || name);
  }

  fail(why: string): void {
    this.host.textContent = "This page could not be shown: " + why;
  }

  dispose(): void {
    this.hide();
    this.resized?.disconnect();
    for (const [label, p] of byLabel) if (p === this) byLabel.delete(label);
    enqueue(() => api.remoteViewClose(this.account, this.info.id), () => undefined);
  }

  focus(): void {}
  markSeen(): void {}
  reattach(): void {}
  renote(): void {}
  sendText(): void {}

  private poll(): void {
    window.clearTimeout(this.timer);
    if (front !== this) return;
    sync(); // catches a move that changed no size
    api
      .remoteViewUrl(this.account, this.info.id)
      .then((u) => {
        if (front !== this || !u) return;
        this.hooks.onUrl(u);
        this.fitSize();
      })
      .catch(() => undefined)
      .then(() => {
        if (front === this) this.timer = window.setTimeout(() => this.poll(), POLL_MS);
      });
  }
}
