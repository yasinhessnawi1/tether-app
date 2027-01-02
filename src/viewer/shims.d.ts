declare module "markdown-it-task-lists" {
  const plugin: any;
  export default plugin;
}
declare module "markdown-it-footnote" {
  const plugin: any;
  export default plugin;
}
declare module "katex/dist/katex.min.css";

// The table tests read one stylesheet from node_modules; the project has no @types/node.
declare module "node:fs" {
  export function mkdtempSync(prefix: string): string;
  export function readFileSync(path: string, encoding: "utf8"): string;
  export function readdirSync(path: string, options: { recursive: true }): string[];
}
declare module "node:module" {
  export function createRequire(from: string | URL): { (id: string): any; resolve(id: string): string };
}

declare module "node:child_process" {
  export function execFileSync(file: string, args: string[], options: { encoding: "utf8" }): string;
}

declare module "node:os" {
  export function tmpdir(): string;
}

declare module "node:path" {
  export function basename(path: string): string;
  export function join(...parts: string[]): string;
}
