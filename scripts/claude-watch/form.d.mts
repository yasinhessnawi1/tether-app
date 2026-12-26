export interface News { from: string; to: string; new: string[]; gone: string[]; lines: string[]; bench: "passed" | "failed" | "not run" }
/** Throws when it has not the form of news. */
export function clean(text: string): News;
export function newer(a: string, b: string): boolean;
