// Trial 8: how late are the transcript and the session file?
import { pause } from "../claude.mjs";
import { bash, stats } from "../tools.mjs";

export const title = "how late the transcript and the session file are";
export const minutes = 15;

export async function run(t) {
  const n = 12;
  const model = await t.model({
    rows: [{ text: "First.", tools: [bash("echo one")] }, { text: "Second.", tools: [bash("echo two")] }, { text: "Third." }],
    long: [{ text: "Now it runs.", tools: [bash("sleep 6; echo three")] }, { text: "It ran." }],
    ask: [{ tools: [bash("touch asked.txt")] }, { text: "Well." }],
    // The file is written in portions, so it matters when the tool comes: at once, after words, a while after them.
    words: [{ text: "I will.", tools: [bash("touch asked.txt")] }, { text: "Well." }],
    later: [() => ({ text: "I will.", wait: () => pause(Math.random() * 400), tools: [bash("touch asked.txt")] }), { text: "Well." }],
  });
  let thinks = 700;
  const asked = [];
  const s = await t.session(model, { args: ["--permission-mode", "default", "--allowed-tools", "Bash(sleep:*)"], decide: async () => (await pause(thinks), { hookSpecificOutput: { hookEventName: "PermissionRequest", decision: { behavior: "allow" } } }) });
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
  // Is the tool's own row in the file while its prompt is open?
  const early = async (play, times) => {
    const rows = [];
    for (let i = 0; i < times; i++) {
      const sent = s.note("sent");
      await s.type(`play:${play}`);
      await s.after(sent, (e) => e.what === "mod.turn.complete", 60000, "the end of the turn");
      await pause(700);
      const of = (what) => s.events.find((e) => e.at >= sent.at && e.what === what);
      const [asks, yes] = [of("hook"), of("hook.answered")];
      const has = (type) => s.events.find((e) => e.at >= sent.at && e.what === "row" && JSON.stringify(e.row.message?.content ?? "").includes(`"type":"${type}"`));
      if (asks && yes) rows.push({ use: (has("tool_use")?.at ?? NaN) - asks.at, result: (has("tool_result")?.at ?? NaN) - yes.at, open: yes.at - asks.at });
    }
    const before = rows.filter((r) => r.use < r.open);
    const after = rows.filter((r) => r.use >= r.open);
    return { prompts: rows.length, "ms a prompt was open": stats(rows.map((r) => r.open)).median, "the tool's row came while it was open": before.length, "ms from the hook's question to such a row": stats(before.map((r) => r.use)), "ms from the answer to the other rows": stats(after.map((r) => r.use - r.open)), "rows that never came": rows.filter((r) => Number.isNaN(r.use)).length, "results in the file before the answer": rows.filter((r) => r.result < 0).length };
  };
  const open = (t.found["the tool's own row while its prompt is open"] = {});
  for (const [name, play] of [["the tool alone", "ask"], ["words, then the tool", "words"], ["words, the tool up to 0.4 s later", "later"]]) open[name] = await early(play, 40);
  thinks = 6000;
  open["the same, open for 6 s"] = await early("later", 12);
  thinks = 700;
  const long = [];
  for (let i = 0; i < 4; i++) {
    const sent = s.note("sent");
    await s.type("play:long");
    await s.after(sent, (e) => e.what === "mod.turn.complete", 30000, "the end of the turn");
    long.push(sent);
    await pause(1500);
  }
  await pause(4000);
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
  // Which rows of a turn are in the file while its tool waits for an answer, or runs?
  const assistant = (from, until) => s.events.filter((e) => e.at >= from && e.at < until && e.what === "mod.session.append" && e.type === "assistant");
  const between = (list, from, to) => list.map((sent) => {
    const a = s.events.find((e) => e.at >= sent.at && from(e));
    const b = a && s.events.find((e) => e.at >= a.at && to(e));
    if (!b) return "not seen";
    const said = assistant(sent.at, b.at);
    return `${said.filter((e) => file.get(e.uuid)?.at < b.at).length} of ${said.length} rows of the answer in the file, ${b.at - a.at} ms after it began; row late by ${said.map((e) => (file.get(e.uuid)?.at ?? NaN) - e.made).join(", ")} ms`;
  });
  t.found["a tool that waits for a permission"] = between(asked, (e) => e.what === "hook", (e) => e.what === "hook.answered").slice(0, 4);
  t.found["a tool that runs for 6 s"] = between(long, (e) => e.what === "mod.turn.start", (e) => e.what === "model.asked" && e.step === 1);
  // The end of an answer: the last row in the file against the end of the turn.
  const late = s.events.filter((e) => e.what === "mod.turn.complete").map((e) => {
    const last = s.events.filter((x) => x.what === "mod.session.append" && x.type === "assistant" && x.made <= e.made).at(-1);
    return file.has(last?.uuid) ? file.get(last.uuid).at - e.made : null;
  }).filter((x) => x !== null);
  t.found["ms from the end of the turn to the last row of its answer"] = stats(late);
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
