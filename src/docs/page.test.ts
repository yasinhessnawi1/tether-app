import { beforeEach, expect, test, vi } from "vitest";

/** A disk: files with their text and time. A folder is there when something is in it. */
const disk = new Map<string, { text: string; mtime: number }>();
const asked: string[] = [];
let away: string | null = null;

vi.mock("../api", () => ({
  api: {
    fsList: async (_machine: string, dir: string) => {
      asked.push(dir);
      if (dir === away) throw "not reachable";
      const names = new Map<string, { isDir: boolean; mtime: number }>();
      for (const [path, f] of disk) {
        if (!path.startsWith(dir + "/")) continue;
        const [name, ...below] = path.slice(dir.length + 1).split("/");
        names.set(name, { isDir: below.length > 0, mtime: below.length ? 0 : f.mtime });
      }
      if (!names.size) throw "no such folder";
      return [...names].map(([name, x]) => ({ name, path: dir + "/" + name, size: 0, ...x }));
    },
    fsReadText: async (_machine: string, path: string) => {
      asked.push(path);
      const f = disk.get(path);
      if (!f) throw "no such file";
      return { text: f.text, mtimeMs: f.mtime, size: f.text.length, truncated: false, lossy: false };
    },
  },
}));

const { api } = await import("../api");
const { askInFront, pageState } = await import("./page");

const D = "/p/.docs";
const put = (name: string, mtime = 1000, text = "x") => disk.set(D + "/" + name, { text, mtime });
const state = async (machine = "local") => pageState(machine, D, await api.fsList(machine, D));
/** sha256 of "x" */
const X = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";

beforeEach(() => {
  disk.clear();
  asked.length = 0;
  away = null;
});

test("a page that was never published is a page", async () => {
  put("STATE.md");
  put("dashboard/index.html");
  expect(await state()).toEqual({ page: { path: D + "/dashboard/index.html", mtime: 1000 }, url: null, tool: false, behind: null });
});

test("it is behind when a note or a spec is newer, on any machine and without docs.py", async () => {
  put("dashboard/index.html");
  put("STATE.md", 90_000);
  expect((await state()).behind).toBe("notes");
  expect((await state("peer:x")).behind).toBe("notes");
  put("STATE.md");
  put("specs/a.md", 90_000);
  expect((await state()).behind).toBe("notes");
  // there each look is a round trip
  asked.length = 0;
  expect((await state("peer:x")).behind).toBeNull();
  expect(asked).not.toContain(D + "/specs");
  // built again
  put("dashboard/index.html", 91_000);
  expect((await state()).behind).toBeNull();
});

test("the copy online is compared where docs.py noted it", async () => {
  put("docs.py");
  put("STATE.md");
  put("dashboard/index.html");
  put("dashboard/artifact-url.txt", 1000, "https://claude.ai/artifact/Abc123\n");
  expect(await state()).toMatchObject({ url: "https://claude.ai/artifact/Abc123", tool: true, behind: null });
  put("dashboard/published.txt", 1000, X + "\n");
  expect((await state()).behind).toBeNull();
  put("dashboard/published.txt", 1000, "another\n");
  expect((await state()).behind).toBe("online");
  put("STATE.md", 90_000);
  expect((await state()).behind).toBe("notes");
});

test("only a published page, none at all, and a folder that cannot be read", async () => {
  put("STATE.md");
  expect(await state()).toEqual({ page: null, url: null, tool: false, behind: null });
  put("dashboard/artifact-url.txt", 1000, "https://claude.ai/artifact/Abc123");
  expect(await state()).toMatchObject({ page: null, url: "https://claude.ai/artifact/Abc123" });
  put("dashboard/index.html/x"); // a folder of that name is no page
  expect((await state()).page).toBeNull();
  const files = await api.fsList("local", D);
  away = D + "/dashboard";
  await expect(pageState("local", D, files)).rejects.toBe("not reachable");
});

test("a folder's name cannot press Enter", () => {
  const sent: string[] = [];
  const said: string[] = [];
  const ctx = { sendToClaude: (t: string) => sent.push(t), toast: (t: string) => said.push(t) } as unknown as Parameters<typeof askInFront>[0];
  askInFront(ctx, "Update /p/a\nb");
  expect([sent, said.length]).toEqual([[], 1]);
  askInFront(ctx, "Update /p/a b");
  expect(sent).toEqual(["Update /p/a b"]);
});
