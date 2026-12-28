/** When a key was last typed in a terminal of each other machine: until it is quiet, its line is kept free for that. */
const at = new Map<string, number>();

export const typedNow = (machine: string): void => {
  if (machine !== "local") at.set(machine, Date.now());
};

export const typedAt = (machine: string): number => at.get(machine) ?? 0;
