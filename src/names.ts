import { Here } from "./platform";
// What a machine is called on screen. A paired machine's id is a key nobody can read.
const labels = new Map<string, string>();

export function learnNames(machines: { id: string; label: string }[]): void {
  for (const m of machines) if (m.label) labels.set(m.id, m.label);
}

export function machineName(id: string): string {
  if (id === "local") return Here;
  return labels.get(id) ?? (id.startsWith("peer:") ? "another machine" : id);
}
