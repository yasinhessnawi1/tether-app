// Where the bench listens: the mod posts what happens and fetches orders, the hook asks.
// A Unix socket for each session, on Windows 127.0.0.1, as the design has it.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { randomBytes } from "node:crypto";

export class Door {
  constructor({ dir, note, onAsk }) {
    this.note = note;
    this.onAsk = onAsk;
    this.key = randomBytes(16).toString("hex");
    this.socket = process.platform === "win32" ? null : path.join(dir, "door.sock");
    this.answers = new Map();
    this.orders = [];
    this.waiting = null;
    this.next = 1;
    /** When the mod last had a request open here. */
    this.seen = 0;
  }

  async open() {
    this.server = http.createServer((q, a) => this.#answer(q, a).catch(() => a.destroy()));
    this.server.requestTimeout = 0;
    if (this.socket) fs.rmSync(this.socket, { force: true });
    await new Promise((r, no) => {
      this.server.on("error", no);
      if (this.socket) this.server.listen(this.socket, r);
      else this.server.listen(this.port ?? 0, "127.0.0.1", r);
    });
    if (!this.socket) this.port = this.server.address().port;
    this.where = this.socket ?? `http://127.0.0.1:${this.port}`;
    return this.where;
  }

  /** As when Tether ends: everything open is cut. */
  shut() {
    this.waiting = null;
    this.server.closeAllConnections();
    this.server.close();
  }

  async #answer(q, a) {
    const at = new URL(q.url, "http://bench");
    if (q.headers["x-key"] !== this.key) return void a.writeHead(403).end();
    if (at.pathname === "/orders") {
      this.seen = Date.now();
      this.waiting = a;
      // Emptied on time, as Tether would, so that no request runs into its limit.
      const end = setTimeout(() => this.waiting === a && ((this.waiting = null), a.writeHead(200).end()), 240000);
      a.on("close", () => (clearTimeout(end), this.waiting === a && (this.waiting = null)));
      return this.#pass();
    }
    let text = "";
    for await (const part of q) text += part;
    if (at.pathname === "/in") {
      const now = Date.now();
      for (const item of JSON.parse(text)) {
        const { what, t, ...more } = item;
        if (what === "answer") this.answers.get(more.id)?.(more.value);
        this.answers.delete(more.id);
        this.note(`mod.${what}`, { made: t, ...more }, now);
      }
      return void a.writeHead(200).end();
    }
    if (at.pathname === "/hook") {
      const ask = { from: at.searchParams.get("from"), ...JSON.parse(text), at: Date.now(), gone: false };
      this.note("hook", { from: ask.from, event: ask.hook_event_name, tool: ask.tool_name, ask });
      a.on("close", () => {
        if (a.writableEnded) return;
        ask.gone = true;
        this.note("hook.gone", { tool: ask.tool_name });
      });
      const answer = await this.onAsk(ask);
      if (ask.gone) return;
      this.note("hook.answered", { tool: ask.tool_name, answer });
      return void a.writeHead(200).end(typeof answer === "string" ? answer : answer ? JSON.stringify(answer) : "");
    }
    a.writeHead(404).end();
  }

  #pass() {
    if (!this.waiting || !this.orders.length) return;
    const a = this.waiting;
    this.waiting = null;
    a.writeHead(200).end(JSON.stringify(this.orders.shift()));
  }

  /** Has the mod do something, and waits for what came of it. */
  order(what, more = {}, within = 10000) {
    const id = this.next++;
    this.orders.push({ id, do: what, ...more });
    this.#pass();
    return new Promise((yes, no) => {
      const late = setTimeout(() => no(new Error(`no answer to "${what}" within ${within} ms`)), within);
      this.answers.set(id, (v) => (clearTimeout(late), yes(v)));
    });
  }
}
