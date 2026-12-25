#!/usr/bin/osascript -l JavaScript
// Real keys and clicks for the window run, one line of a file each. The page counts only what a
// person does (`isTrusted`), so its own events would prove little. Used by window-smoke.sh.
//   key <code> [command,shift,...]   type <text>   click <x> <y> [left|right]
//   size <width> <height>            front         by <events|system>: what clicks from here on
ObjC.import("CoreGraphics");
ObjC.import("Foundation");

const events = Application("System Events");

function mouse(x, y, button, by) {
  const right = button === "right";
  if (by === "system") {
    // It knows no right button; with Control held a click is one.
    if (right) events.keyDown("control");
    try { events.click({ at: [x, y] }); } finally { if (right) events.keyUp("control"); }
    return;
  }
  const send = (kind, which) => { $.CGEventPost(0, $.CGEventCreateMouseEvent(null, kind, $.CGPointMake(x, y), which)); delay(0.05); };
  send(5, 0); // it moves there first
  if (right) { send(3, 1); send(4, 1); }
  else { send(1, 0); send(2, 0); }
}

function run(argv) {
  const text = ObjC.unwrap($.NSString.stringWithContentsOfFileEncodingError(argv[0], 4, null));
  let by = "events";
  const tether = events.processes.byName("tether");
  for (const line of text.split("\n").filter(Boolean)) {
    const [verb, ...rest] = line.split(" ");
    if (verb === "key") events.keyCode(Number(rest[0]), rest[1] ? { using: rest[1].split(",").map((k) => k + " down") } : {});
    else if (verb === "type") events.keystroke(rest.join(" "));
    else if (verb === "click") mouse(Number(rest[0]), Number(rest[1]), rest[2] || "left", by);
    else if (verb === "by") by = rest[0];
    else if (verb === "front") tether.frontmost = true;
    else if (verb === "size") {
      tether.windows[0].position = [0, 25];
      tether.windows[0].size = rest.map(Number);
    } else throw new Error("unknown: " + line);
    delay(0.05);
  }
  const w = tether.windows[0];
  return "window at " + w.position() + ", " + w.size();
}
