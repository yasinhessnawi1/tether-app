# The bench

The real, unmodified Claude Code in a pseudo-terminal, against a small scripted model on the same
machine, with a made-up home and a made-up key. It answers one kind of question: what does Claude Code
do, in this version, on this system? Nothing here is part of the app.

It runs on GitHub's machines only, never on a machine where somebody uses Claude. There, Anthropic's
addresses are blocked after the install, so what works, works without an account.

    build.yml   bench=linux,mac,windows or all   trials=first,03-send+09-shell   claude=<version>

A comma starts a job of its own, a plus joins, and `mac:first` is for that system alone. Without `trials`
every file in `trials/` is played, in four jobs for each system. What came of them is kept for two weeks
as `bench-<system>-<n>`: `found.json` is the answer, beside it are every event with its time, the screens
and the transcripts.

`26-race` runs only when it is named (`trials=26-race`): it measures how fast Claude Code takes a digit, no rule of Tether
rests on that, and its many moments make it slow and touchy on a busy machine.

| | |
|---|---|
| `run.mjs` | plays the trials |
| `claude.mjs` | one session: start, first dialogs, keys, screen, every witness on one clock |
| `model.mjs` | the scripted model; `play:<name>` in a prompt picks what it answers |
| `door.mjs`, `mod/`, `hook.mjs` | what would be Tether: the socket, the mod, the permission hook |
| `trials/` | the questions |

A trial exports `title`, `minutes` and `run(t)`, and puts what it saw in `t.found`. A trial passes when it
could be played; whether the answer is the wished one is for the reader. A trial that goes on after a case
it could not play writes `{ fault }` for that case, and one of them is enough to make the trial fail.

What it cannot see: the very first start (it needs Anthropic's address), anything that belongs to a
signed-in account, and what a real model would say.
