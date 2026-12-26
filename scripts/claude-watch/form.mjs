// The form of the news about Claude Code. It was made from web pages, on a machine that ran a new program, so
// only names, versions and short lines get through, in a fresh object. The workflow uses it before it writes
// them down, and Tether's page before it shows them.

const VERSION = /^\d{1,3}\.\d{1,3}\.\d{1,5}$/;
const NAME = /^(command|key|tool|setting|event|waiting):[A-Za-z0-9/:._ -]{1,80}$/;
const RESULTS = ["passed", "failed", "not run"];

export function clean(text) {
  if (text.length > 200_000) throw new Error("too long");
  const v = JSON.parse(text);
  const list = (of, fits, most) => {
    if (!Array.isArray(of) || of.length > most) throw new Error("not a list, or too long");
    return of.map((x) => {
      if (typeof x !== "string" || !fits(x)) throw new Error("not in the form of news: " + JSON.stringify(x).slice(0, 100));
      return x;
    });
  };
  if (![v.from, v.to].every((x) => typeof x === "string" && VERSION.test(x))) throw new Error("no version");
  if (!RESULTS.includes(v.bench ?? "not run")) throw new Error("no result of the bench");
  return {
    from: v.from,
    to: v.to,
    new: list(v.new, (x) => NAME.test(x), 1000),
    gone: list(v.gone, (x) => NAME.test(x), 1000),
    // One line each, without signs that a terminal or a page would act on.
    lines: list(v.lines, (x) => x.length <= 300 && !/\p{Cc}|\p{Cf}/u.test(x), 200),
    bench: v.bench ?? "not run",
  };
}

const parts = (v) => v.split(".").map(Number);
export const newer = (a, b) => {
  const [x, y] = [parts(a), parts(b)];
  const i = x.findIndex((n, i) => n !== y[i]);
  return i >= 0 && x[i] > y[i];
};
