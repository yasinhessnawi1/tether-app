// Trial 9: does `!` with a pasted command run it? Does filling with an empty text clear the box?
import { KEYS, pasted, pause } from "../claude.mjs";

export const title = "the ! shell, and an empty box";

export async function run(t) {
  const model = await t.model({});
  const s = await t.session(model, { args: ["--permission-mode", "default"] });
  await s.ready();
  const read = async () => (await s.door.order("read")).text;

  await s.door.order("fill", { text: "something\nin two lines" });
  const full = await read();
  const cleared = await s.door.order("fill", { text: "" });
  t.found["replace with an empty text"] = { before: full, answer: cleared, after: await read(), "still on the screen": s.screen().includes("something") };

  const tries = {
    "types !, pastes, Enter": async (c) => { s.press("!"); await pause(150); s.press(pasted(c)); await pause(150); s.press(KEYS.enter); },
    "types !, pastes, Ctrl+X Enter": async (c) => { s.press("!"); await pause(150); s.press(pasted(c)); await pause(150); s.press(KEYS.send); },
    "pastes ! and command together, Enter": async (c) => { s.press(pasted(`!${c}`)); await pause(150); s.press(KEYS.enter); },
    "types !, fills, Ctrl+X Enter": async (c) => { s.press("!"); await pause(150); await s.door.order("fill", { text: c }); s.press(KEYS.send); },
    "types !, fills at the cursor, Ctrl+X Enter": async (c) => { s.press("!"); await pause(150); await s.door.order("fill", { text: c, mode: "insert" }); await pause(100); t.save("shell-insert.txt", s.screen()); s.press(KEYS.send); },
    "fills ! and command together, Ctrl+X Enter": async (c) => { await s.door.order("fill", { text: `!${c}` }); await pause(100); s.press(KEYS.send); },
  };
  let n = 0;
  for (const [name, go] of Object.entries(tries)) {
    const word = `heron-${n++}`;
    const from = s.note("sent");
    await go(`echo ${word}-$((40+2))`);
    const row = await s.after(from, (e) => e.what === "row" && JSON.stringify(e.row).includes(`${word}-42`), 6000).catch(() => null);
    await pause(1500);
    t.save(`shell-${n}.txt`, s.screen());
    const submit = s.events.find((e) => e.at >= from.at && e.what === "mod.prompt.submit");
    t.found[name] = {
      ran: !!row, "ms until its row": row && row.at - from.at, "the model was asked afterwards": s.events.some((e) => e.at >= from.at && e.what === "model.asked" && e.main),
      "prompt.submit": submit && { text: submit.text.slice(0, 100), origin: submit.origin?.kind },
      rows: s.events.filter((e) => e.at >= from.at && e.what === "row").map((e) => `${e.type}: ${String(e.row.content ?? e.row.message?.content?.[0]?.text ?? e.row.message?.content ?? "").slice(0, 160)}`),
      "left in the box": await read(),
    };
    // Out of the shell mode again, and the box empty.
    await s.door.order("fill", { text: "" });
    if (/!\s*for|shell mode|! for/i.test(s.screen())) s.press("\x7f");
    await pause(800);
  }
}
