#!/usr/bin/osascript -l JavaScript
// Real keys and clicks for the window run, one line of a file each. The page counts only what a
// person does (`isTrusted`), so its own events would prove little. Used by window-smoke.sh.
//   key <code> [command,shift,...]   type <text>   click <x> <y> [right|middle]   move <x> <y>
//   size <width> <height>            front
ObjC.import("CoreGraphics");
ObjC.import("Foundation");

function mouse(x, y, button) {
  const at = $.CGPointMake(x, y);
  const send = (kind, which) => { $.CGEventPost(0, $.CGEventCreateMouseEvent(null, kind, at, which)); delay(0.05); };
  send(5, 0); // it moves there first
  if (button === "right") { send(3, 1); send(4, 1); }
  else if (button === "middle") { send(25, 2); send(26, 2); }
  else if (button === "left") { send(1, 0); send(2, 0); }
}

function run(argv) {
  const text = ObjC.unwrap($.NSString.stringWithContentsOfFileEncodingError(argv[0], 4, null));
  const events = Application("System Events");
  const tether = events.processes.byName("tether");
  for (const line of text.split("\n").filter(Boolean)) {
    const [verb, ...rest] = line.split(" ");
    if (verb === "key") events.keyCode(Number(rest[0]), rest[1] ? { using: rest[1].split(",").map((k) => k + " down") } : {});
    else if (verb === "type") events.keystroke(rest.join(" "));
    else if (verb === "click") mouse(Number(rest[0]), Number(rest[1]), rest[2] || "left");
    else if (verb === "move") mouse(Number(rest[0]), Number(rest[1]), "none");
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
