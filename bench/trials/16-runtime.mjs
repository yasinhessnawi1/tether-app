// Beside the numbered trials: what the mod has at hand to know who it talks to, when its way to Tether is a port.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { pause } from "../claude.mjs";

export const title = "what a mod has for keys, and whether it reads a file outside the project";
export const minutes = 4;

export async function run(t) {
  const model = await t.model({ hi: [{ text: "Hi." }] });
  const s = await t.session(model, {});
  await s.ready();
  await pause(500);
  const file = path.join(s.root, "said.json");
  fs.writeFileSync(file, "outside");
  const has = await s.door.order("runtime", { file }).catch((e) => ({ error: String(e) }));
  t.found["in the mod"] = has;
  t.found["SHA-256 is right"] = has.sha256 === createHash("sha256").update("heron").digest("hex");
  await s.end();
}
