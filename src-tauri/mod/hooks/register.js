// Tether's ear in a session it shows as a page. It passes on what Claude writes while it is written, and
// puts into Claude's box what the person sends there. Words of a persona it gives to Claude itself, which then
// says in the session and in its transcript that they came from here. It changes nothing, decides nothing, and never
// waits for Tether. See src/talk/door.rs in Tether for the other end.

const GATHER = 50 // ms that pieces are collected
const AGAIN = 3000 // ms until Tether is tried again when it does not answer
const MOST = 256 * 1024 // letters that wait for it; more is dropped, and stands in the transcript

let place = null // a socket, or a file that says port and key
let link = null // to that port: only after the other end has proved that it is Tether
let unsent = []
let size = 0
let planned = false
let sending = false
let away = false
let listening = false
let runs = false // it hears of commands
let effort = null // as the last step was sent

const net = () => !!place?.endsWith('.json')

// A socket stands in a folder of this user alone. A port is anybody's once Tether has gone. So the key never
// goes there, nobody without it can read what does, and nothing counts that Tether has not signed. The other
// end of this is src/talk/seal.rs.
const letters = new TextEncoder()
const hex = b => Array.from(b, x => x.toString(16).padStart(2, '0')).join('')
const bytes = h => Uint8Array.from(h.match(/../g) ?? [], x => parseInt(x, 16))

async function sha(...parts) {
  const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0))
  let at = 0
  for (const p of parts) {
    all.set(p, at)
    at += p.length
  }
  return new Uint8Array(await crypto.subtle.digest('SHA-256', all))
}

async function hmac(key, text) {
  const block = new Uint8Array(64)
  block.set(key.length > 64 ? await sha(key) : key)
  return sha(block.map(b => b ^ 0x5c), await sha(block.map(b => b ^ 0x36), letters.encode(text)))
}

async function hide(key, nonce, text) {
  const out = Uint8Array.from(text)
  for (let at = 0; at < out.length; at += 32) {
    const stream = await hmac(key, `${nonce} ${at / 32}`)
    for (let i = 0; i < 32 && at + i < out.length; i++) out[at + i] ^= stream[i]
  }
  return out
}

async function way(key, name) {
  const of = what => hmac(letters.encode(key), `${name} ${what}`)
  return { hides: await of('hides'), signs: await of('signs') }
}

async function close(way, about, text) {
  const nonce = hex(crypto.getRandomValues(new Uint8Array(16)))
  const said = `${nonce}.${hex(await hide(way.hides, nonce, letters.encode(text)))}`
  return { nonce, closed: `${said}.${hex(await hmac(way.signs, `${about}\n${said}`))}` }
}

async function open(way, about, closed) {
  const [nonce, body, sign] = closed.split('.')
  if (!sign || sign !== hex(await hmac(way.signs, `${about}\n${nonce}.${body}`))) throw new Error('not Tether')
  return new TextDecoder().decode(await hide(way.hides, nonce, bytes(body)))
}

async function closely($, to, path, text, more) {
  const { nonce, closed } = await close(to.there, path, text)
  // Nobody sends this on to another place either.
  const answer = await $.http.fetch(`http://127.0.0.1:${to.port}${path}`, { ...more, method: 'POST', body: closed, redirect: 'manual' })
  if (!answer.ok) throw new Error('refused')
  return open(to.back, `${path} ${nonce}`, answer.text)
}

// The text that comes back. Throws when it was not Tether that answered.
async function ask($, path, text, more) {
  if (!net()) {
    const answer = await $.http.fetch('http://tether' + path, { ...more, method: 'POST', body: text, socketPath: place })
    if (!answer.ok) throw new Error('refused')
    return answer.text
  }
  try {
    if (!link) {
      const { port, key } = JSON.parse(await $.fs.read(place))
      if (!Number.isInteger(port) || typeof key !== 'string' || key.length < 32) throw new Error('nobody is there')
      const to = { port, there: await way(key, 'mod to tether'), back: await way(key, 'tether to mod') }
      // Before the first word: who is there?
      if ((await closely($, to, '/hello', '')) !== 'tether') throw new Error('not Tether')
      link = to
    }
    return await closely($, link, path, text, more)
  } catch (error) {
    link = null
    throw error
  }
}

function note($, what, more) {
  if (!place) return
  const last = unsent.at(-1)
  const length = more?.text?.length ?? 0
  if (size + length > MOST) {
    unsent = [{ what: 'gap' }, ...unsent.filter(n => n.what !== 'piece' && n.what !== 'gap')].slice(-200)
    size = 0
    if (what === 'piece') return plan($)
  }
  size += length
  if (what === 'piece' && last?.what === 'piece' && last.block === more.block) last.text += more.text
  else unsent.push({ what, ...more })
  plan($)
}

