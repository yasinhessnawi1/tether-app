// The bench's ear in Claude Code: it passes on what happens and takes a few orders.
// It decides nothing, and it never waits for the bench inside an event.

let door = null // where the bench listens: a socket's path, or http://127.0.0.1:port
let key = ''
let gather = 50 // milliseconds that pieces are collected
let join = false // pieces of one text that wait together go as one
let unsent = []
let planned = false
let listening = false

function at(path) {
  return door.startsWith('http') ? door + path : 'http://bench' + path
}

function how(rest) {
  const init = { ...rest, headers: { 'x-key': key, 'content-type': 'application/json' } }
  return door.startsWith('http') ? init : { ...init, socketPath: door }
}

function note($, what, more) {
  const last = unsent.at(-1)
  if (join && what === 'piece' && last?.what === 'piece' && last.kind === more.kind && last.agentId === more.agentId && last.step === more.step && last.text !== undefined) last.text += more.text ?? ''
  else unsent.push({ what, t: Date.now(), ...more })
  if (planned || !door) return
  planned = true
  $.clock.after(gather, () => send($))
}

async function send($) {
  planned = false
  const items = unsent
  unsent = []
  try {
    await $.http.fetch(at('/in'), how({ method: 'POST', body: JSON.stringify(items) }))
  } catch (error) {
    // The bench is away: kept, and tried again with the next event or a second later.
    unsent = [...items, ...unsent].slice(-2000)
    if (!planned) {
      planned = true
      $.clock.after(1000, () => send($))
    }
  }
}

// One waiting request is always open. The bench answers it with an order or with nothing.
async function listen($) {
  let wait = 1
  try {
    const answer = await $.http.fetch(at('/orders'), how({ timeoutMs: 300000 }))
    if (answer.ok && answer.text) {
      const order = JSON.parse(answer.text)
      let value
      try {
        value = await obey($, order)
      } catch (error) {
        value = { error: String(error?.message ?? error) }
      }
      note($, 'answer', { id: order.id, value })
    }
    if (!answer.ok) wait = 500
  } catch (error) {
    wait = 500
  }
  $.clock.after(wait, () => listen($))
}

async function obey($, order) {
  switch (order.do) {
    case 'fill': return await $.prompt.fill({ text: order.text, mode: order.mode ?? 'replace' })
    case 'read': return await $.prompt.read()
    case 'commands': return await $.command.list()
    case 'config': return await $.config.list()
    case 'agents': return await $.agent.list()
    case 'tools': return (await $.tool.list()).map(t => t.name)
    case 'info': return await $.session.info()
    case 'usage': return await $.session.usage('full')
    case 'mode': return (await $.state.get({ plugin: 'engine', key: 'mode' })).value
    case 'rules': return (await $.state.get({ plugin: 'engine', key: 'rules' })).value
    case 'servers': return (await $.state.get({ plugin: 'engine', key: 'servers' })).value
    case 'tell': return await $.session.send({ to: { agentId: order.to }, text: order.text })
    case 'stop': return await $.tool.call({ tool: 'TaskStop', task_id: order.task })
    case 'rows': return await $.session.messages(order.session ? { id: order.session } : {})
    case 'load': {
      const rows = await $.session.messages({ id: order.session })
      const all = Array.isArray(rows) ? rows : []
      const upTo = all.findIndex(r => r.role === 'user' && r.text.includes(order.before))
      return { of: all.length, kept: upTo, came: await $.session.load({ id: order.session, messages: all.slice(0, upTo) }) }
    }
    // Not waited for: other orders go on while the model thinks.
    case 'fork': {
      const { name, prompt, effort } = order
      const from = Date.now()
      $.model.fork({ prompt, ...(effort ? { effort } : {}) }).then(
        reply => note($, 'fork', { name, ms: Date.now() - from, reply }),
        error => note($, 'fork', { name, ms: Date.now() - from, error: String(error?.message ?? error) }))
      return { begun: true }
    }
    case 'runtime': return await runtime($, order.file)
    default: return { error: 'unknown order' }
  }
}

