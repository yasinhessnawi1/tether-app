import { expect, it } from "vitest";
import type { CommandFound } from "../api";
import { commandText } from "./command";

it("says whether it is found, and what the button does", () => {
  const at = "~/.local/bin/tether";
  const text = (state: CommandFound["state"]) => commandText({ state, at, line: "export", file: "~/.zshrc" } as CommandFound);
  for (const s of ["found", "add", "other", "taken"] as const) expect(text(s)).toContain(at);
  expect(text("add")).toContain("changes nothing else");
  expect(text("line")).toContain("~/.zshrc yourself");
  expect(text("unknown")).not.toContain("undefined");
  expect(text("notInstalled")).toContain("Applications");
});
