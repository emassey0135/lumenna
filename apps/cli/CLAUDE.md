# The CLI

Read when working in `apps/cli/`: `lum`, `lum rpc`, `lum mcp` and the daemon. The root `CLAUDE.md` holds what every part of Lumenna shares; this is what is easy to get wrong here.

Run it with `LUMENNA_PROFILE=/some/dir ./target/debug/lum ...` to keep test data out of the
real profile.

- **`lum` does everything the app does**, for whoever uses it as their main interface:
  every row action the core offers (`ActionKind`) has a command, which
  `every_action_the_app_offers_has_a_command_that_does_it` (`tests/cli.rs`) checks through an
  exhaustive match, so a new kind does not compile until a command does it. A form's field is
  a flag of `task edit` or `block edit`; a place is a listing (`plan` is Today, `task list deleted`
  the trash).
- **Every noun is a subcommand group** (`lum task ...`, `lum block ...`). Verbs that act
  *across* nouns stay at the top: `plan`, `assign`, `unassign`, `start`, `pause`, `stop`.
- **Row numbers are counted within a kind, against the last listing of that kind.** The
  listing file stores `kind<TAB>id` per line, and a listing replaces only the kinds it lists
  (`Profile::remember`), so `lum task list`, then `lum block list`, then `lum assign 2 --block
  1` resolves each half against the right thing. A kind listed with nothing keeps an empty
  line, so its numbers are refused as that listing's. `lum plan` records blocks *and*
  assignments, so `lum start 1` works after it. A command that takes more than one kind
  (`lum reminder add 1`) means the one listed last (`Profile::row_of_any`).
- **The last listing is recorded from the response**, in `run` (`listing_of`), and only `Rows`
  and `Plan` write it: a mutation must not renumber what the user is working against, or
  `lum task done 1` twice would mean two different tasks. A listing that cannot be kept says so
  and removes the older one, whose numbers would otherwise be taken for its own.