function plan($) {
  if (planned || away || sending) return
  planned = true
  $.clock.after(GATHER, () => send($))
}

// One at a time: two could arrive the other way round.
async function send($) {
  planned = false
  if (sending) return
  sending = true
  if (unsent.length && !away) await post($)
  sending = false
  if (unsent.length) plan($)
}

async function post($) {
  const items = unsent
  unsent = []
  size = 0
  try {
    await ask($, '/in', JSON.stringify(items))
  } catch {
    away = true
    // What is said meanwhile stands in the transcript.
    unsent = [{ what: 'gap' }, ...items.filter(n => n.what !== 'piece' && n.what !== 'gap'), ...unsent].slice(-200)
    $.clock.after(AGAIN, () => {
      away = false
      plan($)
    })
  }
}

// One waiting request is always open. Tether answers it with an order or, in time, with nothing.
async function listen($) {
  let wait = 1
  try {
    const said = await ask($, '/orders', '', { timeoutMs: 300000 })
    if (said) {
      const order = JSON.parse(said)
      let value
      try {
        value = await obey($, order)
      } catch (error) {
        value = { error: String(error?.message ?? error) }
      }
      note($, 'answer', { id: order.id, value })
      // The person waits for this one.
      await send($)
    }
  } catch {
    wait = AGAIN
  }
  $.clock.after(wait, () => listen($))
}

const short = (t, most = 240) => (typeof t === 'string' ? t.slice(0, most) : undefined)
const flat = v => (typeof v === 'string' ? v.slice(0, 2000) : Array.isArray(v) ? v.slice(0, 100).map(o => short(String(o))) : v)
const limits = all => (all ?? []).slice(0, 10).map(l => ({ kind: l.kind, percent: l.percentUsed, resets: l.resetsAt }))

