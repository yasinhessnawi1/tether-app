// Notes what a mod is told at each place around the prompt. It draws one note with three buttons, as a plugin of
// somebody else would, so that a trial can see what of it reaches another mod and what a digit does.

const SITES = ['AbovePromptList', 'StatusLine', 'PromptHint', 'InfoNotice', 'TurnDuration', 'AgentRow', 'Placeholder']
let door = null
let key = ''
let last = {}

async function say($, what, more) {
  if (!door) {
    door = (await $.env.get('BENCH_DOOR')) ?? null
    key = (await $.env.get('BENCH_KEY')) ?? ''
  }
  if (!door) return
  const web = door.startsWith('http')
  const init = { method: 'POST', headers: { 'x-key': key, 'content-type': 'application/json' }, body: JSON.stringify([{ what, t: Date.now(), ...more }]) }
  await $.http.fetch(web ? door + '/in' : 'http://bench/in', web ? init : { ...init, socketPath: door }).catch(() => {})
}

export function register(on) {
  for (const component of SITES) {
    on('ui.render', { component }, async ($, e, next) => {
      const now = JSON.stringify(e.props)
      const at = `${component} ${e.requestId}`
      if (last[at] !== now) {
        last[at] = now
        $.clock.after(1, () => say($, 'site', { component, props: e.props }))
      }
      return next(e)
    })
  }
  on('ui.render', { component: 'AbovePrompt' }, async ($, e, next) => {
    if (e.props.hasSurvey || (await $.env.get('BENCH_NOTE')) !== '1') return next(e)
    const { Box, Text, Button } = $.ui.resolve(e)
    const button = (hotkey, label) => Button({ key: `b${hotkey}`, hotkey, label, plain: true, onPress: () => say($, 'pressed-note', { hotkey }) })
    return Box({ flexDirection: 'column', children: [
      Text({ children: ['A note · The heron stands in the reeds.'] }),
      Box({ gap: 3, children: [button('1', 'Look'), button('2', 'Knew it'), button('0', 'Dismiss')] }),
    ] })
  })
}
