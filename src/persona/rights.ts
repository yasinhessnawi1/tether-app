import { openUrl } from "@tauri-apps/plugin-opener";
import { api, type RightCard, type RightMark, type RightWay } from "../api";
import { h } from "../dom";
import { calmButton } from "./button";
import { quiet } from "./parts";
import { mainLine, notMarked, protectionPage, throughLine, timeOf, unmarked } from "./pure";

export interface Rights {
  el: HTMLElement;
  focus(): void;
}

interface Acts {
  close(): void;
  failed(e: unknown): void;
  went(): void;
  /** It was given or taken back. */
  changed(text: string): void;
}

const MAY = "Sessions may push, merge when the checks passed, and deploy to test and dev, as they do with you.";
const NEVER = [
  "Push by force, or delete anything on the other side.",
  "Production, releases, tags and publishing packages.",
  "Spend money, or write to people.",
  "Skip or turn off checks, or merge past them.",
  "Change what runs on GitHub (.github), the protection of a branch, secrets or rights.",
];
const KNOW = [
  "It counts for turns that a persona or nobody began, in sessions on this computer. In your own turns nothing changes.",
  "While it is given, Tether looks at every turn here that you did not begin, also those that go on by themselves.",
  "The session still keeps to its own mode. Tether only stops holding it back. Where a session asks for no permission at all, a turn that a persona began changes nothing.",
  "A push, a merge or a deploy goes only by itself in its line and in a few plain forms. Every other one waits, and the session is told the form.",
  "Going on by itself needs its own tick above. A session is told only when it has stood still for a quarter of an hour with open tasks on its own list, asks nothing, and its account has room. It is told again only when a file or a commit has changed since, and at most three times while you are away.",
  "It ends when Tether starts again. What you have marked is kept, and counts once you give it again.",
  "Taking it back holds from the next command on, also in a turn that runs. What runs already is not stopped.",
];
const GAPS = [
  "A marked command is known by its words and its folder. What it reaches through a file or a setting elsewhere is not seen.",
  "A workflow is known by its name, its branch and what it is given, and not by its text.",
  "A message counts as yours when you send it with a key that the terminal shows. With another send key, such as F5, that turn counts as nobody's.",
  "What another service does when a branch moves, such as Vercel, Netlify or Pages. Mark a branch from which it publishes yourself.",
  "A test at a pull request counts as harmless when it names no environment, no secret and no write right. A repository can give all workflows write rights by itself.",
  "When the guard of Tether cannot be started, sessions that you opened yourself go on without it.",
  "If the list of the sessions that a persona started is ever damaged, those go on without the guard too when it cannot be started. The card says so then.",
  "Who began a turn is read from the file in which Claude writes down the session. A turn of a persona may name neither that file nor Tether's own folder. A command that hides how it changes them is not seen.",
  "If Tether's own file about this was deleted while Tether was closed, a turn of a persona that still runs in a project without a right is not seen as one.",
];

const there = (...all: (HTMLElement | false | null)[]) => all.filter((x) => !!x) as HTMLElement[];
const list = (all: (string | Node)[]) => h("ul", { class: "psn-lines" }, all.map((l) => h("li", null, l)));

