// The card at the top of the screen in every state it has, for pictures and checks. It is a window of its own that
// grows only while another app is in front, and dictation needs a voice: so its page is shown in a frame here, with
// a backend that answers from this table and notes what it is asked for.
import type { Ask, NotchState, Put, Question, Way } from "./notch/pure";

const ask = (id: number, tool: string, input: unknown, more: Partial<Ask> = {}): Ask => ({ id, tab: "pty-" + id, session: "s" + id, cwd: "/code/garden-map", tool, input, at: 0, machine: "local", label: "", long: false, away: false, ways: [], agent: "", sent: null, ignored: false, doubt: false, ...more });
const way = (id: string, label: string, more: Partial<Way> = {}): Way => ({ id, label, what: "", words: false, main: false, ...more });
const asked = (question: string, options: [string, string][], multiSelect = false) => ({ question, header: "", multiSelect, options: options.map(([label, description]) => ({ label, description })) }) as unknown as Question;

const YES = way("yes", "Allow once", { main: true });
const NO = [way("no", "No", { words: true }), way("stop", "No, and stop"), way("terminal", "Answer in the terminal")];
const ALWAYS = way("always", "Yes, and always allow this", { what: "For all commands that begin with: pnpm migrate\nIn this project, on this computer" });
const run = ask(1, "Bash", { command: "pnpm migrate --to 14", description: "Move the table" }, { ways: [YES, ALWAYS, ...NO] });
const LONG = Array.from({ length: 34 }, (_, i) => `echo "row ${i + 1}: beans, kale and herbs" >> beds.csv`).join("\n");
const one = [asked("Which colour should the legend have?", [["Green", "As the beds in the plan"], ["Grey", "It stays in the background"], ["None", ""]])];
const two = [asked("Which beds come first?", [["North", "Beans and peas"], ["South", "Kale"]], true), asked("Print it too?", [["Yes", ""], ["No", ""]])];
const written = ask(7, "WrittenQuestion", { questions: [{ question: "Should the table use local time?" }], text: "The table is ready and has all the harbours.\n\nTwo of them change their clocks in March.\n\nShould the table use local time?" }, { cwd: "/code/tide-table" });
const put: Put = { machine: "local", label: "", uid: 1, at: 1, id: "Q3", kind: "question", ask: "Where should the plan be kept?", options: [{ label: "Beside the code", what: "Everybody finds it" }, { label: "In a folder of its own", what: "It can be shared alone" }], recommended: 0, because: "The build reads it there", more: { steps: [] }, project: "/code/garden-map", by: { title: "Draw the garden map" } };
const open: Put = { ...put, uid: 2, id: "O1", kind: "open", ask: "Print one plan on paper.", options: [], recommended: null, because: "", more: { steps: ["Open the plan", "Print it at its full size", "Say whether the text can be read"] }, label: "studio" };
const now = Math.floor(Date.now() / 1000);
const limits = [
  { account: "Main", at: now - 60, windows: [{ name: "5 hours", percent: 42, resetsAt: now + 7200 }, { name: "week", percent: 78, resetsAt: now + 260_000 }] },
  { account: "Studio", at: now - 60, windows: [{ name: "5 hours", percent: 96, resetsAt: now + 1500 }, { name: "week", percent: 31, resetsAt: now + 400_000 }] },
  { account: "Evening", at: now - 30_000, windows: [{ name: "5 hours", percent: 64, resetsAt: null }] },
];
const sessions = [{ id: "a", title: "Draw the garden map" }, { id: "pty-7", title: "Tide table" }, { id: "c", title: "Name the beds" }];
const some = (s: Partial<NotchState>): NotchState => ({ asks: [], waiting: [], put: [], limits: [], talk: null, sessions: [], seen: false, ...s });
const heard = (text: string) => ({ stage: "heard", text }) as const;

