// Tether's ear in a session it shows as a page. It passes on what Claude writes while it is written, and
// puts into Claude's box what the person sends there. It changes nothing, decides nothing, and never
// waits for Tether. See src/talk/door.rs in Tether for the other end.

const GATHER = 50 // ms that pieces are collected
const AGAIN = 3000 // ms until Tether is tried again when it does not answer
const MOST = 256 * 1024 // letters that wait for it; more is dropped, and stands in the transcript

let place = null // a socket, or a file that says port and key
let port = null // from that file
let unsent = []
let size = 0
let planned = false
let sending = false
let away = false
let listening = false

const net = () => !!place?.endsWith('.json')

async function ask($, path, init) {
  if (!net()) return $.http.fetch('http://tether' + path, { ...init, socketPath: place })
  port ??= JSON.parse(await $.fs.read(place))
  return $.http.fetch(`http://127.0.0.1:${port.port}${path}`, { ...init, headers: { 'x-key': port.key } })
}

function note($, what, more) {
  if (!place) return
  const last = unsent.at(-1)
  const letters = more?.text?.length ?? 0
  if (size + letters > MOST) {
    unsent = [{ what: 'gap' }, ...unsent.filter(n => n.what !== 'piece' && n.what !== 'gap')].slice(-200)
    size = 0
    if (what === 'piece') return plan($)
  }
  size += letters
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
  while (unsent.length && !away) await post($)
  sending = false
}

async function post($) {
  const items = unsent
  unsent = []
  size = 0
  try {
    const { ok } = await ask($, '/in', { method: 'POST', body: JSON.stringify(items) })
    if (!ok) throw new Error('refused')
  } catch {
    port = null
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
    const answer = await ask($, '/orders', { timeoutMs: 300000 })
    if (!answer.ok) throw new Error('refused')
    if (answer.text) {
      const order = JSON.parse(answer.text)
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
    port = null
    wait = AGAIN
  }
  $.clock.after(wait, () => listen($))
}

async function obey($, order) {
  switch (order.do) {
    case 'fill': return await $.prompt.fill({ text: order.text, mode: 'replace' })
    case 'read': return await $.prompt.read()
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
}