/** What the sessions of a project may do without the person, to read before it is given. Only the button gives it, and exactly what stands here. */
export function mountRights(project: { id: string; name: string }, acts: Acts): Rights {
  let looked = 0;
  let working = false;
  /** As the person has chosen, also when it is drawn again. */
  const marks = new Map<string, RightMark>();
  let first = true;
  /** The same for going on. */
  let goes = false;
  /** All lines that have stood here, so that a mark never goes away with one. */
  const known = new Map<string, RightWay>();

  const back = quiet(h("button", { type: "button", onClick: acts.close }, "Back"));
  const main = h("p", { class: "psn-dim", role: "status" });
  const wall = h("p", { hidden: true });
  const text = h("div", null, h("p", { class: "psn-dim" }, "Looking."));
  const foot = h("div", { class: "psn-foot" });
  const count = h("span", { class: "psn-dim", role: "status" });

  const counts = (c: RightCard) => (count.textContent = notMarked(c.ways, marks));

  /** A branch that the person marks by themselves. */
  const another = (c: RightCard) => {
    const left = c.others.filter((b) => !c.ways.some((w) => w.key === "branch " + b));
    if (!left.length) return null;
    const pick = h("select", { class: "ses-select", "aria-label": "Mark another branch", "data-key": "another" }, h("option", { value: "" }, "Mark another branch"), left.map((b) => h("option", { value: b }, b)));
    pick.addEventListener("change", () => {
      if (!pick.value) return;
      const key = "branch " + pick.value;
      const w: RightWay = { key, kind: "branch", starts: [], why: "Say where it goes. Until you do, it counts as production.", wanted: false, free: true, mark: null };
      marks.set(key, "production");
      c.ways.push(w);
      const row = way(w, c);
      pick.closest(".psn-way")?.before(row);
      pick.closest(".psn-way")?.replaceWith(another(c) ?? "");
      counts(c);
      row.querySelector("select")?.focus();
    });
    return h("div", { class: "psn-session psn-way" }, h("div", { class: "psn-what psn-dim" }, "A push to any other branch goes through, unless it starts something that has no mark. Does something go out from one of them that Tether cannot see? Then mark it."), pick);
  };

  const way = (w: RightWay, c: RightCard) => {
    known.set(w.key, w);
    const choice = h(
      "select",
      { class: "ses-select", "aria-label": `Where this goes: ${w.key}`, "data-key": "way " + w.key },
      h("option", { value: "" }, unmarked(w)),
      h("option", { value: "test" }, "Test or dev"),
      h("option", { value: "production" }, "Production: waits"),
    );
    choice.value = marks.get(w.key) ?? "";
    choice.addEventListener("change", () => {
      if (choice.value === "") marks.delete(w.key);
      else marks.set(w.key, choice.value as RightMark);
      counts(c);
    });
    const about = [w.wanted ? "A session wanted this." : "", w.why ?? "", w.starts.length ? `A push to it starts ${w.starts.join(", ")}.` : ""].filter(Boolean).join(" ");
    return h("div", { class: "psn-session psn-way" }, h("div", { class: "psn-what" }, h("code", null, w.key), about && h("div", { class: "psn-dim" }, about)), choice);
  };

  /** A tick of its own: a right alone sets nothing going. */
  const goOn = (c: RightCard) => {
    const tick = h("input", { type: "checkbox", checked: goes, "data-key": "goes" });
    tick.addEventListener("change", () => (goes = tick.checked));
    return h(
      "div",
      { class: "psn-goes" },
      h("h3", null, "Going on while you are away"),
      h("label", { class: "psn-row" }, tick, h("span", null, `${c.goer} may tell a session here to go on when it has stopped with open tasks on its own list.`)),
      h("p", { class: "psn-dim" }, c.goesNot ?? "You count as away after 20 minutes without a key or the mouse. The words are always the same. They say who sent them, and that they are no go-ahead for anything that waits for you. You see each one on this persona's page, with Stop."),
    );
  };

  const run = async (what: () => Promise<void>, said: string) => {
    if (working) return;
    working = true;
    acts.went();
    try {
      await what();
      acts.changed(said);
    } catch (e) {
      acts.failed(e);
    } finally {
      working = false;
    }
    await look();
    el.focus();
  };

  const draw = (c: RightCard) => {
    if (first) goes = c.goes;
    if (first) for (const w of c.ways) if (w.mark) marks.set(w.key, w.mark);
    first = false;
    // What the person has chosen stays, also when it was not given yet and the card does not name it.
    for (const key of marks.keys()) {
      const was = known.get(key);
      if (!was || c.ways.some((w) => w.key === key)) continue;
      const there = c.others.some((b) => key === "branch " + b);
      c.ways.push(there ? was : { ...was, why: "This is not found here any more. Take its mark away before you give the right." });
    }
    const kinds: [RightWay["kind"], string][] = [["branch", "Branches"], ["workflow", "Workflows on GitHub"], ["script", "Scripts"], ["command", "Commands"]];
    const elsewhere = c.folders.filter((f) => f.worktree && f.elsewhere);
    const given = c.is === "given";
    text.replaceChildren(
      h("div", { class: "psn-sure" }, h("div", null, h("b", { class: given ? "psn-warned" : null }, given ? "Given." : c.is === "ended" ? "Ended when Tether started again." : "Not given."), " ", given && c.since ? `Since ${timeOf(c.since, Date.now())}.` : "Without it, a turn that a persona begins lands nothing here."), ...c.changed.map((l) => h("div", { class: "psn-warned" }, l))),
      h("h3", null, "What it means"),
      h("p", null, MAY),
      h("h3", null, "What waits for you all the same"),
      list(NEVER),
      h("h3", null, "Where"),
      h("div", null, c.repo ? h("code", null, c.repo) : "No repository."),
      main,
      wall,
      h("ul", { class: "psn-paths" }, c.folders.filter((f) => !elsewhere.includes(f)).map((f) => h("li", null, f.folder, f.worktree && h("span", { class: "psn-dim" }, " (worktree)")))),
      ...(elsewhere.length ? [h("div", null, "These worktrees lie elsewhere and belong to it:"), h("ul", { class: "psn-paths" }, elsewhere.map((f) => h("li", null, f.folder)))] : []),
      h("h3", null, "Where each of these goes"),
      h("p", { class: "psn-dim" }, "Tether does not guess from a name. Mark each one once. What is not marked waits, and the session is told so."),
      ...kinds.flatMap(([kind, title]) => {
        const all = c.ways.filter((w) => w.kind === kind);
        const more = kind === "branch" ? another(c) : null;
        return all.length || more ? [h("h5", null, title), ...all.map((w) => way(w, c)), ...there(more)] : [];
      }),
      ...(c.ways.length ? [] : [h("div", { class: "psn-dim" }, "None is found here.")]),
      goOn(c),
      ...c.loose.map((l) => h("p", { class: "psn-warned" }, l)),
      ...(c.whyNot ? [h("p", { class: "psn-warned" }, c.whyNot)] : []),
      foot,
      h(
        "details",
        { class: "psn-gaps", open: !!text.querySelector<HTMLDetailsElement>(".psn-gaps")?.open },
        h("summary", null, "What the guard cannot see"),
        h("p", null, "The guard stops mistakes. It does not stop somebody who hides a command on purpose."),
        h("p", null, "The strongest help is the protection of the main branch on GitHub."),
        list([...GAPS, ...c.gaps.map((g) => h("span", null, g.what, " ", h("span", { class: "psn-dim" }, "Such as "), ...g.suchAs.flatMap((s, n) => [n ? ", " : "", h("code", null, s)])))]),
        h("h5", null, "Good to know"),
        list(KNOW),
      ),
      h("h3", null, "What it let through"),
      ...(c.problem ? [h("div", { class: "psn-warned" }, c.problem)] : []),
      ...(c.through.odd ? [h("div", { class: "psn-warned" }, `${c.through.odd} ${c.through.odd === 1 ? "line" : "lines"} of this list cannot be read. Something else has written there.`)] : []),
      ...(c.through.last.length
        ? there(
            h("ul", { class: "psn-lines" }, c.through.last.slice(0, 5).map((t) => h("li", null, throughLine(t, Date.now())))),
            c.through.last.length > 5 && h("details", null, h("summary", { class: "psn-dim" }, `${c.through.last.length - 5} more`), h("ul", { class: "psn-lines" }, c.through.last.slice(5).map((t) => h("li", null, throughLine(t, Date.now()))))),
            c.through.all > c.through.last.length && h("div", { class: "psn-dim" }, `The newest ${c.through.last.length} of ${c.through.all}.`),
            h("div", { class: "psn-dim" }, "Let through, which does not say that it arrived."),
          )
        : [h("div", { class: "psn-dim" }, "Nothing yet.")]),
    );
    counts(c);
    // Only a hand gives it. What a page does by itself is no click.
    const byHand = (what: () => void) => (e?: Event) => void (e?.isTrusted && what());
    const give = calmButton(given ? "Give it as it stands here now" : "Give this right", byHand(() => void run(() => api.personaRightGive(project.id, c.seen, Object.fromEntries(marks), goes), given ? "The right is given as it stands on the card." : `Sessions of ${project.name} may now push, merge and deploy to test.`)), "give");
    const take = h("button", { class: "ses-btn ses-small", type: "button", "data-key": "take", onClick: () => void run(() => api.personaRightTake(project.id), "The right is taken back.") }, "Take it back");
    foot.replaceChildren(...there(given && take, !c.whyNot && give, !c.whyNot && count));
    main.textContent = "";
    wall.hidden = true;
    if (!c.repo) return;
    const repo = c.repo;
    const n = looked;
    main.textContent = "Looking at GitHub.";
    void api.personaRightMain(c.repo).then((m) => {
      if (n !== looked) return;
      const moved = !!m.branch && !c.ways.some((w) => w.key === "branch " + m.branch);
      main.textContent = mainLine(m) + (moved ? ` It is the main branch there now, and this computer knows another one. Run "git remote set-head origin --auto" in the folder, and read this card once more.` : "");
      main.classList.toggle("psn-warned", moved || m.is === "no");
      const page = protectionPage(repo, m);
      if (page) wall.replaceChildren(h("button", { class: "ses-btn ses-small", type: "button", "data-key": "wall", title: page, onClick: () => void openUrl(page).catch(acts.failed) }, "Open its branch protection on GitHub"));
      wall.hidden = !page;
    }, () => n === looked && (main.textContent = mainLine({ branch: null, is: "unknown" })));
  };

  const look = async () => {
    const n = ++looked;
    // What stood here is not what would be given now.
    foot.replaceChildren();
    try {
      const c = await api.personaRightCard(project.id);
      if (n === looked) draw(c);
    } catch (e) {
      if (n === looked) acts.failed(e);
    }
  };

  const el = h("div", { class: "psn-page psn-rights", tabIndex: -1 }, h("div", { class: "psn-head" }, h("h2", { class: "psn-at" }, `What sessions of ${project.name} may do without you`), back), text);
  // Escape leads back, as on the other pages. In an open choice it closes that.
  el.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || e.isComposing) return;
    e.preventDefault();
    e.stopPropagation();
    acts.close();
  });
  void look();
  return { el, focus: () => el.focus() };
}
