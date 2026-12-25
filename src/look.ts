// How the window looks beyond light and dark: more contrast, and the colours of before for as long as they can
// be chosen. Kept on this device. tokens.css has the colours for each.

const CONTRAST = "tether.look.contrast";
const COLOURS = "tether.look.colours";

export interface Look {
  /** The person chose it. When the system asks for it, it holds without. */
  contrast: boolean;
  before: boolean;
}

const kept = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const asks = (): MediaQueryList | null => {
  try {
    return window.matchMedia("(prefers-contrast: more)");
  } catch {
    return null;
  }
};

export const look = (): Look => ({ contrast: kept(CONTRAST) === "more", before: kept(COLOURS) === "before" });

/** Puts it on the page. Before anything is drawn, and after each change. */
export function putLook(): void {
  const { contrast, before } = look();
  const to = document.documentElement.dataset;
  if (contrast || asks()?.matches) to.contrast = "more";
  else delete to.contrast;
  if (before) to.colours = "before";
  else delete to.colours;
}

export function keepLook(change: Partial<Look>): void {
  const next = { ...look(), ...change };
  try {
    if (next.contrast) localStorage.setItem(CONTRAST, "more");
    else localStorage.removeItem(CONTRAST);
    if (next.before) localStorage.setItem(COLOURS, "before");
    else localStorage.removeItem(COLOURS);
  } catch {
    /* it holds until the window closes */
  }
  putLook();
}

/** The system began or stopped to ask for more contrast. */
export const onContrast = (run: () => void): void => asks()?.addEventListener("change", run);
