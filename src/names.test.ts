import { expect, test } from "vitest";
import { learnNames, machineName, placeText } from "./names";

test("a paired machine is never shown by its key", () => {
  expect(machineName("peer:abc")).toBe("another machine");
  learnNames([{ id: "peer:abc", label: "studio" }, { id: "box", label: "" }]);
  expect(machineName("peer:abc")).toBe("studio");
  expect(machineName("box")).toBe("box");
  expect(machineName("local")).toBe("This Mac");
});

test("a place names the folder, and the machine when it is another one", () => {
  learnNames([{ id: "peer:abc", label: "studio" }]);
  expect(placeText({ machine: "local", cwd: "/a/notes/" })).toBe("notes");
  expect(placeText({ machine: "peer:abc", cwd: "C:\\a\\notes" })).toBe("notes · studio");
  expect(placeText({ machine: "local", cwd: "/" })).toBe("/");
});
