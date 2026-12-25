// Small things that several trials need.
export function stats(list) {
  if (!list.length) return { n: 0 };
  const a = [...list].sort((x, y) => x - y);
  const at = (q) => a[Math.min(a.length - 1, Math.floor(q * a.length))];
  return { n: a.length, min: a[0], median: at(0.5), p95: at(0.95), max: a.at(-1) };
}

export const bash = (command, more = {}) => ({ name: "Bash", input: { command, description: "A step of the bench", ...more } });

/** What the model was given as the person's words in its last request for a play. */
export function heard(model, name) {
  const last = model.requests.filter((r) => r.main && r.name === name).at(-1);
  return last ? last.body.messages.filter((m) => m.role === "user").at(-1).content : null;
}

/** One line for each thing a trial wants to show of the line of time. */
export function line(s, from, whats) {
  return s.events.filter((e) => e.at >= from.at && whats.includes(e.what)).map((e) => {
    const { at, what, ask, row, ...more } = e;
    return `${at - from.at} ${what} ${JSON.stringify(more)}`.slice(0, 260);
  });
}

/** What the three witnesses said after `from`: each word with its time. */
export function witnesses(s, from) {
  const of = (what, word) => s.events.filter((e) => e.at >= from.at && e.what === what).map((e) => `${e.at - from.at} ms ${word(e)}`);
  return {
    "OSC 7501": of("osc", (e) => e.state + (e.kind ? ` (${e.kind})` : "") + (e.id ? " (a task's own line)" : e.msg ? `: ${e.msg.slice(0, 40)}` : "")),
    "session file": of("file", (e) => e.status + (e.waitingFor ? ` (${e.waitingFor})` : "")),
    mod: of("mod.session.state", (e) => e.status + (e.waitingFor ? ` (${e.waitingFor})` : "")),
  };
}

/** What the tools of a play gave back at a step, as the model read it. */
export function results(model, name, step = 1) {
  const r = model.requests.find((r) => r.main && r.name === name && r.step === step);
  const last = r?.body.messages.filter((m) => m.role === "user").at(-1)?.content;
  return (Array.isArray(last) ? last : []).filter((b) => b.type === "tool_result").map((b) => (typeof b.content === "string" ? b.content : b.content.map((c) => c.text ?? `[${c.type}]`).join("")));
}
