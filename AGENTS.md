# Lumenna, for agents that review it

Lumenna's standards are in its `CLAUDE.md` files. This file says how to find them and what
matters most in a review; it repeats no rule in full, so where the two differ, `CLAUDE.md` is
right.

**Before reviewing, open these with your own tools and read each to the end.** Your instructions
may hold only part of them, or none: they are longer than most agents load by themselves. Read
them 200 lines at a time, one part to a command, since a tool cuts the middle out of a long
answer (it did of Android's and Apple's), and read again any part that came back cut.

1. `CLAUDE.md` at the top: the standing decisions and the contract every app keeps.
2. The `CLAUDE.md` beside each thing the change touches: `apps/<app>/CLAUDE.md`, and
   `crates/<crate>/CLAUDE.md` for `app`, `core`, `host`, `parse`, `store` and `sync`. When the
   change adds or changes a function, the other apps' too, for why one goes without it.
3. `ROADMAP.md`, when something looks missing: it may be decided and still to come.

Say which of them you read, and which only in part.

## Code Review Rules

Review what the change does and what it leaves out. In order of weight:

1. **No data lost.** Devices of different versions sync for good. A write takes the version the
   person edited, a field this build cannot read survives, a field added to the model is exported,
   and everything a person does can be undone.
2. **Every platform has every function.** The platforms are iPhone, iPad, Mac, Apple Watch,
   Android, Wear OS, the Orbit and BrailleSense, Windows, GTK, the web, BTSpeak, the braille
   readers (`apps/bread`), Emacs, the CLI and PowerShell. A function one has and another lacks is a
   finding, unless that platform truly cannot support it: its system, hardware or kind of
   interface has no way to do it. "It shipped later", "few would use it there" and "it is more
   work there" are not reasons. Where a platform is left out, its `CLAUDE.md`, `ROADMAP.md` or a
   comment should say why, and a reason missing or no longer true is a finding too. When a change
   adds or changes a function, end the review with a line for each platform above, whether or not
   there are findings: it has it (and where), it gets it from the core, it cannot and why, or it
   is missing.
3. **What apps have in common is in the core.** As much as can be shared is: rules, order, which
   actions apply, defaults, validation, and every word a person reads or hears. An app draws what
   the core returns, in its platform's own controls, and decides nothing else. The same logic or
   wording in two apps, a table an app keeps of its own, or an app comparing kinds or strings to
   decide something belongs in `crates/`. What stays in an app is what is truly the platform's:
   its controls, its formats, its system's services. A device SDK's own words are the one
   exception, as `CLAUDE.md` says.
4. **Accessible as it is built.** A screen reader and a braille display get every name, role,
   state and change; focus lands where the person expects and never moves by itself; colour or an
   emoji is never the only sign of something. Everything works from the keyboard.
5. **Correct**, with a test named as the sentence it asserts, and the notes changed where what
   they say has.

Report only what you can show: the file and line, what a person would meet, and what makes it
happen. Leave out style, and guesses you did not check in the code. Say so if you find nothing.
Change no files.
