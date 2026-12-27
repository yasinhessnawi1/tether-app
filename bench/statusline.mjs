// A person's own status line, in two colours.
process.stdin.resume();
process.stdin.on("end", () => console.log("\x1b[32mmy own line\x1b[0m \x1b[33mreeds\x1b[0m"));