async function obey($, order) {
  switch (order.do) {
    case 'fill': return await $.prompt.fill({ text: order.text, mode: 'replace' })
    case 'read': return await $.prompt.read()
    // Empties the box. With `text` only when exactly that stands there. What it holds in the end is said.
    case 'take': {
      const { text } = await $.prompt.read()
      if (!text || (typeof order.text === 'string' && text !== order.text)) return { taken: false, empty: text === '' }
      await $.prompt.fill({ text: '', mode: 'replace' })
      return { taken: (await $.prompt.read()).text === '' }
    }
    // Words that the person did not write. Claude can keep them until a turn is over, or not take them, so what became of
    // them is said later.
    case 'give': {
      const said = why => note($, 'given', { n: order.n, why: short(why, 600) })
      Promise.resolve().then(() => $.prompt.submit({ text: order.text })).then(r => said(r?.drop), e => said(String(e?.message ?? e)))
      return { given: true }
    }
    // Behind what stands there: a picture keeps its place.
    case 'add': return await $.prompt.fill({ text: order.text, mode: 'append' })
    case 'can': return { runs }
    // Lists, to look at. None of them changes anything.
    case 'commands': return (await $.command.list()).slice(0, 1000).map(c => ({ name: short(c.name), description: short(c.description), source: c.source }))
    case 'config': return (await $.config.list()).slice(0, 300).map(r => ({
      key: short(r.key), label: short(r.label), description: short(r.description, 600), kind: r.kind, value: flat(r.value), options: r.options?.slice(0, 100).map(o => short(o)), locked: !!r.isLocked,
    }))
    case 'now': {
      const { context, rateLimits } = await $.session.usage()
      const mode = (await $.state.get({ plugin: 'engine', key: 'mode' })).value
      return { mode, effort, context: { tokens: context.tokens, window: context.window, percent: context.percent }, limits: limits(rateLimits) }
    }
    case 'usage': {
      // "full" would ask Anthropic to count.
      const { context, rateLimits, cost } = await $.session.usage({ breakdown: 'summary' })
      const parts = context.breakdown
      return {
        context: { tokens: context.tokens, window: context.window, percent: context.percent },
        parts: (parts?.categories ?? []).slice(0, 40).map(c => ({ name: short(c.name), tokens: c.tokens })),
        files: (parts?.memoryFiles ?? []).slice(0, 100).map(f => ({ path: short(f.path, 1000), type: short(f.type), tokens: f.tokens })),
        limits: limits(rateLimits), cost: cost && { usd: cost.usd, unknown: !!cost.hasUnknownPrice },
      }
    }
    case 'agents': return (await $.agent.list()).slice(0, 200).map(a => ({ id: short(a.id), description: short(a.description), status: a.status, task: a.taskStatus, label: short(a.label), at: a.startTime, model: short(a.model), tokens: a.tokenCount }))
    // The person has pressed for this one, in Tether.
    case 'stop': {
      const { result, text, isError } = await $.tool.call({ tool: 'TaskStop', task_id: order.task })
      return isError ? { error: short(text ?? String(result), 600) } : { stopped: result?.task_id ?? null }
    }
    case 'tell': return { delivered: (await $.session.send({ to: { agentId: order.to }, text: order.text }))?.isDelivered === true }
    case 'mode': return { mode: (await $.state.get({ plugin: 'engine', key: 'mode' })).value }
    case 'rules': {
      const { rules = [], directories = [] } = (await $.state.get({ plugin: 'engine', key: 'rules' })).value ?? {}
      return {
        rules: rules.slice(0, 1000).map(r => ({ behavior: r.behavior, rule: short(r.rule, 500), source: short(r.source) })),
        folders: directories.slice(0, 200).map(d => ({ path: short(d.path, 1000), source: short(d.source) })), more: rules.length > 1000,
      }
    }
    case 'servers': return ((await $.state.get({ plugin: 'engine', key: 'servers' })).value ?? []).slice(0, 200).map(s => ({ name: short(s.name), scope: short(s.scope), state: s.state }))
    // A question of the person beside the talk. A copy answers it, and nothing of it stays here. It may take minutes, so it
    // is not waited for: other orders go on.
    case 'beside': {
      const { name, prompt } = order
      let asked
      try {
        asked = $.model.fork({ prompt })
      } catch {
        return { error: 'no fork' }
      }
      Promise.resolve(asked).then(
        r => note($, 'beside', r?.isAnswered ? { name, text: String(r.text ?? '').slice(0, 100000) } : { name, why: short(String(r?.reason ?? ''), 300) }),
        error => note($, 'beside', { name, why: short(String(error?.message ?? error), 300) }),
      )
      return { begun: true }
    }
    // The person has pressed for it, in Tether. The talk ends before this prompt then; Claude refuses it under a turn.
    case 'back': {
      const rows = await $.session.messages({ id: order.session })
      const n = Array.isArray(rows) ? rows.findIndex(r => r.role === 'user' && r.handle === order.to) : -1
      if (n < 0) return { error: 'gone' }
      if (n === 0) return { error: 'first' }
      if (order.look) return { can: true }
      await $.session.load({ id: order.session, messages: rows.slice(0, n) })
      return { back: true }
    }
    default: return { error: 'unknown order' }
  }
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    place = (await $.env.get('TETHER_VIEW')) || null
    if (place && !listening) {
      listening = true
      $.clock.after(1, () => listen($))
    }
    return next(e)
  })
  on('turn.step', async function* ($, e, next) {
    const beneath = next(e)
    // What agents write stands in their own transcripts.
    const mine = place && !e.agentId
    if (mine) effort = e.effort ?? null
    let block = null
    for await (const piece of beneath) {
      if (mine && piece.kind !== 'engine') {
        const of = piece.kind === 'text' ? `${e.index}.${piece.index}` : null
        if (block !== null && block !== of) note($, 'end')
        block = of
        if (of) note($, 'piece', { block: of, text: piece.text })
      }
      yield piece
    }
    if (block !== null) note($, 'end')
    return await beneath.result
  })
  on('session.append', async ($, e, next) => {
    if (!e.agentId) note($, 'row')
    return next(e)
  })
  on('turn.complete', async ($, e, next) => {
    if (!e.agentId) note($, 'over')
    return next(e)
  })
  on('prompt.submit', async ($, e, next) => {
    note($, 'submit', { text: e.text })
    return next(e)
  })
  // What Claude would say next in the person's place. An older Claude Code does not tell.
  try {
    on('prompt.suggest', async ($, e, next) => {
      const done = await next(e)
      if (done?.isShown) note($, 'suggest', { text: short(e.text, 500) })
      return done
    })
  } catch {
    // The box stays empty.
  }
  // The proof that a command has begun. An older Claude Code may not know this event.
  try {
    on('command.run', async ($, e, next) => {
      if (e.origin?.kind === 'composer') note($, 'ran', { command: e.command, args: e.args })
      // It is known again with the next answer.
      if (e.command === 'effort' || e.command === 'model') effort = null
      return next(e)
    })
    runs = true
  } catch {
    // Its commands stay in the terminal.
  }
}
