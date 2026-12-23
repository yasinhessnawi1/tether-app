import { expect, test } from "vitest";
import { learnNames, machineName } from "./names";

test("a paired machine is never shown by its key", () => {
  expect(machineName("peer:abc")).toBe("another machine");
  learnNames([{ id: "peer:abc", label: "studio" }, { id: "box", label: "" }]);
  expect(machineName("peer:abc")).toBe("studio");
  expect(machineName("box")).toBe("box");
  expect(machineName("local")).toBe("This Mac");
});
