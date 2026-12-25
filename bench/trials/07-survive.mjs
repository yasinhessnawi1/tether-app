// Trial 7: does the mod live on through /clear, /compact, /resume, /branch, /restart, a reload and a Tether that comes again?
import { KEYS, pause } from "../claude.mjs";
import { line } from "../tools.mjs";

export const title = "what the mod survives";
export const minutes = 10;

const WHAT = ["file", "mod.session.start", "mod.session.end", "mod.session.load", "exit", "hook", "osc"];

export async function run(t) {
  const model = await t.model({ hello: [{ text: "Hello again." }] });
  // The answer to /compact is a summary, asked for in a request of its own.
  model.side = () => "<summary>We said hello.</summary>";
  const start = (o = {}) => t.session(model, { args: ["--permission-mode", "default"], hooks: (h) => ({ PermissionRequest: [{ hooks: [h] }], SessionStart: [{ hooks: [{ ...h, args: [h.args[0], "SessionStart"] }] }] }), ...o });
  const lives = async (s) => {
    const from = s.note("sent");
    const order = await s.door.order("info", {}, 6000).catch(() => null);
    await s.type("play:hello");
    const end = await s.after(from, (e) => e.what === "mod.turn.complete", 10000).catch(() => null);
    const shown = await s.until(() => s.screen().includes("Hello again."), 5000).catch(() => false);
    await pause(800);
    return { "takes orders": !!order, "reports the next answer": !!end, "Claude itself answers": !!shown, transcript: order?.transcriptPath?.split(/[\\/]/).at(-1), "session file": s.file?.sessionId, version: s.file?.version };
  };
  const command = async (name, text, after = async () => {}) => {
    const s = await start();
    try {
      await s.ready();
      const first = await lives(s);
      await pause(800);
      const from = s.note("sent");
      await s.door.order("fill", { text });
      await pause(200);
      s.press(KEYS.send);
      await pause(3000);
      t.save(`${name}-after.txt`, s.screen());
      await after(s, first);
      await pause(1500);
      if (s.over) return void (t.found[text] = { "Claude ended": true, line: line(s, from, WHAT) });
      t.found[text] = { before: first, after: await lives(s), "what happened": line(s, from, WHAT).slice(0, 30), "command.run": line(s, from, ["mod.command.run", "mod.command.done"]) };
      t.save(`${name}-later.txt`, s.screen());
    } catch (e) {
      t.found[text] = { fault: String(e).slice(0, 1500) };
    }
    await s.end();
  };
  await command("clear", "/clear");
  await command("compact", "/compact");
  await command("branch", "/branch");
  await command("reload", "/reload-plugins");
  await command("restart", "/restart", async (s) => {
    await s.until(() => s.osc === "idle", 15000).catch(() => {});
    await pause(3000);
  });

  // /resume <id>: into another conversation of the same project.
  {
    const s = await start();
    await s.ready();
    const first = await lives(s);
    await s.door.order("fill", { text: "/clear" });
    s.press(KEYS.send);
    await pause(2500);
    const second = await lives(s);
    const from = s.note("sent");
    await s.door.order("fill", { text: `/resume ${first["session file"]}` });
    await pause(200);
    s.press(KEYS.send);
    await pause(3500);
    t.save("resume-after.txt", s.screen());
    t.found["/resume <id>"] = { first, second, after: await lives(s), "what happened": line(s, from, WHAT).slice(0, 30) };
    await s.end();
  }

  // Tether ends in the middle of an answer and comes back three seconds later, at the same place.
  {
    const s = await start();
    model.plays.long = [{ text: "word ".repeat(160), pieces: 160, gap: 40 }];
    await s.ready();
    const from = s.note("sent");
    await s.type("play:long");
    await s.after(from, (e) => e.what === "mod.piece", 10000, "the first piece");
    await pause(1000);
    s.door.shut();
    s.note("tether ends");
    const cut = s.events.at(-1);
    await pause(3000);
    await s.door.open();
    const open = s.note("tether is back");
    const first = await s.after(open, (e) => e.what.startsWith("mod."), 15000).catch(() => null);
    const order = await s.door.order("info", {}, 10000).then(() => Date.now() - open.at, () => null);
    await s.after(from, (e) => e.what === "mod.turn.complete", 20000).catch(() => {});
    const pieces = s.events.filter((e) => e.at >= from.at && e.what === "mod.piece" && e.kind === "text");
    t.found["Tether away for three seconds"] = {
      "ms until the mod speaks again": first && first.at - open.at, "ms until it takes an order": order, "all pieces arrived in the end": pieces.map((p) => p.text).join("") === model.plays.long[0].text,
      "Claude's answer took, ms": s.events.find((e) => e.what === "mod.turn.complete")?.ms, "made while Tether was away": pieces.filter((p) => p.made > cut.at && p.made < open.at).length, after: await lives(s),
    };
    await s.end();
  }

  // A second start with --resume, as after a restart of the computer.
  {
    const s = await start();
    await s.ready();
    const first = await lives(s);
    const root = s.root;
    await s.end();
    const again = await start({ root, args: ["--permission-mode", "default", "--resume", first["session file"]] });
    const came = await again.ready().catch((e) => String(e).slice(0, 800));
    t.found["claude --resume <id> with the same words"] = { first, dialogs: came, after: await lives(again).catch(String) };
    await again.end();
  }
}
