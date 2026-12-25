// What Claude Code runs as its hook on the bench, as `tether --ask` in the app: it hands the
// question to the bench, waits, and prints the answer. No answer: it prints nothing.
import http from "node:http";

let text = "";
for await (const part of process.stdin) text += part;
const door = process.env.BENCH_DOOR ?? "";
const to = door.startsWith("http") ? { host: "127.0.0.1", port: Number(new URL(door).port) } : { socketPath: door };
const ask = http.request({ ...to, method: "POST", path: `/hook?from=${process.argv[2] ?? ""}`, headers: { "x-key": process.env.BENCH_KEY ?? "" } }, (answer) => {
  let said = "";
  answer.on("data", (d) => (said += d));
  answer.on("end", () => {
    if (answer.statusCode === 200) process.stdout.write(said);
  });
});
ask.on("error", () => process.exit(0));
ask.end(text);
