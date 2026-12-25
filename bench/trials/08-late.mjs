// Trial 8: how late are the transcript and the session file?
import { pause } from "../claude.mjs";
import { bash, stats } from "../tools.mjs";

export const title = "how late the transcript and the session file are";

export async function run(t) {
  const n = 12;
  const model = await t.model({
    rows: [{ text: "First.", tools: [bash("echo one")] }, { text: "Second.", tools: [bash("echo two")] }, { text: "Third." }],
    ask: [{ tools: [bash("touch asked.txt")] }, { text: "Well." }],
  });
  const asked = [];
  const s = await t.session(model, { args: ["--permission-mode", "default"], decide: async () => (await pause(700), { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } }) });
  await s.ready();
  for (let i = 0; i < n; i++) {
    const sent = s.note("sent");
    await s.type("play:rows");
    await s.after(sent, (e) => e.what === "mod.turn.complete", 30000, "the end of the turn");
    await pause(1500);
  }
  for (let i = 0; i < n; i++) {
    const sent = s.note("sent");
    await s.type("play:ask");
    await s.after(sent, (e) => e.what === "mod.turn.complete", 30000, "the end of the turn");
    asked.push(sent);
    await pause(1500);
  }
  await pause(6000);
  // Rows: the mod names a row by the id it has in the file.
  const file = new Map(s.events.filter((e) => e.what === "row" && e.uuid).map((e) => [e.uuid, e]));
  const lag = {};
  const never = {};
  for (const e of s.events.filter((e) => e.what === "mod.session.append")) {
    const name = `${e.door}${e.name ? `/${e.name}` : ""}`;
    const row = file.get(e.uuid);
    if (row) (lag[name] ??= []).push(row.at - e.made);
    else never[name] = (never[name] ?? 0) + 1;
  }
  t.found["ms from session.append to the line in the file"] = Object.fromEntries(Object.entries(lag).map(([k, v]) => [k, stats(v)]));
  t.found["named by the mod, never in the file"] = never;
  const named = new Set(s.events.filter((e) => e.what === "mod.session.append").map((e) => e.uuid));
  const alone = {};
  for (const e of file.values()) if (!named.has(e.uuid)) alone[`${e.type}/${e.subtype ?? e.row.attachment?.type ?? ""}`] = (alone[`${e.type}/${e.subtype ?? e.row.attachment?.type ?? ""}`] ?? 0) + 1;
  t.found["in the file, never named by the mod"] = alone;
  const without = {};
  for (const e of s.events.filter((e) => e.what === "row" && !e.uuid)) without[e.type] = (without[e.type] ?? 0) + 1;
  t.found["lines without an id"] = without;
  // The end of an answer: the last row in the file against the end of the turn.
  const late = s.events.filter((e) => e.what === "mod.turn.complete").map((e) => {
    const row = s.events.find((x) => x.what === "row" && x.type === "assistant" && x.at > e.made - 3000 && x.row.message?.stop_reason === "end_turn" && x.at < e.made + 5000);
    return row ? row.at - e.made : null;
  }).filter((x) => x !== null);
  t.found["ms from the end of the turn to its last row (minus: the row came first)"] = stats(late);
  // Asking and answering: which witness knows it first?
  const until = (what, fits) => asked.map((from) => {
    const hook = s.events.find((e) => e.at >= from.at && e.what === "hook");
    const e = s.events.find((e) => e.at >= from.at && e.what === what && fits(e));
    return hook && e ? (e.made ?? e.at) - hook.at : null;
  }).filter((x) => x !== null);
  t.found["ms from the hook's question to the witness"] = {
    "OSC 7501 blocked": stats(until("osc", (e) => e.state === "blocked")),
    "session file waiting": stats(until("file", (e) => e.status === "waiting")),
    "mod waiting": stats(until("mod.session.state", (e) => e.status === "waiting")),
  };
  const back = (what, fits) => asked.map((from) => {
    const yes = s.events.find((e) => e.at >= from.at && e.what === "hook.answered");
    const e = yes && s.events.find((e) => e.at >= yes.at && e.what === what && fits(e));
    return e ? (e.made ?? e.at) - yes.at : null;
  }).filter((x) => x !== null);
  t.found["ms from the hook's answer until the witness stops saying it asks"] = {
    "OSC 7501": stats(back("osc", (e) => e.state !== "blocked")),
    "session file": stats(back("file", (e) => e.status !== "waiting")),
    mod: stats(back("mod.session.state", (e) => e.status !== "waiting")),
  };
}
