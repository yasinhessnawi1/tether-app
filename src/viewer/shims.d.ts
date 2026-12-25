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
  export function readFileSync(path: string, encoding: "utf8"): string;
  export function readdirSync(path: string, options: { recursive: true }): string[];
}
declare module "node:module" {
  export function createRequire(from: string | URL): { (id: string): any; resolve(id: string): string };
}
