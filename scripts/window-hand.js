#!/usr/bin/osascript -l JavaScript
// Real keys and clicks for the window run, one line of a file each. The page counts only what a
// person does (`isTrusted`), so its own events would prove little. Used by window-smoke.sh:
//   window-hand.js <file> <process id of the app that was started>
// Only that app is moved, clicked and typed into, never another Tether that is open too.
//   key <code> [command,shift,...]   type <text>   size <width> <height>   front
//   click <x> <y> <height> [right]   a point of the page, and how high the page is
//   down <x> <y> <height>   up <x> <y> <height>   the mouse button is held in between
//   hold <code> <ms>   a key held for so long, which comes again and again
// For the mark at the top of the screen, which grows while another app is in front:
//   aside   the Finder comes to the front      still-aside   fails when Tether is in front
//   mark    says where the mark is and how large      press-mark <x> <y>   a point of it
//   screen <file>   the top of the screen, in base64      desktop dark|light   the look of the system
ObjC.import("CoreGraphics");
ObjC.import("Foundation");

function click(x, y, right) {
  const send = (kind) => { $.CGEventPost(0, $.CGEventCreateMouseEvent(null, kind, $.CGPointMake(x, y), right ? 1 : 0)); delay(0.05); };
  send(5); // it moves there first
  for (const kind of right ? [3, 4] : [1, 2]) send(kind);
}

function hold(code, ms) {
  const send = (down, again) => {
    const e = $.CGEventCreateKeyboardEvent(null, code, down);
    $.CGEventSetIntegerValueField(e, 8, again ? 1 : 0); // it comes by itself
    $.CGEventPost(0, e);
  };
  send(true, false);
  delay(0.3);
  for (const end = Date.now() + ms - 300; Date.now() < end; delay(0.05)) send(true, true);
  send(false, false);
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
  const mark = () => {
    const at = tether.windows.position(), size = tether.windows.size();
    const i = size.findIndex((s, k) => s[0] <= 420 && at[k][1] <= 1);
    if (i < 0) throw new Error("no mark, only " + JSON.stringify(size));
    return [...at[i], ...size[i]];
  };
  for (const line of text.split("\n").filter(Boolean)) {
    const [verb, ...rest] = line.split(" ");
    if (["key", "type", "click", "down", "hold"].includes(verb)) inFront();
    if (verb === "key") events.keyCode(Number(rest[0]), rest[1] ? { using: rest[1].split(",").map((k) => k + " down") } : {});
    else if (verb === "type") events.keystroke(rest.join(" "));
    else if (verb === "click") {
      const [x, y, high] = rest.map(Number);
      const m = main();
      click(m.at[0] + x, m.at[1] + m.size[1] - high + y, rest[3] === "right");
    } else if (verb === "down" || verb === "up") {
      const [x, y, high] = rest.map(Number);
      const m = main();
      const at = $.CGPointMake(m.at[0] + x, m.at[1] + m.size[1] - high + y);
      for (const kind of verb === "down" ? [5, 1] : [2]) $.CGEventPost(0, $.CGEventCreateMouseEvent(null, kind, at, 0)), delay(0.05);
    } else if (verb === "hold") hold(Number(rest[0]), Number(rest[1]));
    else if (verb === "front") tether.frontmost = true;
    else if (verb === "aside") {
      const gone = () => { for (let i = 0; i < 20 && tether.frontmost(); i++) delay(0.1); return !tether.frontmost(); };
      // As a person does it: a click on the desktop beside the window.
      const m = main();
      click(m.at[0] + m.size[0] + 40, m.at[1] + 300);
      if (!gone()) events.processes.byName("Finder").frontmost = true;
      if (!gone()) throw new Error("the Finder did not come to the front");
    }
    else if (verb === "still-aside") {
      if (tether.frontmost()) throw new Error("Tether came to the front");
    } else if (verb === "mark") return mark().join();
    else if (verb === "press-mark") {
      const [left, top, wide, high] = mark();
      const [x, y] = rest.map(Number);
      if (x >= wide || y >= high) throw new Error("beside the mark, which is " + wide + " x " + high);
      click(left + x, top + y);
    } else if (verb === "screen") {
      const [left, , wide] = mark();
      const app = Application.currentApplication();
      app.includeStandardAdditions = true;
      const file = JSON.stringify(rest.join(" "));
      app.doShellScript("screencapture -x -R" + [Math.max(0, left - 150), 0, wide + 300, 420].join() + " " + file + ".png && base64 -i " + file + ".png -o " + file);
    } else if (verb === "desktop") events.appearancePreferences.darkMode = rest[0] === "dark";
    else if (verb === "size") {
      main().w.position = [0, 25];
      main().w.size = rest.map(Number);
    } else throw new Error("unknown: " + line);
    delay(0.05);
  }
  if (tether.frontmost() === false) return "beside";
  const m = main();
  return "window at " + m.at + ", " + m.size;
}
