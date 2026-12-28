let dir = null
let done = 0
const log = []
const say = ($, what) => {
  log.push(what)
  return $.fs.write(dir + '/mod.json', JSON.stringify(log)).catch(() => {})
}
async function turn($) {
  try {
    const order = JSON.parse(await $.fs.read(dir + '/order.json'))
    if (order.n > done) {
      done = order.n
      if (order.do === 'submit') {
        const { n, do: _, ...args } = order
        // Not waited for: the person's words come meanwhile.
        $.prompt.submit(args).then(r => say($, { n, result: r }), e => say($, { n, error: String(e?.message ?? e) }))
        await say($, { n, asked: true })
      } else if (order.do === 'read') await say($, { n: order.n, box: (await $.prompt.read()).text })
    }
  } catch {}
  $.clock.after(100, () => turn($))
}
export function register(on) {
  on('session.start', async ($, e, next) => {
    if (!dir) {
      dir = await $.env.get('TRIAL_DIR')
      $.clock.after(1, () => turn($))
    }
    return next(e)
  })
  on('prompt.submit', async ($, e, next) => {
    await say($, { submit: e.text, origin: e.origin, turnId: !!e.turnId, wait: e.wait })
    const r = await next(e)
    await say($, { submitted: e.text.slice(0, 40), drop: r?.drop ?? null })
    return r
  })
}
