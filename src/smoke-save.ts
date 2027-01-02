// Writing files in the window: what the person has typed is on the disk, or still in front of them.
import { api } from "./api";
import { IS_MAC } from "./platform";
import { type Check, type SmokeHandles, sleep, until } from "./smoke";

/** `open` brings the file to the front and gives the body of its tab. */
export async function smokeSave(hd: SmokeHandles, check: Check, dir: string, open: (path: string) => Promise<HTMLElement>): Promise<void> {
  const must = async (what: () => boolean, why: () => string, ms = 5000) => {
    if (!(await until(what, ms))) throw new Error(why());
  };
  const onDisk = async (path: string) => (await api.fsReadText("local", path)).text;
  const tab = () => document.querySelector<HTMLElement>(".ed-tab.is-active");
  const dirty = () => !!tab()?.classList.contains("is-dirty");
  const text = (body: HTMLElement) => body.querySelector<HTMLElement>(".cm-content")!;
  const act = (body: HTMLElement, name: string) => body.querySelector<HTMLElement>(".ed-banner-ask [data-act=" + name + "]");
  const save = (body: HTMLElement) => void text(body).dispatchEvent(new KeyboardEvent("keydown", { key: "s", code: "KeyS", keyCode: 83, ...(IS_MAC ? { metaKey: true } : { ctrlKey: true }), bubbles: true, cancelable: true }));
  const type = async (body: HTMLElement, words: string) => {
    text(body).focus();
    document.execCommand("insertText", false, words);
    await must(() => (text(body).textContent ?? "").includes(words) && dirty(), () => "typing did nothing, or the tab does not say that it is not saved");
  };
  const fresh = async (name: string, says: string) => {
    const path = dir + "/" + name;
    await api.fsWriteText("local", path, says);
    return { path, body: await open(path) };
  };

  await check("save", async () => {
    const { path, body } = await fresh("save.txt", "first line\nlast line\n");
    await type(body, "typed æøå ");
    save(body);
    await must(() => !dirty(), () => "after the key the tab still says that it is not saved");
    const now = await onDisk(path);
    if (now !== "typed æøå first line\nlast line\n") throw new Error("the disk holds " + JSON.stringify(now));
    // The second time it knows the file that it has written itself.
    await type(body, "again ");
    save(body);
    await must(() => !dirty() || !!act(body, "overwrite"), () => "the second save did not end");
    if (act(body, "overwrite")) throw new Error("its own file is taken for somebody else's");
    if (!(await onDisk(path)).includes("again ")) throw new Error("the second text is not on the disk");
    return "twice, on the disk";
  });

  await check("a save that fails", async () => {
    const { path, body } = await fresh("no-room.txt", "as it was\n");
    await type(body, "not lost ");
    const real = api.fsWriteText;
    const said = hd.said().length;
    api.fsWriteText = () => Promise.reject("No space left on the device");
    try {
      save(body);
      await must(() => hd.said().slice(said).some((t) => /Save failed.*No space left/.test(t)), () => "nobody says that it failed; said: " + hd.said().slice(said).join("; "));
    } finally {
      api.fsWriteText = real;
    }
    if (!dirty() || !(text(body).textContent ?? "").includes("not lost as it was")) throw new Error("the typed text is gone, or passes for saved");
    if ((await onDisk(path)) !== "as it was\n") throw new Error("the disk changed all the same");
    save(body);
    await must(() => !dirty(), () => "with room again it does not save");
    if ((await onDisk(path)) !== "not lost as it was\n") throw new Error("the disk holds something else");
    return "said, kept, and saved the second time";
  });

  await check("Overwrite, Cancel and Keep mine", async () => {
    const { path, body } = await fresh("both.txt", "first\n");
    await type(body, "mine ");
    await api.fsWriteText("local", path, "theirs, and longer\n");
    save(body);
    await must(() => !!act(body, "cancel"), () => "no question although somebody else wrote it");
    act(body, "cancel")!.click();
    await sleep(300);
    if (!dirty() || !(text(body).textContent ?? "").includes("mine first") || (await onDisk(path)) !== "theirs, and longer\n") throw new Error("Cancel changed the text or the disk");
    // The window comes back to the front, and looks at the file.
    window.dispatchEvent(new Event("focus"));
    await must(() => !!act(body, "keep"), () => "nothing says that the file has changed under the typed text");
    act(body, "keep")!.click();
    window.dispatchEvent(new Event("focus"));
    await sleep(800);
    if (act(body, "keep")) throw new Error("the same change is asked about twice");
    if (!dirty() || !(text(body).textContent ?? "").includes("mine first")) throw new Error("Keep mine did not keep it");
    // Kept here is not yet a yes to writing over the other one.
    save(body);
    await must(() => !!act(body, "overwrite"), () => "it was written over the other one without a question");
    act(body, "overwrite")!.click();
    await must(() => !dirty(), () => "Overwrite did not save");
    if ((await onDisk(path)) !== "mine first\n") throw new Error("the disk holds " + JSON.stringify(await onDisk(path)));
    return "each does what it says";
  });

  await check("close with changes", async () => {
    const { path, body } = await fresh("close.txt", "as it was\n");
    await type(body, "typed ");
    const asked: string[] = [];
    let answer = false;
    hd.ctx.scriptDialogs({ confirm: (t) => (asked.push(t), answer) });
    try {
      const before = hd.editor!.count();
      tab()!.querySelector<HTMLElement>(".ed-tab-close")!.click();
      await must(() => asked.length === 1, () => "it closes without a question");
      await sleep(300);
      if (hd.editor!.count() !== before || !dirty() || !(text(body).textContent ?? "").includes("typed as it was")) throw new Error("after Cancel the text is not there any more");
      answer = true;
      tab()!.querySelector<HTMLElement>(".ed-tab-close")!.click();
      await must(() => hd.editor!.count() === before - 1, () => "after Discard it stays open");
      if ((await onDisk(path)) !== "as it was\n") throw new Error("Discard wrote the file");
    } finally {
      hd.ctx.scriptDialogs({});
    }
    return "asked; Cancel keeps it, Discard leaves the disk";
  });
}