/** Each with what must stand there. */
export const NOTCH: [name: string, state: NotchState, says: string[]][] = [
  ["nothing", some({}), ["Nothing is waiting for you."]],
  ["limits", some({ limits }), ["Main", "42%, resets in 2 h", "96%", "h old"]],
  ["one-waits", some({ waiting: [{ id: "b", title: "Tide table" }], limits }), ["Tide table", "waits for you", "Open", "Later"]],
  ["several-wait", some({ waiting: [{ id: "b", title: "Tide table" }, { id: "c", title: "Name the beds, and draw a legend for the plan that everybody can read from afar" }, { id: "d", title: "Bread book" }], put: [put], limits }), ["Tide table", "Bread book", "Q3", "Recommended", "The build reads it there", "Main"]],
  ["permission", some({ asks: [run, { ...run, id: 2 }] }), ["Run a command", "garden-map", "1 of 2", "pnpm migrate --to 14", "Yes, and always allow this", "In this project", "No, and stop", "In the terminal", "Later"]],
  ["permission-once", some({ asks: [{ ...run, ways: [YES, ...NO] }] }), ["Allow once", "No, and stop", "Later", "In the terminal"]],
  ["permission-long", some({ asks: [{ ...run, input: { command: LONG }, ways: [YES, ...NO], agent: "tester", doubt: true }] }), ["agent tester", "lines below", "in its terminal only"]],
  ["permission-older", some({ asks: [{ ...run, ways: [], label: "studio", machine: "studio" }] }), ["garden-map on studio", "Allow once", "No", "Open"]],
  ["too-long", some({ asks: [{ ...run, long: true }] }), ["It is too long to show here."]],
  ["not-taken", some({ asks: [{ ...run, sent: "Yes", ignored: true }] }), ["Claude still asks. Your answer was not taken: Yes", "Open"]],
  ["away", some({ asks: [{ ...run, away: true, label: "studio" }] }), ["studio does not answer now."]],
  ["question", some({ asks: [ask(3, "AskUserQuestion", { questions: one })] }), ["Which colour should the legend have?", "As the beds in the plan", "Later", "Open"]],
  ["unseen", some({ asks: [ask(5, "AskUserQuestion", { questions: [asked("Which one?\u202e", [["Keep\u200b", "It \u2066stays"], ["Drop", ""]])] })] }), ["Which one?<U+202E>", "Keep<U+200B>", "It <U+2066>stays"]],
  ["put-unseen", some({ put: [{ ...put, ask: "Where\u200b?", options: [{ label: "Here\u202e", what: "Near\u200b" }], because: "Close\u200b" }] }), ["Where<U+200B>?", "Here<U+202E>", "Near<U+200B>", "Close<U+200B>"]],
  ["questions", some({ asks: [ask(4, "AskUserQuestion", { questions: two })] }), ["more than one is fine", "Print it too?", "Send"]],
  ["reply", some({ asks: [written], put: [put], limits }), ["Should the table use local time?", "Two of them change their clocks", "Hold Control and Option", "Put away", "Next", "1 of 2"]],
  ["put-open", some({ put: [open] }), ["O1", "it can wait", "Print it at its full size", "Done", "garden-map on studio"]],
  ["talk-permission", some({ talk: { stage: "permission", text: "" } }), ["macOS asks whether Tether may listen.", "Close"]],
  ["talk-listening", some({ talk: { stage: "listening", text: "" }, asks: [run] }), ["Listening. Let go when you are done.", "Run a command", "waits for you"]],
  ["talk-heard", some({ talk: heard("Yes, and write the time zone above it"), sessions, asks: [written], put: [put] }), ["write the time zone", "Answer Q3", "Answers: Should the table", "Send", "Throw away"]],
  ["talk-no", some({ talk: heard("Not before the backup is made"), sessions, asks: [run] }), ["No, with these words"]],
  ["talk-choice", some({ talk: heard("Grey please"), asks: [ask(3, "AskUserQuestion", { questions: one })] }), ["Grey please", "Send"]],
  ["talk-none", some({ talk: heard("The third row") }), ["No session on this Mac can take it now."]],
  ["talk-failed", some({ talk: { stage: "failed", text: "Nothing was understood." } }), ["Nothing was understood.", "Close"]],
];

export interface Framed {
  doc: Document;
  /** What its page has asked for, but for its state and its height. */
  asked: [string, Record<string, unknown>][];
  /** Something changed. */
  put(state: NotchState): Promise<void>;
  remove(): void;
}

