// Whether anything may move. The system can ask for calm, and so can the person. Every animation in a script asks
// here. Those of the style sheets are switched off by one rule for all of them.
let wanted = false;
let asked: MediaQueryList | null | undefined;

const system = (): MediaQueryList | null => {
  if (asked !== undefined) return asked;
  try {
    asked = window.matchMedia("(prefers-reduced-motion: reduce)");
    asked.addEventListener("change", put);
  } catch {
    asked = null;
  }
  return asked;
};

/** The system asks for it, so it holds whatever the person chose here. */
export const systemCalm = (): boolean => system()?.matches === true;
export const calm = (): boolean => wanted || systemCalm();

// On the page only while it holds: a rule for everything is asked for every piece of every line of a terminal.
const RULE = "*, *::before, *::after { animation: none !important; transition: none !important; }";
let rule: HTMLStyleElement | null = null;
function put(): void {
  if (calm() === !!rule) return;
  if (rule) {
    rule.remove();
    rule = null;
  } else {
    rule = document.createElement("style");
    rule.textContent = RULE;
    document.head.append(rule);
  }
}

/** `person`: they want it whatever the system says. */
export function putCalm(person: boolean): void {
  wanted = person;
  put();
}
