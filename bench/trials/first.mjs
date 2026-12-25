// The smallest thing: does the program start against our own model, get through its first dialogs
// and answer one message? Without mod and hook, then with both.
import pty from "node-pty";
import { WINDOWS, pause } from "../claude.mjs";

export const title = "it starts, passes its first dialogs and answers one message";

/** What of a program's own words comes through the terminal in between? On Windows that one draws by itself. */
function through(more) {
  const words = "\\x1b]7501;state=working\\x1b\\\\\\x1b]7501;?\\x1b\\\\\\x1b]9;4;1;50\\x07\\x1b]0;a title\\x07end";
  return new Promise((r) => {
    const p = pty.spawn(process.execPath, ["-e", `process.stdout.write("${words}"); setTimeout(() => {}, 1500)`], { name: "xterm-256color", cols: 80, rows: 24, ...more });
    let all = "";
    p.onData((d) => (all += d));
    p.onExit(() => r({ "the report": all.includes("7501;state=working"), "the question": all.includes("7501;?"), "progress (OSC 9;4)": all.includes("9;4;1"), "the title": all.includes("a title"), raw: JSON.stringify(all).slice(0, 400) }));
  });
}

/** What the program reads when the terminal answers its question. */
function back(more) {
  return new Promise((r) => {
    const p = pty.spawn(process.execPath, ["-e", "process.stdin.setRawMode(true); let a = ''; process.stdin.on('data', (d) => (a += d)); process.stdout.write('ready'); setTimeout(() => { console.log('GOT' + JSON.stringify(a) + 'END'); process.exit(); }, 1500)"], { name: "xterm-256color", cols: 200, rows: 24, ...more });
    let all = "";
    let told = false;
    p.onData((d) => {
      all += d;
      if (!told && all.includes("ready")) (told = true), p.write("\x1b]7501;?\x1b\\\x1b[?62c");
    });
    p.onExit(() => r(/GOT(.*)END/s.exec(all)?.[1] ?? JSON.stringify(all)));
  });
}

export async function run(t) {
  t.found["what comes through the terminal"] = await through({});
  if (WINDOWS) t.found["what comes through the newer conpty.dll"] = await through({ useConptyDll: true }).catch(String);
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
      "asked whether the terminal knows OSC 7501": s.events.some((e) => e.what === "osc.question"),
      osc: s.events.filter((e) => e.what === "osc").map((e) => e.state),
      file: s.events.filter((e) => e.what === "file").map((e) => e.status + (e.waitingFor ? `: ${e.waitingFor}` : "")),
      mode: full ? await s.door.order("mode").catch(String) : undefined,
    };
  }
  if (WINDOWS) {
    // Does our answer to that question reach the program, through each of the two?
    for (const more of [{}, { useConptyDll: true }]) t.found[`our answer reaches the program${more.useConptyDll ? ", newer conpty.dll" : ""}`] = await back(more);
    const s = await t.session(model, { terminal: { useConptyDll: true } });
    await s.ready();
    const sent = s.note("sent");
    await s.type("play:hello please");
    await s.idle(sent);
    await pause(500);
    t.found["OSC 7501 with the newer conpty.dll"] = s.events.filter((e) => e.what === "osc").map((e) => e.state);
    await s.end();
  }
  // A home where it never ran: its setup looks for Anthropic, which this machine does not find.
  const s = await t.session(model, { mod: false, hooks: false, fresh: true });
  t.found["a home where Claude Code never ran"] = await s.ready({ within: 25000, seen: (name, screen) => t.save(`fresh-${name}.txt`, screen) }).catch((e) => String(e).split("\n").filter((x) => /[a-z]{4}/i.test(x)).slice(0, 12));
  t.found.requests = model.requests.map(({ path, name, step, main, model, tools }) => ({ path, name, step, main, model, tools: tools.length }));
  t.save("tools.json", model.requests.find((r) => r.main)?.body.tools.map((x) => ({ name: x.name, input: x.input_schema })) ?? []);
}
