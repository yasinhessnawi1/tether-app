// A small model server that plays a script. It speaks just enough of the Messages protocol for
// Claude Code, on this machine only, and nothing it says comes from a model.
//
// A prompt names its play with a word `play:<name>`. Which step comes next is counted from the
// conversation in the request, so agents, retries and side questions need no memory here.
//
// A step is { text?, thinking?, pieces?, gap?, before?, tools?, wait?, usage?, error? }, or a function of the
// request that gives one:
//   text      what is said, in `pieces` pieces with `gap` milliseconds between them
//   before    milliseconds of silence first
//   wait      an async function that is awaited before the tools are named
//   usage     other counts than the small ones
//   tools     [{ name, input }]
//   error     { status, type, message } instead of an answer
import http from "node:http";

const said = (content) => (typeof content === "string" ? [content] : content.filter((b) => b.type === "text").map((b) => b.text));
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

/** The play a conversation is in, and how many answers it has had there. */
export function place(messages) {
  let name = null;
  let step = 0;
  for (const m of messages) {
    if (m.role === "assistant") step += 1;
    else {
      // What Claude Code adds by itself may repeat an old prompt; only the last word counts.
      const all = said(m.content).filter((t) => !t.includes("<system-reminder>")).join("\n").match(/\bplay:[a-z0-9-]+/g);
      if (all) [name, step] = [all.at(-1).slice(5), 0];
    }
  }
  return { name, step };
}

/** A stamp in the text, to measure how long a piece is on its way. */
export const stamp = () => `t${Date.now()}t`;
export const STAMP = /t(\d{13})t/g;

export class Model {
  constructor(plays, note = () => {}) {
    this.plays = plays;
    this.note = note;
    this.requests = [];
    this.server = http.createServer((q, a) => this.#answer(q, a).catch((e) => (note("model.fault", { e: String(e) }), a.destroy())));
  }

  async open() {
    await new Promise((r) => this.server.listen(0, "127.0.0.1", r));
    return (this.url = `http://127.0.0.1:${this.server.address().port}`);
  }

  close() {
    this.server.closeAllConnections();
    this.server.close();
  }

  async #answer(q, a) {
    let text = "";
    for await (const part of q) text += part;
    const path = q.url.split("?")[0];
    if (q.method !== "POST" || !path.startsWith("/v1/messages")) {
      this.note("model.other", { method: q.method, path });
      return void a.writeHead(path === "/api/hello" ? 200 : 404, { "content-type": "application/json" }).end("{}");
    }
    const body = JSON.parse(text);
    if (path.endsWith("/count_tokens")) return void a.writeHead(200, { "content-type": "application/json" }).end('{"input_tokens":100}');
    const { name, step } = place(body.messages);
    const main = (body.tools ?? []).length > 3;
    const kept = { path, name, step, main, model: body.model, tools: (body.tools ?? []).map((t) => t.name), stream: !!body.stream, body, agent: q.headers };
    this.requests.push(kept);
    this.note("model.asked", { play: name, step, main, model: body.model });
    const play = main || this.plays[name]?.side ? this.plays[name] : null;
    let now = Array.isArray(play) ? play[step] : play?.steps?.[step];
    if (typeof now === "function") now = await now(kept);
    // Side requests: a title, a guess at the next prompt.
    now ??= { text: main ? "Done." : (this.side?.(kept) ?? "ok") };
    if (now.error) {
      const { status, type, message } = now.error;
      return void a.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify({ type: "error", error: { type, message } }));
    }
    let gone = false;
    a.on("close", () => (gone = !a.writableEnded));
    const id = `msg_bench${String(this.requests.length).padStart(6, "0")}`;
    const usage = { input_tokens: 100, cache_creation_input_tokens: 0, cache_read_input_tokens: 0, output_tokens: 1, ...now.usage };
    const whole = { id, type: "message", role: "assistant", model: body.model, content: [], stop_reason: null, stop_sequence: null, usage };
    const stop = now.tools?.length ? "tool_use" : "end_turn";
    const tools = (now.tools ?? []).map((t, i) => ({ type: "tool_use", id: `toolu_${id.slice(4)}_${i}`, name: t.name, input: t.input }));
    if (!body.stream) {
      if (now.before) await pause(now.before);
      whole.content = [...(now.text ? [{ type: "text", text: now.text }] : []), ...tools];
      whole.stop_reason = stop;
      return void a.writeHead(200, { "content-type": "application/json", "request-id": id }).end(JSON.stringify(whole));
    }
    a.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", "request-id": id });
    a.socket.setNoDelay(true);
    const say = (type, more) => gone || a.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...more })}\n\n`);
    say("message_start", { message: whole });
    let index = 0;
    const block = async (start, deltas) => {
      say("content_block_start", { index, content_block: start });
      for (const d of deltas) {
        if (gone) return;
        const delta = typeof d === "function" ? d() : d;
        say("content_block_delta", { index, delta });
        if (now.gap) await pause(now.gap);
      }
      say("content_block_stop", { index });
      index += 1;
    };
    if (now.before) await pause(now.before);
    if (now.thinking) await block({ type: "thinking", thinking: "", signature: "" }, [{ type: "thinking_delta", thinking: now.thinking }, { type: "signature_delta", signature: "bench" }]);
    if (now.text !== undefined) {
      const n = now.pieces ?? 1;
      const size = Math.ceil(now.text.length / n) || 1;
      const parts = now.stamped
        ? Array.from({ length: n }, (_, i) => () => ({ type: "text_delta", text: `${stamp()} word ${i}${i % 8 === 7 ? "\n" : " "}` }))
        : Array.from({ length: Math.ceil(now.text.length / size) }, (_, i) => ({ type: "text_delta", text: now.text.slice(i * size, (i + 1) * size) }));
      await block({ type: "text", text: "" }, parts);
    }
    if (now.wait) await now.wait();
    for (const t of tools) await block({ ...t, input: {} }, [{ type: "input_json_delta", partial_json: JSON.stringify(t.input) }]);
    say("message_delta", { delta: { stop_reason: stop, stop_sequence: null }, usage: { output_tokens: 20 } });
    say("message_stop", {});
    this.note(gone ? "model.cut" : "model.said", { play: name, step, main });
    a.end();
  }
}
