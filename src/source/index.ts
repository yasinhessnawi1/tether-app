import { api } from "../api";
import type { AppCtx } from "../ctx";
import { HERE } from "../platform";
import { errText } from "../sessions/modal";
import type { News } from "../../scripts/claude-watch/form.mjs";
// The task is part of Tether. Nothing that was downloaded gets into it.
import task from "../../scripts/claude-watch/task.md?raw";
import { madeFor, offer, question, type SourceNews } from "./pure";

const LS_SKIP = "tether.source.skip";
const FIRST_MS = 90_000;
const EVERY_MS = 6 * 3600_000;
const ID = "claude code is new";

/** The word in the line for messages. */
export const tell = (ctx: AppCtx, news: News, found: SourceNews, act: () => void): void =>
  ctx.notice(ID, {
    text: `Claude Code ${news.to} is out, and Tether is made for ${madeFor(news, found)}`,
    title: "You see this because the source of Tether is on this computer.",
    button: "Look…",
    act,
  });

export const choose = (ctx: AppCtx, news: News, found: SourceNews, account: string): Promise<string | null> =>
  ctx.choose(question(news, found, account), {
    title: "Claude Code " + news.to,
    choices: [
      { id: "skip", label: "Not for this version" },
      { id: "start", label: "Start the session that gets Tether ready", primary: true },
    ],
  });

export const untell = (ctx: AppCtx): void => ctx.notice(ID, null);

/** For whoever has the source of Tether here: says that Claude Code has a new version, and offers the session that gets Tether ready. */
export function mountSource(ctx: AppCtx): void {
  let busy = false;

  const look = async (): Promise<void> => {
    const found = await api.sourceNews();
    const news = offer(found, localStorage.getItem(LS_SKIP));
    if (news && found) tell(ctx, news, found, () => void ask(news, found));
    else untell(ctx);
  };

  const ask = async (news: News, found: SourceNews): Promise<void> => {
    if (busy) return;
    busy = true;
    try {
      const accounts = (await api.listProfiles("local")).filter((p) => p.loggedIn);
      const account = accounts.find((p) => p.active) ?? accounts[0];
      if (!account) return ctx.toast("No account is signed in on " + HERE + ".", "hint");
      const yes = await choose(ctx, news, found, account.name);
      if (yes === "skip") localStorage.setItem(LS_SKIP, news.to);
      if (yes === "start") {
        ctx.toast("Getting the source of Tether. The session starts when it is here.");
        const cwd = await api.sourceBegin(news.to);
        const title = "Claude Code " + news.to;
        ctx.newSession({ machine: "local", envConfigDir: account.envConfigDir, cwd, title, profileName: account.name, args: ["--name", title, "--", task] });
      }
      if (yes) untell(ctx);
    } catch (e) {
      ctx.toast("Could not start: " + errText(e), "error");
    } finally {
      busy = false;
    }
  };

  const again = async (): Promise<void> => {
    // Offline, or not in the form of news: nothing that the person can do about.
    await look().catch((e: unknown) => void api.log("warn", "news of Claude Code: " + errText(e)));
    window.setTimeout(() => void again(), EVERY_MS);
  };
  window.setTimeout(() => void again(), FIRST_MS);
}