/** Shows the page of the notch in the middle of the top edge, as wide as its window and at most as high. */
export async function frameNotch(first: NotchState, most = 620): Promise<Framed> {
  const frame = document.createElement("iframe");
  frame.style.cssText = "position: fixed; z-index: 9999; top: 0; left: calc(50% - 210px); width: 420px; height: 36px; border: 0; border-radius: 0 0 10px 10px;";
  const asked: Framed["asked"] = [];
  let state = first;
  let changed: (() => void) | null = null;
  const calls: ((e: unknown) => void)[] = [];
  const invoke = async (name: string, args: Record<string, unknown> = {}): Promise<unknown> => {
    if (name === "notch_state") return structuredClone(state);
    if (name === "notch_height") return void (frame.style.height = Math.min(Math.max(Number(args.height), 36), most) + "px");
    if (name === "plugin:event|listen") return void (changed = () => calls[Number(args.handler)]({ event: "tether://notch", id: 1, payload: null }));
    asked.push([name, args]);
    return undefined;
  };
  const page = await (await fetch("/notch.html")).text();
  // Before its own script, and with the folder of this page for the files it names.
  frame.srcdoc = page.replace("<head>", "<head><script>window.__TAURI_INTERNALS__ = parent.notchBackend;</script>");
  Object.assign(window, { notchBackend: { invoke, transformCallback: (f: (e: unknown) => void) => calls.push(f) - 1 } });
  await new Promise<void>((done) => {
    frame.onload = () => done();
    document.body.append(frame);
  });
  const drawn = async () => {
    for (let i = 0; i < 100 && !frame.contentDocument?.querySelector("#notch")?.childElementCount; i++) await new Promise((r) => setTimeout(r, 20));
    await new Promise((r) => setTimeout(r, 60));
  };
  await drawn();
  return {
    get doc() {
      return frame.contentDocument!;
    },
    asked,
    async put(next) {
      state = next;
      changed?.();
      await drawn();
    },
    remove() {
      frame.remove();
      delete (window as { notchBackend?: unknown }).notchBackend;
    },
  };
}

/** What each button leads to: the state, the buttons one after the other, and what the backend is asked for. */
const PRESSES: [state: string, press: string[], asked: [string, Record<string, unknown>][]][] = [
  ["permission", ["Allow once"], [["notch_answer", { id: 1, answer: { kind: "way", way: "yes" } }]]],
  ["permission", ["Yes, and always allow this"], [["notch_answer", { id: 1, answer: { kind: "way", way: "always" } }]]],
  ["permission", ["No"], [["notch_answer", { id: 1, answer: { kind: "way", way: "no" } }]]],
  ["permission", ["No, and stop"], [["notch_answer", { id: 1, answer: { kind: "way", way: "stop" } }]]],
  ["permission", ["In the terminal"], [["notch_answer", { id: 1, answer: { kind: "way", way: "terminal" } }], ["notch_open", { tab: "pty-1", questions: false }]]],
  ["permission", ["Later"], [["notch_later", {}]]],
  ["permission-older", ["Allow once"], [["notch_answer", { id: 1, answer: { kind: "allow" } }]]],
  ["permission-older", ["No"], [["notch_answer", { id: 1, answer: { kind: "deny" } }]]],
  ["not-taken", ["Open"], [["notch_open", { tab: "pty-1", questions: false }]]],
  ["question", ["Grey"], [["notch_answer", { id: 3, answer: { kind: "choose", answers: { "Which colour should the legend have?": "Grey" } } }]]],
  // What is sent back is the name as it came.
  ["unseen", ["Keep<U+200B>"], [["notch_answer", { id: 5, answer: { kind: "choose", answers: { "Which one?\u202e": "Keep\u200b" } } }]]],
  ["put-unseen", ["Here<U+202E>"], [["notch_answer_put", { machine: "local", uid: 1, at: 1, answer: { choice: "Here\u202e" } }]]],
  ["questions", ["South", "North", "No", "Send"], [["notch_answer", { id: 4, answer: { kind: "choose", answers: { "Which beds come first?": "North, South", "Print it too?": "No" } } }]]],
  ["questions", ["South", "North", "South", "Yes", "No", "Send"], [["notch_answer", { id: 4, answer: { kind: "choose", answers: { "Which beds come first?": "North", "Print it too?": "No" } } }]]],
  ["reply", ["Put away"], [["notch_answer", { id: 7, answer: { kind: "deny" } }]]],
  ["reply", ["Next", "Beside the code"], [["notch_answer_put", { machine: "local", uid: 1, at: 1, answer: { choice: "Beside the code" } }]]],
  ["reply", ["Next", "Open"], [["notch_open", { tab: null, questions: true }]]],
  ["put-open", ["Done"], [["notch_answer_put", { machine: "local", uid: 2, at: 1, answer: { done: true } }]]],
  ["one-waits", ["Open"], [["notch_open", { tab: "b", questions: false }]]],
  ["one-waits", ["Later"], [["notch_later", {}]]],
  ["talk-heard", ["Name the beds", "Send"], [["notch_say", { tab: "c", text: "Yes, and write the time zone above it" }]]],
  ["talk-heard", ["Answer Q3", "Send"], [["notch_answer_put", { machine: "local", uid: 1, at: 1, answer: { choice: null, comment: "Yes, and write the time zone above it" } }]]],
  ["talk-heard", ["Throw away"], [["notch_hush", {}]]],
  ["talk-no", ["No, with these words"], [["notch_answer", { id: 1, answer: { kind: "way", way: "no", words: "Not before the backup is made" } }], ["notch_hush", {}]]],
  ["talk-choice", ["Send"], [["notch_answer", { id: 3, answer: { kind: "choose", answers: { "Which colour should the legend have?": "Grey" } } }], ["notch_hush", {}]]],
  ["talk-failed", ["Close"], [["notch_hush", {}]]],
];

