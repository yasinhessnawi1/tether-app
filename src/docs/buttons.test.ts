import { describe, expect, it } from "vitest";
import { localRoots, mountOf, mountsIn, moveButton, parseButtons, putButton, withoutRoots } from "./buttons";

const a = { id: "a", name: "Prod", url: "https://example.com/" };
const b = { id: "b", name: "Dev", url: "http://localhost:5173/" };

describe("project buttons", () => {
  it("reads what it wrote, and drops what is no button", () => {
    expect(parseButtons(JSON.stringify({ p: [a, b] }))).toEqual({ p: [a, b] });
    expect(parseButtons(JSON.stringify({ p: [a, null, { id: "x" }, { ...b, name: "" }], q: 3, r: [] }))).toEqual({ p: [a] });
    for (const bad of [null, "", "[]", "nonsense", "3"]) expect(parseButtons(bad)).toEqual({});
  });
  it("adds and changes", () => {
    expect(putButton([a], b)).toEqual([a, b]);
    expect(putButton([a, b], { ...a, name: "Live" })).toEqual([{ ...a, name: "Live" }, b]);
  });
  it("moves within the edges", () => {
    expect(moveButton([a, b], "b", -1)).toEqual([b, a]);
    expect(moveButton([a, b], "a", -1)).toEqual([a, b]);
    expect(moveButton([a, b], "b", 1)).toEqual([a, b]);
    expect(moveButton([a, b], "x", 1)).toEqual([a, b]);
  });
});

describe("buttons of folders that are gone", () => {
  const pages = { "local|/w/b": [a], "local|/w/a": [b], "peer:1|/w/c": [a] };
  const dev = { "/w/a": 1, "/w/d": 2 };
  it("looks only at this computer, at each folder once", () => {
    expect(localRoots(pages, dev)).toEqual(["/w/a", "/w/b", "/w/d"]);
    expect(localRoots({}, {})).toEqual([]);
  });
  it("removes both kinds, and nothing of another machine with the same path", () => {
    const same = { ...pages, "peer:1|/w/a": [b] };
    expect(withoutRoots(same, dev, ["/w/a"])).toEqual({ pages: { "local|/w/b": [a], "peer:1|/w/c": [a], "peer:1|/w/a": [b] }, dev: { "/w/d": 2 } });
    expect(withoutRoots(pages, dev, [])).toEqual({ pages, dev });
    expect(Object.keys(pages)).toHaveLength(3);
  });
  it.each([
    ["/Volumes/Stick/code/x", "/Volumes/Stick"],
    ["/Volumes/Stick", "/Volumes/Stick"],
    ["/mnt/data/x", "/mnt/data"],
    ["/media/stick/x", "/media/stick"],
    ["/run/media/me/stick/x", "/run/media/me/stick"],
    ["D:/code/x", "D:/"],
    ["D:\\code\\x", "D:/"],
    ["//server/share/x", "//server/share"],
    ["/home/me/mnt/x", null],
    ["/Volumesx/a/b", null],
    ["/w/a", null],
  ])("%s lies on %s", (root, disk) => {
    expect(mountOf(root)).toBe(disk);
  });
  it("knows the disks of a Linux computer, wherever they are put", () => {
    const fstab = "# <file system> <mount point>\nUUID=1 / ext4 defaults 0 1\nUUID=2\t/data\text4 defaults 0 2\n  UUID=3 /home/me/my\\040nas/ nfs noauto\nUUID=4 none swap sw 0 0\n\nUUID=5 /data/in ext4\n";
    const mounts = mountsIn(fstab);
    expect(mounts).toEqual(["/data", "/home/me/my nas", "/data/in"]);
    expect(mountOf("/data/shop", mounts)).toBe("/data");
    expect(mountOf("/data/in/shop", mounts)).toBe("/data/in");
    expect(mountOf("/home/me/my nas/shop", mounts)).toBe("/home/me/my nas");
    expect(mountOf("/database/shop", mounts)).toBeNull();
    expect(mountOf("/mnt/x/shop", mounts)).toBe("/mnt/x");
    expect(mountsIn("")).toEqual([]);
  });
});
