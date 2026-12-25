import { describe, expect, it } from "vitest";
import { edited, inRoots, localButtons, localRoots, mountOf, mountsIn, moved, parseButtons, shifted, shownFor, twins, withoutKeys, type Button } from "./buttons";

const a = { id: "a", name: "Prod", url: "https://example.com/" };
const b = { id: "b", name: "Dev", url: "http://localhost:5173/" };
const REPO = "https://github.com/acme/shop";
const HERE = "local|/work/shop";
const THERE = "peer:abc|/home/me/shop";

const btn = (id: string, over: Partial<Button> = {}): Button => ({ id, name: "N" + id, url: "https://example.com/" + id, place: HERE, pos: 0, repo: REPO, ...over });
const ids = (list: Button[]) => list.map((x) => x.id).join("");

describe("project buttons", () => {
  it("reads what older versions wrote, and drops what is no button", () => {
    expect(parseButtons(JSON.stringify({ p: [a, b] }))).toEqual({ p: [a, b] });
    expect(parseButtons(JSON.stringify({ p: [a, null, { id: "x" }, { ...b, name: "" }], q: 3, r: [] }))).toEqual({ p: [a] });
    for (const bad of [null, "", "[]", "nonsense", "3"]) expect(parseButtons(bad)).toEqual({});
  });

  it("belong to their place, in their order", () => {
    const all = [btn("b", { pos: 1 }), btn("a", { pos: 1 }), btn("c"), btn("x", { place: "local|/work/other", repo: null })];
    expect(ids(shownFor(all, HERE, null))).toBe("cab");
    expect(ids(shownFor(all, "local|/none", null))).toBe("");
  });

  it("follow the repository to another computer, not to another folder of this one", () => {
    const all = [btn("a"), btn("b", { place: THERE, repo: REPO.toUpperCase().replace("HTTPS://GITHUB.COM", "https://github.com") }), btn("c", { place: "local|/work/shop-2" }), btn("d", { place: "peer:abc|/x", repo: null })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("ab");
    expect(ids(shownFor(all, THERE, REPO))).toBe("abc");
    expect(ids(shownFor(all, HERE, null))).toBe("a");
  });

  it("of an ssh machine stay there", () => {
    const all = [btn("a"), btn("s", { place: "box|/srv/shop" })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("a");
    expect(ids(shownFor(all, "box|/srv/shop", REPO))).toBe("s");
  });

  it("are shown once when two computers have the same, and change together", () => {
    const same = { name: "Prod", url: "https://example.com/" };
    const all = [btn("1", { ...same, place: THERE }), btn("2", { ...same, pos: 1 }), btn("3", { place: THERE, pos: 2 })];
    expect(ids(shownFor(all, HERE, REPO))).toBe("23");
    expect(ids(twins(all, HERE, REPO, all[1]))).toBe("21");
    expect(ids(twins(all, HERE, REPO, all[2]))).toBe("3");
    // both for one folder: made here, and on another computer that looked at it
    const both = [btn("1", same), btn("2", same), btn("3", { pos: 1 })];
    expect(ids(shownFor(both, HERE, null))).toBe("13");
    expect(ids(twins(both, HERE, null, both[0]))).toBe("12");
    // and moved together, or the hidden one would stand in the old place
    const after = shifted(both, HERE, null, "1", 1);
    expect(after.map((x) => x.id + x.pos).sort()).toEqual(["11", "21", "30"]);
    expect(ids(shownFor(after, HERE, null))).toBe("31");
  });

  it("are saved also when they were removed elsewhere while the form was open", () => {
    const to = { name: "Live", url: "https://example.com/live" };
    const had = btn("a");
    expect(edited([had, btn("b")], HERE, REPO, had, to)).toEqual([{ ...had, ...to }]);
    expect(edited([btn("b")], HERE, REPO, had, to)).toEqual([{ ...had, ...to }]);
  });

  it("move within the edges, and only what changes is written", () => {
    const row = [btn("a", { pos: 0 }), btn("b", { pos: 1 }), btn("c", { pos: 2 })];
    expect(moved(row, "b", -1).map((x) => x.id + x.pos)).toEqual(["b0", "a1"]);
    expect(moved(row, "a", -1)).toEqual([]);
    expect(moved(row, "c", 1)).toEqual([]);
    expect(moved(row, "x", 1)).toEqual([]);
    // from two computers, with equal places
    const flat = [btn("a"), btn("b"), btn("c")];
    expect(ids(shownFor(moved(flat, "c", -1).concat(btn("a")), HERE, null))).toBe("acb");
  });
});

describe("buttons of folders that are gone", () => {
  const all = [btn("b", { place: "local|/w/b" }), btn("a", { place: "local|/w/a", repo: null }), btn("c", { place: "peer:1|/w/c" }), btn("d", { place: "peer:1|/w/a" })];
  const dev = { "/w/a": 1, "/w/d": 2 };
  it("looks only at this computer, at each folder once", () => {
    expect(localRoots(all, dev)).toEqual(["/w/a", "/w/b", "/w/d"]);
    expect(localRoots([], {})).toEqual([]);
  });
  it("leaves out what another computer may use for the same repository", () => {
    expect(ids(localButtons(all, false))).toBe("ba");
    expect(ids(localButtons(all, true))).toBe("a");
  });
  it("removes both kinds, and nothing of another machine with the same path", () => {
    expect(ids(inRoots(all, ["/w/a"]))).toBe("a");
    expect(ids(inRoots(all, []))).toBe("");
    expect(withoutKeys(dev, ["/w/a"])).toEqual({ "/w/d": 2 });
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