const flat = (v: unknown) => JSON.stringify(v, (_k, x: unknown) => (x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Every state says what it has to, and every button does what it says, once it has stood for a moment. */
export async function checkNotch(seen: (name: string) => Promise<void> = async () => {}): Promise<string> {
  const wrong: string[] = [];
  const buttons = (doc: Document) => [...doc.querySelectorAll<HTMLButtonElement>("#notch button")];
  // The name may be followed by what it means.
  const find = (doc: Document, name: string) => buttons(doc).find((b) => b.textContent === name) ?? buttons(doc).find((b) => (b.firstChild?.textContent ?? "").startsWith(name));
  for (const [name, state, says] of NOTCH) {
    const f = await frameNotch(state);
    try {
      const root = f.doc.getElementById("notch")!;
      for (const s of says) if (!(root.textContent ?? "").includes(s)) wrong.push(`${name} does not say "${s}"`);
      const beyond = [...root.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > 420.5 && !e.closest(".nt-details"));
      if (beyond.length) wrong.push(name + ": wider than its window: " + (beyond[0].textContent ?? "").slice(0, 60));
      // Until then its buttons are dimmed.
      await wait(800);
      await seen(name);
    } finally {
      f.remove();
    }
  }
  for (const [name, press, want] of PRESSES) {
    const f = await frameNotch(NOTCH.find(([n]) => n === name)![1]);
    const what = name + ", " + press.join(", ");
    try {
      const deciding = find(f.doc, press[0]);
      if (deciding?.matches(".nt-option, .nt-answer, .nt-main")) {
        deciding.click();
        if (f.asked.length || f.doc.querySelector(".nt-on") !== null && !name.startsWith("talk")) wrong.push(what + ": it counted before it stood");
      }
      for (const [i, p] of press.entries()) {
        // The rest does not move when one is chosen, so nothing has to stand again.
        if (i === 0 || press[i - 1] === "Next") await wait(800);
        const b = find(f.doc, p);
        if (!b) throw new Error("no button " + p);
        const at = b.getBoundingClientRect();
        b.click();
        await wait(20);
        const now = find(f.doc, p)?.getBoundingClientRect();
        if (now && b.getAttribute("aria-pressed") && (now.top !== at.top || now.left !== at.left || now.height !== at.height)) wrong.push(what + ": " + p + " moved when it was chosen");
      }
      await wait(60);
      if (flat(f.asked) !== flat(want)) wrong.push(what + " asked for " + flat(f.asked) + ", not " + flat(want));
    } catch (e) {
      wrong.push(what + ": " + String(e));
    } finally {
      f.remove();
    }
  }
  if (wrong.length) throw new Error(wrong.join("; "));
  return NOTCH.length + " states, " + PRESSES.length + " ways through its buttons";
}
