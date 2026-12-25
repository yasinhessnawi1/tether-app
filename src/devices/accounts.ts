import "./devices.css";
import { api, type Machine } from "../api";
import type { AppCtx } from "../ctx";
import { h } from "../dom";
import { errText, openModal } from "../sessions/modal";
import { placeAccounts, type Placed } from "./pure";
import { HERE } from "../platform";

const INSTALL = "curl -fsSL https://claude.ai/install.sh | bash";

/** Choose accounts of this Mac to sign in on another machine, each through Claude's own sign-in. */
export function openAccountsDialog(ctx: AppCtx, m: Machine): void {
  const name = m.label || m.id;
  const modal = openModal({ title: "Accounts on " + name, width: 480 });
  const later = h("button", { class: "ses-btn", type: "button" }, "Not now");
  later.addEventListener("click", () => modal.close());
  modal.footer.append(later);
  modal.body.replaceChildren(h("div", { class: "ses-hint" }, "Looking at the accounts…"));

  const load = async () => {
    const [here, there, about] = await Promise.all([api.listProfiles("local"), api.listProfiles(m.id, true), api.machineAbout(m.id)]);
    if (!modal.isOpen()) return;
    if (!about.claude) {
      const install = h("button", { class: "ses-btn ses-primary", type: "button" }, "Install Claude Code");
      install.addEventListener("click", () => {
        modal.close();
        ctx.openShell(m.id, "~", INSTALL);
        ctx.toast("When it is installed, choose Accounts for " + name + " under Devices.");
      });
      modal.body.replaceChildren(
        h("p", null, `Claude Code is not installed on ${name}. This runs Anthropic's installer there, in a terminal you can follow:`),
        h("code", null, INSTALL),
      );
      modal.footer.replaceChildren(later, install);
      return;
    }
    const rows = placeAccounts(here, there).map((p) => {
      const box = h("input", { type: "checkbox" });
      box.checked = p.done;
      box.disabled = p.done;
      return { p, box };
    });
    const go = h("button", { class: "ses-btn ses-primary", type: "button" }, "Sign in");
    const pick = () => {
      go.disabled = !rows.some((r) => r.box.checked && !r.p.done);
    };
    go.addEventListener("click", () => {
      modal.close();
      void signIn(ctx, m, rows.filter((r) => r.box.checked && !r.p.done).map((r) => r.p));
    });
    modal.body.replaceChildren(
      h("p", null, rows.length ? `Which accounts do you want to use on ${name}?` : "No account is signed in on " + HERE + "."),
      ...rows.map(({ p, box }) => {
        box.addEventListener("change", pick);
        return h("label", { class: "ses-inline dev-account" }, box, h("span", null, p.name), h("span", { class: "ses-hint" }, p.done ? "already signed in there" : (p.email ?? "")));
      }),
      h("div", { class: "ses-hint" }, "For each one the sign-in page opens in your browser. If it shows a code, paste it into the terminal here. They are signed out again when you remove the machine here, or type tether uninstall there. Removed under Installed apps on Windows, Tether leaves them signed in."),
    );
    modal.footer.replaceChildren(later, go);
    pick();
  };
  load().catch((e) => {
    if (modal.isOpen()) modal.body.replaceChildren(h("div", { class: "dev-error" }, errText(e)));
  });
}

/** One after the other: two sign-in pages at once are easily mixed up. */
async function signIn(ctx: AppCtx, m: Machine, all: Placed[]): Promise<void> {
  const name = m.label || m.id;
  for (const p of all) {
    try {
      const home = await api.fsHome(m.id);
      let env = p.envConfigDir;
      if (p.add) {
        env = home.replace(/\/+$/, "") + p.add.slice(1);
        await api.addProfile(m.id, env, p.name);
      }
      await api.noteSignIn(m.id, env);
      await new Promise<void>((resolve) =>
        ctx.newSession({
          machine: m.id, envConfigDir: env, cwd: home, title: "Log in: " + p.name, keepWorkspace: true, profileName: p.name,
          args: ["auth", "login", ...(p.email ? ["--email", p.email] : [])], onExit: resolve,
        }),
      );
      const now = (await api.listProfiles(m.id, true)).find((x) => x.envConfigDir === env);
      if (!now?.loggedIn) {
        ctx.toast(`${p.name} was not signed in on ${name}. Choose Accounts under Devices to try again.`, "error");
        return;
      }
      // The browser may be signed in to another account than the one that was asked for.
      if (p.email && now.email && now.email.toLowerCase() !== p.email.toLowerCase()) {
        ctx.toast(`${now.email} was signed in on ${name} instead of ${p.email}. Switch the account in your browser, then log in again under Accounts & machines.`, "error");
        return;
      }
    } catch (e) {
      ctx.toast(`Could not sign in ${p.name} on ${name}: ` + errText(e), "error");
      return;
    }
  }
  ctx.toast((all.length === 1 ? all[0].name + " is" : all.length + " accounts are") + " signed in on " + name + ".");
}
