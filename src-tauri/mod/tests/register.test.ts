import { expect, mock, test } from 'claude-code/testing'

// Runs with `claude plugin test`. More cases stand in Tether's own tests, where they are quick.
test('every piece passes unchanged, whether Tether is there or not', async ($, on) => {
  const clock = mock.clock(on)
  mock.env(on, { TETHER_VIEW: '/tmp/nobody.sock' })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  on('http.fetch', () => {
    throw new Error('nobody is there')
  })
  await $.session.start({ cwd: '/', surface: 'terminal', isInteractive: true })
  await clock.advance(10000)
  expect(clock.now()).toBe(10000)
})
