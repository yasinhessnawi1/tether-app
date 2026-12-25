// The smallest thing: does the program start against our own model, get through its first dialogs
// and answer one message? Without mod and hook, then with both.
import { pause } from "../claude.mjs";

export const title = "it starts, passes its first dialogs and answers one message";

export async function run(t) {
  const model = await t.model({ hello: [{ text: "Hello from the bench.", pieces: 5, gap: 20 }] });
  for (const full of [false, true]) {
    const s = await t.session(model, { mod: full, hooks: full });
    let n = 0;
    const came = await s.ready({ seen: (name, screen) => t.save(`${full ? "full" : "plain"}-${n++}-${name}.txt`, screen) });
    t.save(`${full ? "full" : "plain"}-prompt.txt`, s.screen());
    const sent = s.note("sent");
    await s.type("play:hello please");
    await s.until(() => s.screen().includes("Hello from the bench."), 20000, "the answer");
    await s.idle(sent);
    await pause(500);
    t.save(`${full ? "full" : "plain"}-answer.txt`, s.screen());
    const kinds = {};
    for (const e of s.events) kinds[e.what] = (kinds[e.what] ?? 0) + 1;
    t.found[full ? "with mod and hook" : "plain"] = {
      dialogs: came, readyAfterMs: s.events.find((e) => e.what === "ready").after, kinds,
      osc: s.events.filter((e) => e.what === "osc").map((e) => e.state),
      file: s.events.filter((e) => e.what === "file").map((e) => e.status + (e.waitingFor ? `: ${e.waitingFor}` : "")),
      mode: full ? await s.door.order("mode").catch(String) : undefined,
    };
  }
  // A home where it never ran: its setup looks for Anthropic, which this machine does not find.
  const s = await t.session(model, { mod: false, hooks: false, fresh: true });
  t.found["a home where Claude Code never ran"] = await s.ready({ within: 25000, seen: (name, screen) => t.save(`fresh-${name}.txt`, screen) }).catch((e) => String(e).split("\n").filter((x) => /[a-z]{4}/i.test(x)).slice(0, 12));
  t.found.requests = model.requests.map(({ path, name, step, main, model, tools }) => ({ path, name, step, main, model, tools: tools.length }));
  t.save("tools.json", model.requests.find((r) => r.main)?.body.tools.map((x) => ({ name: x.name, input: x.input_schema })) ?? []);
}
