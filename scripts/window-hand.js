#!/usr/bin/osascript -l JavaScript
// Real keys and clicks for the window run, one line of a file each. The page counts only what a
// person does (`isTrusted`), so its own events would prove little. Used by window-smoke.sh.
//   key <code> [command,shift,...]   type <text>   size <width> <height>   front
//   click <x> <y> <height> [right]   a point of the page, and how high the page is
ObjC.import("CoreGraphics");
ObjC.import("Foundation");

function click(x, y, right) {
  const send = (kind) => { $.CGEventPost(0, $.CGEventCreateMouseEvent(null, kind, $.CGPointMake(x, y), right ? 1 : 0)); delay(0.05); };
  send(5); // it moves there first
  for (const kind of right ? [3, 4] : [1, 2]) send(kind);
}

function run(argv) {
  const text = ObjC.unwrap($.NSString.stringWithContentsOfFileEncodingError(argv[0], 4, null));
  const events = Application("System Events");
  const tether = events.processes.byName("tether");
  // The mark at the top of the screen is a window too, and their order changes: looked up each time.
  const main = () => {
    const all = tether.windows().map((w) => ({ w, at: w.position(), size: w.size() }));
    const found = all.find((x) => x.size[0] > 500 && x.size[1] > 300);
    if (!found) throw new Error("no window, only " + JSON.stringify(all.map((x) => [x.at, x.size])));
    return found;
  };
  for (const line of text.split("\n").filter(Boolean)) {
    const [verb, ...rest] = line.split(" ");
    if (verb === "key") events.keyCode(Number(rest[0]), rest[1] ? { using: rest[1].split(",").map((k) => k + " down") } : {});
    else if (verb === "type") events.keystroke(rest.join(" "));
    else if (verb === "click") {
      const [x, y, high] = rest.map(Number);
      const m = main();
      click(m.at[0] + x, m.at[1] + m.size[1] - high + y, rest[3] === "right");
    } else if (verb === "front") tether.frontmost = true;
    else if (verb === "size") {
      main().w.position = [0, 25];
      main().w.size = rest.map(Number);
    } else throw new Error("unknown: " + line);
    delay(0.05);
  }
  const m = main();
  return "window at " + m.at + ", " + m.size;
}
