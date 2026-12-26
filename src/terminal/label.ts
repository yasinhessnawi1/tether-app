// What a tab's header says. Import-free, so it can be table-tested.

export interface Label { title: string; sub: string; badge: string }

/** First path parts of github.com that are pages of its own, not owners. */
const GITHUB_OWN = new Set(["about", "account", "apps", "codespaces", "collections", "contact", "copilot", "customer-stories", "dashboard", "discussions", "enterprise", "events", "explore", "features", "gist", "issues", "login", "logout", "marketplace", "new", "notifications", "organizations", "password_reset", "pricing", "projects", "pulls", "search", "security", "sessions", "settings", "signup", "site", "sponsors", "stars", "topics", "trending", "watching"]);
const PARTS: Record<string, string> = { pulls: "Pull requests", issues: "Issues", actions: "Actions", projects: "Projects", wiki: "Wiki", security: "Security", pulse: "Insights", graphs: "Insights", settings: "Settings", releases: "Releases", discussions: "Discussions", commits: "Commits", branches: "Branches", tags: "Tags", packages: "Packages" };

const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1).replace(/[-_]/g, " ");

/** Owner, repository and the part of it that a GitHub address shows; null for any other site. */
export function githubPlace(url: string): { title: string; part: string } | null {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return null;
  }
  if (u.protocol !== "https:" || u.hostname !== "github.com") return null;
  let p: string[];
  try {
    p = u.pathname.split("/").filter(Boolean).map((x) => decodeURIComponent(x).replace(/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, " "));
  } catch {
    return null;
  }
  if (!p.length) return { title: "", part: "" };
  if (p[0] === "orgs" && p[1]) return { title: p[1], part: p[2] ? (PARTS[p[2]] ?? capital(p[2])) : "" };
  if (GITHUB_OWN.has(p[0].toLowerCase())) return { title: "", part: PARTS[p[0]] ?? capital(p[0]) };
  if (!p[1]) return { title: p[0], part: "" };
  const [owner, repo, kind, ...rest] = p;
  const at = (): string => {
    if (!kind) return "";
    if ((kind === "pull" || kind === "issues" || kind === "discussions") && /^\d+$/.test(rest[0] ?? "")) return "#" + rest[0];
    if (kind === "blob") return rest.length > 1 ? rest[rest.length - 1] : "";
    if (kind === "tree") return rest.length > 1 ? rest[rest.length - 1] : (rest[0] ?? "");
    if (kind === "commit") return (rest[0] ?? "").slice(0, 7);
    return PARTS[kind] ?? capital(kind);
  };
  return { title: owner + "/" + repo, part: at() };
}

/**
 * The header of a page's tab. `name` is the button or account it was opened with, `title` what the
 * page calls itself: "(3) Teams" gives a 3 on the tab.
 */
export function pageLabel(p: { url: string; title: string; name: string; home?: string }): Label {
  const n = /^\((\d{1,4}\+?)\)\s+(.+)$/.exec(p.title);
  const badge = n && n[1] !== "0" ? n[1] : "";
  const title = n ? n[2] : p.title;
  const at = githubPlace(p.url);
  if (at) {
    // "GitHub School": the account's own name in Tether; the first one has none
    const account = p.name.replace(/^GitHub\s*/, "");
    return { title: at.title || "GitHub", sub: [at.part, account].filter(Boolean).join(" · "), badge };
  }
  return { title, sub: p.home ? "" : p.name, badge };
}

const number = (badge: string) => parseInt(badge, 10) || 0;
/** More is waiting on the page than before. */
export const isNews = (was: string, now: string): boolean => number(now) > number(was);

/** The header of a terminal's tab: while it asks something, the question takes the place of the account. One whose program is gone says so. */
export function programLabel(title: string, subtitle: string | undefined, st: { state: string; msg: string } | null, ended = false): Label {
  if (ended) return { title, sub: ["ended", subtitle].filter(Boolean).join(" · "), badge: "" };
  const badge = st?.state === "blocked" ? "Asks you" : st?.state === "error" ? "Error" : "";
  return { title, sub: (badge && st?.msg) || subtitle || "", badge };
}
