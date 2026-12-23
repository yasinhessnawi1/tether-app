// The apps in the sidebar. Import-free, so the rules can be table-tested.

export type AppId = "github" | "outlook" | "teams" | "gmail" | "drive" | "calendar";
/** One button. `account` is a name the person gave, empty for the first one. */
export interface AppEntry { app: AppId; account: string; }

interface AppKind { name: string; url: string; /** Apps of one group share a sign-in; without one the app opens in the browser. */ group?: string; }

/** Google does not finish a sign-in in a view like Tether's, so its apps open in the browser. */
export const APPS: Record<AppId, AppKind> = {
  github: { name: "GitHub", url: "https://github.com/", group: "github" },
  outlook: { name: "Outlook", url: "https://outlook.office.com/mail/", group: "microsoft" },
  teams: { name: "Teams", url: "https://teams.microsoft.com/v2/", group: "microsoft" },
  gmail: { name: "Gmail", url: "https://mail.google.com/mail/" },
  drive: { name: "Drive", url: "https://drive.google.com/drive/my-drive" },
  calendar: { name: "Calendar", url: "https://calendar.google.com/calendar/r" },
};
export const APP_IDS = Object.keys(APPS) as AppId[];

export const sameEntry = (a: AppEntry, b: AppEntry) => a.app === b.app && a.account === b.account;
export const entryName = (e: AppEntry) => APPS[e.app].name + (e.account ? " " + e.account : "");
/** Which store of sign-ins the page uses; null for an app that opens in the browser. */
export const entrySite = (e: AppEntry): string | null => (APPS[e.app].group ? "app:" + APPS[e.app].group + ":" + e.account : null);

/** The project's page on GitHub, from its `.git/config`; null when it is not there. An ssh alias such as `github.com-work` counts. */
export function githubPage(gitConfig: string): string | null {
  const origin = /\[remote "origin"\][^[]*?\n\s*url\s*=\s*(\S+)/.exec(gitConfig)?.[1] ?? "";
  const m = /^(?:https:\/\/(?:[^/@]*@)?github\.com\/|(?:ssh:\/\/)?git@github\.com[\w.-]*[:/])([\w.-]+)\/([\w.-]+?)(?:\.git)?\/?$/.exec(origin);
  return m && !/^\.+$/.test(m[1]) && !/^\.+$/.test(m[2]) ? `https://github.com/${m[1]}/${m[2]}` : null;
}

/** The stored buttons; all apps, once each, when nothing was stored. */
export function parseApps(raw: string | null): AppEntry[] {
  try {
    const v: unknown = JSON.parse(raw ?? "null");
    if (Array.isArray(v)) {
      const out: AppEntry[] = [];
      for (const e of v as (Partial<AppEntry> | null)[]) {
        if (!e || !APP_IDS.includes(e.app as AppId) || typeof e.account !== "string") continue;
        const one = { app: e.app as AppId, account: e.account };
        if (!out.some((x) => sameEntry(x, one))) out.push(one);
      }
      return out;
    }
  } catch {
    /* the default */
  }
  return APP_IDS.map((app) => ({ app, account: "" }));
}