async function runtime($, file) {
  const one = async f => {
    try {
      return await f()
    } catch (error) {
      return String(error?.message ?? error)
    }
  }
  const hex = b => Array.from(new Uint8Array(b), x => x.toString(16).padStart(2, '0')).join('')
  return {
    crypto: await one(() => Object.getOwnPropertyNames(crypto).concat(Object.getOwnPropertyNames(Object.getPrototypeOf(crypto)))),
    subtle: await one(() => Object.getOwnPropertyNames(crypto.subtle).concat(Object.getOwnPropertyNames(Object.getPrototypeOf(crypto.subtle)))),
    importKey: await one(() => typeof crypto.subtle.importKey),
    sha256: await one(async () => hex(await crypto.subtle.digest('SHA-256', new TextEncoder().encode('heron')))),
    random: await one(() => [1, 2].map(() => hex(crypto.getRandomValues(new Uint8Array(8))))),
    'ms for 16384 digests': await one(async () => {
      const from = performance.now()
      for (let i = 0; i < 16384; i++) await crypto.subtle.digest('SHA-256', new Uint8Array(96))
      return Math.round(performance.now() - from)
    }),
    file: await one(() => $.fs.read(file)),
  }
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    door = (await $.env.get('BENCH_DOOR')) ?? null
    key = (await $.env.get('BENCH_KEY')) ?? ''
    gather = Number((await $.env.get('BENCH_GATHER')) ?? 50)
    join = (await $.env.get('BENCH_JOIN')) === '1'
    note($, 'session.start', { e })
    if (door && !listening) {
      listening = true
      $.clock.after(1, () => listen($))
    }
    return next(e)
  })
  on('session.end', async ($, e, next) => {
    note($, 'session.end', { e })
    await send($)
    return next(e)
  })
  on('session.state', async ($, e, next) => {
    note($, 'session.state', { status: e.status, waitingFor: e.waitingFor })
    return next(e)
  })
  on('session.stop', async ($, e, next) => {
    note($, 'session.stop', { e })
    return next(e)
  })
  on('session.load', async ($, e, next) => {
    note($, 'session.load', { e })
    return next(e)
  })
  on('session.append', async ($, e, next) => {
    note($, 'session.append', { uuid: e.uuid, door: e.door, type: e.message.type, name: e.message.name, meta: e.message.isMeta, agentId: e.agentId })
    return next(e)
  })
  on('turn.start', async ($, e, next) => {
    note($, 'turn.start', { turnId: e.turnId, agentId: e.agentId, text: e.text })
    return next(e)
  })
  on('turn.step', async function* ($, e, next) {
    const beneath = next(e)
    for await (const piece of beneath) {
      if (piece.kind !== 'engine') note($, 'piece', { kind: piece.kind, text: piece.text ?? piece.json, name: piece.name, agentId: e.agentId, step: e.index })
      yield piece
    }
    return await beneath.result
  })
  on('turn.complete', async ($, e, next) => {
    note($, 'turn.complete', { turnId: e.turnId, agentId: e.agentId, reason: e.reason, aborted: e.isAborted, ms: e.durationMs })
    return next(e)
  })
  on('prompt.submit', async ($, e, next) => {
    note($, 'prompt.submit', { text: e.text, origin: e.origin, wait: e.wait, turnId: e.turnId, command: e.command, attachments: e.attachments })
    return next(e)
  })
  on('prompt.suggest', async ($, e, next) => {
    note($, 'prompt.suggest', { text: e.text })
    return next(e)
  })
  on('command.run', async ($, e, next) => {
    note($, 'command.run', { command: e.command, args: e.args, origin: e.origin })
    const result = await next(e)
    note($, 'command.done', { command: e.command, text: result?.text })
    return result
  })
}
