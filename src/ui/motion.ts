// Whether anything may move. The system can ask for calm, and so can the person. Every animation in a script asks
// here. Those of the style sheets are switched off by one rule in base.css, which reads what is put on the page.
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

export const calm = (): boolean => wanted || system()?.matches === true;

function put(): void {
  document.documentElement.toggleAttribute("data-calm", calm());
}

/** `person`: they want it whatever the system says. */
export function putCalm(person: boolean): void {
  wanted = person;
  put();
}