- **What is done after a question is done to what was asked about** (`asked_about`, the asked
  action's own identifier), never to the name typed, which a sync may have given to another
  record while the question was open.
- **`load_all_years` is deliberate** (in the host's operations a row number resolves to). Lazy
  year loading keeps a watch viable, but anything looking a block or assignment up *by
  identifier* cannot know which year to open.
- **`api.rs` is an envelope, not the surface** (`lumenna_host::rpc::api`, used here as `api`):
  the contract version and an `Outcome` wrapping a surface record, rendered as prose or JSON,
  neither computing anything the other lacks. A command reachable only by reading prose off
  stdout is not on the surface. **`--json` is a versioned compatibility contract** for scripts:
  reshaping `api.rs` or a surface record is a breaking change.
- **The shell completes names from the store** (`complete.rs`, clap_complete's dynamic mode):
  `lum completions <shell>` prints a registration that asks `lum` itself (`COMPLETE=bash lum`)
  as one types, so a project, label or saved filter argument offers the store's names.
- **`lum assist` runs one operation of the assistant table** (`assist.rs`), for a shell
  script, as RPC's `assist` runs it for a client that stays (`lumenna_host::rpc::assist`, whose
  `arguments_of` `lum mcp` reads with too): `name=value` pairs typed by each parameter's kind,
  or one JSON object (`--args`, `-` for standard input). Unlike MCP, a name the operation does
  not take is refused, since a script's typo should not pass for an empty parameter.
  Identifiers only: row numbers are `lum task`'s. `--list` writes the table (`Operations` in the
  envelope), equal to RPC's `assist.list` (`tests/rpc.rs`). An operation that `confirms`
  refuses without `confirm=true`, with the core's question.
- **`lum complete line|filter|project|label TEXT`** says what could come next at the end of the
  text (`Completions` in the envelope, `Lumenna::complete_typed`, RPC's `complete`): a line's and
  a filter's from the parser's own completion, a name's from the store. The shell's completion
  (`COMPLETE=`) is clap's and offers names only; this is for a client completing what clap
  cannot see inside one argument.
- **A question the core asks before an action is asked of the record as the surface finds it**
  (`Lumenna::actions_of`), never one the CLI matched itself: matched its own way, nothing
  found meant nothing asked, and the action went ahead. `lum project rm` asks the core's choice
  of answers (trash its tasks, or keep them), unless `--keep-tasks` or `--yes` says.
- **`--json` writes a failure as JSON too**, on standard output: `{"version", "error":
  {"reason", "kind"}}`.
- **`lum mcp` and `lum notify` take the automatic backup hourly** (`durability::back_up_hourly`),
  as `lum rpc` does: each stays running.
- **A logon task runs `lum daemon run --detach`** on Windows, which leaves its console as it
  starts (writing to `daemon.log` in the profile), so the window shown at logon closes and
  closing it cannot stop the daemon; its paths are written without `\\?\`. A daemon takes
  `daemon.lock` too, so a second is refused even while the first waits its turn for the
  endpoint, serving nothing to ask.
- **`build.rs` gives `lum` an 8 MiB main-thread stack on Windows**, as Linux and macOS have:
  Windows' 1 MiB overflows in clap's derived parser in a debug build as commands are added.
- **`lum daemon install` runs `lum daemon run` as a service** (`service.rs`), always with
  `--profile`: a systemd user unit on Linux, a LaunchAgent on macOS, a logon task on Windows.
  `--at-boot`, Linux's alone, is for a computer nobody logs in to (`loginctl enable-linger`; a
  BTSpeak, found by `/BTSpeak`, logs its person in at every start and needs none): never done
  unasked, since it makes every user service of the account's do the same, and only said, not
  undone, by `uninstall`. A profile other than the default gets a service name of its own.
  `lum --json daemon status` carries `service` (`installed`, `running`) in the envelope, which
  Emacs's Sync in the background reads.
- **`lum mcp` is the surface for an assistant** (`mcp.rs`, the Model Context Protocol over
  stdio, on `rmcp`): each tool is an operation of the core's assistant table
  (`records::assistant`, its schema and annotations built from it), run through
  `Lumenna::assist` as Siri's and Gemini's are, and answers with its record in the envelope
  `--json` writes; a refusal is a tool error in the core's words. A tool is added there, not here. Read-only unless
  `--writes`, or `LUMENNA_MCP_WRITES` holding `true` or `1` and nothing else, set where the person
  configures the client. Resources: today, every open task,
  the blocks, and templates for a day, a task and a filter (`lumenna://tasks/{query}`,
  escaped). Identifiers, never row numbers. Delete from Trash is not offered (trash and undo
  are); erasing permanently is (`erase_task_permanently`, `erase_everything_deleted`), and
  without `confirm: true` each refuses with the core's question for the model to ask. A
  resource subscribed to is told of when it reads otherwise, whoever wrote:
  `subscriptions/listen` for a 2026-07-28 client (`accepted_subscription_filter` keeps only
  what is a resource), `resources/subscribe` for the rest. One poller per process looks each
  second at the heads (this process's writes) and `outside_version` (another's, even into a
  year's document not loaded here, which the heads alone miss), and only then are the
  subscribed resources read again. Tests drive the real server over stdio
  (`tests/mcp.rs`), another `lum` writing beside it.
- **`lum mcp bundle [FILE]` writes a Claude Desktop extension** (`lumenna_host::claude_desktop`) that
  runs this `lum`, or, with `--macos` and `--windows`, carries those two, as `release.yml` makes it.
  It opens no store. The tests unpack one and start the server from its manifest as Claude Desktop
  does, where an override's `env` takes the place of the whole, so a `platform_overrides` gives a
  command alone.
- **`lum mcp --listen [ADDR]` serves Streamable HTTP at `/mcp`** (127.0.0.1:7341 by default),
  each session a `Server::fresh`: on loopback with no token, rmcp's check answering only a
  loopback `Host` (no rebound name, no tunnel); off loopback, with `--writes` (loopback is every
  user of the machine) or with `--require-token` behind a proxy, only `Authorization: Bearer`
  with the device's token (`lum mcp token`, `<profile>/mcp-token`, made `0600` or owner-only on
  Windows by `rpc::write_private`, never synced), read again per request so `--new` turns the old
  one away at once. Any request with an `Origin` is refused. No TLS. Its tests use rmcp's own
  client (`tests/mcp_http.rs`), which needs a rustls provider installed first: reqwest is built
  without one in this tree.
- **`lum hook add` sets a hook up in one line** (`--when`, `--only`, and one of `--notify`, `--post`,
  `--shortcut`, `--do OPERATION --with name=value` or `-- PROGRAM ARGS…`), through the same `Hook::check` as the
  Settings page; `change` keeps what it is not given. The program is what follows `--`, taken as argv, no shell between. `lum` runs none by itself: a
  hook added while neither an app, the daemon nor a `lum rpc` runs is kept, and `lum hook list` says that nothing
  is running them.
