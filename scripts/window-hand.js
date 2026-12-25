#!/usr/bin/osascript -l JavaScript
// Real keys and clicks for the window run, one line of a file each. The page counts only what a
// person does (`isTrusted`), so its own events would prove little. Used by window-smoke.sh:
//   window-hand.js <file> <process id of the app that was started>
// Only that app is moved, clicked and typed into, never another Tether that is open too.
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
  const pid = Number(argv[1]);
  const same = events.processes.whose({ unixId: pid });
  if (!pid || same.length !== 1) throw new Error("the app that was started is not running: " + argv[1]);
  const tether = same.at(0);
  // Keys go to whatever is in front, and a click to whatever lies on top.
  const inFront = () => { if (!tether.frontmost()) throw new Error("another app is in front, so nothing was pressed"); };
  // The mark at the top of the screen is a window of the same name, and their order changes.
  const main = () => {
    const at = tether.windows.position(), size = tether.windows.size();
    const i = size.findIndex((s) => s[0] > 500 && s[1] > 300);
    if (i < 0) throw new Error("no window, only " + JSON.stringify(size));
    return { w: tether.windows.at(i), at: at[i], size: size[i] };
  };
  for (const line of text.split("\n").filter(Boolean)) {
    const [verb, ...rest] = line.split(" ");
    if (["key", "type", "click"].includes(verb)) inFront();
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
