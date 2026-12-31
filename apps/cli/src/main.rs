//! `lum` — Lumenna's command line.
//!
//! The first target, and a permanent one. It is fully accessible by construction, and it
//! forces the core API to be complete before any GUI can paper over gaps in it.
//!
//! # Completeness, for two reasons
//!
//! **It is a first-class interface.** Some people simply prefer text — `edbrowse` exists
//! because that preference is real and long-standing, not because those users' GUIs are
//! broken. Add scripting, and the CLI is a product in its own right.
//!
//! **And it is a test.** If something is only possible in a GUI, that is business logic that
//! leaked out of the core. CLI coverage is the cheapest checkable proxy for core coverage
//! there is — far easier to audit than reading eleven UI implementations looking for logic
//! that should not be there.
//!
//! Treating it only as a test would harm it, though. A test optimises for coverage; a
//! product optimises for use. So: short identifiers, because a UUID is thirty-six characters
//! and worse to dictate than to type; `--json` as a versioned contract rather than a
//! debugging convenience; and `--help` treated as an **accessibility surface**, since it is
//! the primary discovery mechanism for anyone who cannot skim a GUI.

mod assist;
mod complete;
mod durability;
mod error;
mod mcp;
mod network;
mod open;
mod profile;
mod render;
mod service;

use lumenna_host::ActionKind;
use lumenna_records::calendar_accounts::CalendarSignIn;
use lumenna_records::hooks::{Hook, HookAction};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
// The envelope `--json` writes is the one every RPC server writes.
pub(crate) use lumenna_host::rpc::api;
use lumenna_host::{Answer, BlockEdit, Direction, MoveTarget, NewBlock, PairBy, Subject, TaskEdit};

use api::{Outcome, Response};
use error::{CliError, Result};
use profile::Profile;
use render::Format;

/// A task manager and day planner that keeps them in one place.
#[derive(Debug, Parser)]
// What Lumenna is, as every platform says it: the workspace's one source.
#[command(name = "lum", version, about = lumenna_host::words::DESCRIPTION, long_about = None)]
struct Cli {
    /// Use a specific profile directory instead of the default.
    #[arg(long, global = true, value_name = "DIR")]
    profile: Option<PathBuf>,

    /// Print machine-readable JSON instead of lines.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Work with tasks.
    #[command(subcommand)]
    Task(TaskCommand),

    /// Work with projects.
    #[command(subcommand)]
    Project(ProjectCommand),

    /// Work with labels.
    #[command(subcommand)]
    Label(LabelCommand),

    /// Work with a project's sections: the headings its tasks sit under.
    #[command(subcommand)]
    Section(SectionCommand),

    /// Work with saved filters.
    #[command(subcommand)]
    Filter(FilterCommand),

    /// Work with the calendars you follow, whose events are in your days.
    #[command(subcommand)]
    Calendar(CalendarCommand),

    /// Work with templates: a task, a project or a block kept to be made again.
    #[command(subcommand)]
    Template(TemplateCommand),

    /// Work with reminders: a task's or a block's, and what comes up.
    #[command(subcommand)]
    Reminder(ReminderCommand),

    /// Say reminders in this terminal as they come due, until stopped: for a console
    /// without a desktop to show them. Written to the terminal, which speakup and BRLTTY
    /// read; with --speak, through speech-dispatcher as well.
    Notify {
        /// Also say each one with spd-say.
        #[arg(long)]
        speak: bool,
    },

    /// Show a day's blocks and what is assigned to them.
    Plan {
        /// A date phrase. Today if left out.
        date: Vec<String>,
    },

    /// Work with time blocks.
    #[command(subcommand)]
    Block(BlockCommand),

    /// Put a task into a block.
    Assign {
        /// A row number from the last listing, or a task identifier.
        task: String,
        /// The block series to put it in.
        #[arg(long)]
        block: String,
        /// Which day, for a repeating block. Today if left out.
        #[arg(long)]
        date: Option<String>,
        /// How long this sitting is meant to take.
        #[arg(long)]
        minutes: Option<u32>,
    },

    /// Take a task back out of a block.
    Unassign {
        /// The assignment identifier.
        assignment: String,
    },

    /// Skip a sitting not yet started, or plan a skipped one again with `--again`.
    ///
    /// Skipped, it stays on the record, so the task's history says it was put here and left.
    Skip {
        /// The assignment identifier.
        assignment: String,
        /// Plan it again instead.
        #[arg(long)]
        again: bool,
    },

    /// Move a sitting one place up or down among its block's.
    Reorder {
        /// The assignment identifier.
        assignment: String,
        /// Which way: `up` or `down`.
        #[arg(value_parser = ["up", "down"])]
        direction: String,
    },

    /// Set how long a sitting is meant to take, or clear it with `none`.
    ///
    /// The plan, not the record: what was logged stays as it is. `lum stop --minutes` is how
    /// the time actually spent is put right.
    Length {
        /// A row number from `lum plan`, or the assignment identifier.
        assignment: String,
        /// Minutes, or `none`.
        minutes: String,
    },

    /// End the block under way now, on this day alone.
    End {
        /// A row number from `lum plan`, or the block's identifier.
        block: String,
    },
    /// Give the block under way longer, on this day alone.
    Extend {
        /// A row number from `lum plan`, or the block's identifier.
        block: String,
        /// How much longer, such as 30m; as much as the day's own Add Minutes when left out.
        #[arg(long)]
        by: Option<String>,
    },
    /// End the block under way and clear the rest of today: repeating blocks are cancelled
    /// for today, ones that happen once go to the trash. One undo brings it all back.
    EndDay,
    /// Clear the rest of today, leaving the block under way.
    ClearDay,
    /// Work out the rest of today again from now: says what would change, and changes it
    /// only with --apply.
    Replan {
        /// Leave this block where it is (a row number from `lum plan`, or its identifier).
        #[arg(long)]
        keep: Vec<String>,
        /// Skip this block today.
        #[arg(long)]
        skip: Vec<String>,
        /// Take this other option, by its number, before anything else.
        #[arg(long)]
        option: Option<usize>,
        /// Make the changes proposed: all of them, or those numbered, such as 1,3.
        #[arg(long, num_args = 0..=1, default_missing_value = "all")]
        apply: Option<String>,
    },
    /// What to work on now: the block under way's own sittings, then what is suggested.
    /// With --start, starts on one of them.
    Next {
        /// Start on this one, by its number in the list.
        #[arg(long)]
        start: Option<usize>,
    },
    /// Plan a whole day: each work block still to come given its most urgent tasks until
    /// full. Says the plan, and makes it only with --apply.
    PlanDay {
        /// The day, such as tomorrow; today when left out.
        date: Option<String>,
        /// Leave this task out (a row number, or its identifier).
        #[arg(long)]
        leave: Vec<String>,
        /// Make the sittings proposed: all of them, or those numbered, such as 1,3.
        #[arg(long, num_args = 0..=1, default_missing_value = "all")]
        apply: Option<String>,
    },
    /// Carry the rest of everything a block left short, each to the next block that takes it.
    CarryRest {
        /// A row number from `lum plan`, or `<block>@<date>`.
        block: String,
    },
    /// Put the rest of a sitting's planned time in another block.
    Carry {
        /// A row number from `lum plan`, or the assignment identifier.
        assignment: String,
        /// The block to carry it to, `<series>@<date>` or a row number from `lum plan`.
        #[arg(long)]
        to: String,
    },

    /// The timer's one control, as a tile or a watch has it: what runs, or what a press would
    /// start. With `toggle`, presses it: stops the timer running, else starts on what What
    /// Should I Work On? offers first.
    Timer {
        #[command(subcommand)]
        what: Option<TimerCommand>,
    },

    /// Start the timer on an assignment, or resume a paused one.
    Start {
        /// The assignment identifier.
        assignment: String,
    },

    /// Pause the timer: the time so far is kept and the sitting stays in progress, to be
    /// resumed with `lum start` or ended with `lum stop`.
    Pause {
        /// A row number from `lum plan`, or the assignment identifier; the timer running when
        /// left out.
        assignment: Option<String>,
    },

    /// Stop the timer and log the minutes.
    ///
    /// With --minutes, record that figure as the whole of the sitting instead — how time is
    /// logged without a timer, and how a capped figure from a forgotten one is put right.
    Stop {
        /// A row number from `lum plan`, or the assignment identifier; the timer running when
        /// left out.
        assignment: Option<String>,
        /// The sitting's total, replacing whatever was logged.
        #[arg(long)]
        minutes: Option<u32>,
    },

    /// Have something done when something happens in Lumenna, on this device.
    #[command(subcommand)]
    Hook(HookCommand),

    /// Read or change settings.
    #[command(subcommand)]
    Config(ConfigCommand),

    /// Pair this device with another of yours.
    ///
    /// On one network, run it on both devices and they find each other. Otherwise run it with
    /// --wait on one and give the other the code it prints. Both show the same three words:
    /// check they match, and say yes on both.
    Pair {
        /// The code the other device shows.
        code: Option<String>,
        /// Print a code and wait for a device that has it, on this network or another, instead of
        /// looking for one on this network.
        #[arg(long, conflicts_with = "code")]
        wait: bool,
        /// Only make a token, and print it: put on a device nobody is at before it is first started
        /// (`lum daemon run --pair-token-file`) and given to another as its code, it pairs the two with
        /// no words to compare. Whoever has it can do the same, so keep it as you would a password.
        #[arg(long, conflicts_with_all = ["code", "wait", "local_only"])]
        new_token: bool,
        /// Use the local network only: no relay, no lookup service.
        #[arg(long)]
        local_only: bool,
    },

    /// Sync with your other devices now, or say how syncing is going.
    Sync {
        #[command(subcommand)]
        what: Option<SyncCommand>,
        /// Use the local network only: no relay, no lookup service.
        #[arg(long)]
        local_only: bool,
    },

    /// Your paired devices.
    #[command(subcommand)]
    Device(DeviceCommand),

    /// What this device signs in with, to import from.
    #[command(subcommand)]
    Account(AccountCommand),

    /// Run the sync daemon as a service, so this device stays in sync on its own.
    #[command(subcommand)]
    Daemon(DaemonCommand),

    /// The week ahead, today first: each day's blocks, then the tasks due, starting or with
    /// their deadline that day.
    Upcoming,

    /// A week, a month, a quarter or a year at once: a line to a day (a week in a quarter, a month
    /// in a year), each with how many blocks and tasks it holds.
    Weeks {
        /// week, month, quarter or year; without one, what the `period` setting says.
        period: Option<String>,
        /// A day in it, such as "next friday" or 2027-03-01; without one, today.
        #[arg(num_args = 0..)]
        date: Vec<String>,
    },

    /// A day, a week, a month, a quarter or a year for paper: a page of HTML, to print from a
    /// browser, or with --braille a BRF file, to emboss, or with --timeline one of a day or a week
    /// to scale: a line to each half hour, and a bar beside those each block lasts.
    ///
    /// Braille is laid out for the embosser the settings braille-cells and braille-lines say, in
    /// contracted Unified English Braille unless braille-contracted is off.
    Print {
        /// day, week, month, quarter or year.
        #[arg(default_value = "day")]
        what: String,
        /// A day in it, such as "next friday" or 2027-03-01; without one, today.
        #[arg(num_args = 0..)]
        date: Vec<String>,
        /// As braille.
        #[arg(long)]
        braille: bool,
        /// As a braille timeline, of a day or a week.
        #[arg(long)]
        timeline: bool,
        /// Write to this file instead of standard output.
        #[arg(long, short, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Replace the file if it exists.
        #[arg(long)]
        force: bool,
    },

    /// What was done over the last two weeks, newest first.
    History,

    /// What is due for a second look: the projects due for review, then the tasks the planner
    /// asks about, each with its question in short. `lum task show` says a task's in full,
    /// `lum task reconsider` answers it and `lum project reviewed` marks a project reviewed.
    Review,
    /// The time report: what sittings logged over the last four weeks, by week, project and
    /// label, with the estimates of the tasks worked beside it.
    Report,
    /// Looking ahead: how full today and the weeks after it are, what would be late, and when each project and
    /// each task with subtasks would be done with the blocks as they are, and what holds it back. Only told.
    Ahead,

    /// How your energy is today, which planning weighs for today alone: `low` plans less and
    /// leaves what takes the most for another day, `high` plans more, `usual` as usual. With
    /// nothing, says what you said today.
    Energy {
        /// `low`, `usual` or `high`.
        level: Option<String>,
    },

    /// Undo the last change made on this device.
    ///
    /// The history is this device's alone and survives between commands, so `lum undo`
    /// reverses what the last command did — or what the BTSpeak app did. Anything changed
    /// since by something else is kept, and you are told what.
    Undo,

    /// Redo the change most recently undone.
    Redo,

    /// Back up the whole store now, history included.
    ///
    /// A backup holds every task ever created — including the ones you deleted — so that a
    /// store can be rebuilt from it. One is also taken automatically when the last is a day
    /// old; `lum config set backup-every` changes that, and `backup-dir` where they go.
    Backup {
        /// Write it here instead of the configured directory.
        #[arg(long, value_name = "DIR")]
        to: Option<PathBuf>,
    },

    /// Merge a backup into the store.
    ///
    /// Nothing in the store is lost: what the backup has that the store lacks comes in, and
    /// the rest is left alone. A task deleted after the backup was taken stays deleted.
    Restore {
        /// The backup file.
        file: PathBuf,
    },

    /// Write out the current state: no history, nothing from the trash.
    ///
    /// JSON is complete and is what `lum import` reads back. Markdown and org are task lists
    /// for reading; ics is your blocks, for any calendar.
    Export {
        /// json, markdown (md), org, or ics.
        #[arg(long, value_enum, default_value_t)]
        format: durability::ExportFormat,
        /// Write to this file instead of standard output.
        #[arg(long, short, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Replace the file if it exists.
        #[arg(long)]
        force: bool,
    },

    /// Erase everything deleted permanently: the trash, and the history of everything ever
    /// deleted, on every device.
    ///
    /// The store begins its history again without them, every device takes that in as it next
    /// syncs, and each deletes its automatic backups and takes a new one. Nothing can undo it,
    /// and a backup saved anywhere else still holds what was erased.
    EraseDeleted {
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },

    /// Read a file into the store: a JSON export, a backup, or what another task manager exported.
    ///
    /// Which it is is told from what it holds: Todoist's CSV or the ZIP its backups are,
    /// OmniFocus' CSV, TickTick's backup, Google Takeout's tasks, Taskwarrior's `task export`,
    /// a todo.txt, or any other CSV; or a calendar file (.ics), whose events become blocks, one sent
    /// again updating its block. Importing the same file twice adds nothing the second time, and
    /// nothing missing from the file is removed.
    Import {
        /// The file.
        file: PathBuf,
        /// What a column of a CSV is, where its name does not say: 'Client=own' for a field of its
        /// own, 'When=due', 'Colour=leave' to leave it out, '*=leave' for every one left.
        #[arg(long = "column", value_name = "COLUMN=FIELD")]
        columns: Vec<String>,
        /// Read dates such as 3/4/2027 with the day first.
        #[arg(long, conflicts_with = "month_first")]
        day_first: bool,
        /// Read them with the month first.
        #[arg(long)]
        month_first: bool,
    },

    /// Serve the command surface over JSON-RPC on stdin and stdout.
    ///
    /// For clients that cannot link Rust — Emacs, the BTSpeak app. One server per client:
    /// it opens the store as any other process does, and pushes a notification when another
    /// process writes to it. No syncing; that is the daemon's job.
    Rpc,

    /// Serve the store to an AI assistant, over the Model Context Protocol on stdin and stdout.
    ///
    /// Add it to an assistant's MCP servers as the command `lum mcp`. Its tools read tasks, the
    /// day and its blocks, and what to work on, and propose replans; with --writes, they also
    /// add, edit, complete, plan and time tasks, each change one you can undo, and erase
    /// permanently, which nothing undoes, only once you have said yes to it. Records are
    /// named by identifier. A model in the cloud sends whatever it reads here off this device;
    /// a local one keeps it here: choose the assistant with that in mind.
    Mcp {
        #[command(subcommand)]
        command: Option<McpCommand>,
        /// Offer the tools that change the store, as well as those that read it. So does
        /// LUMENNA_MCP_WRITES=true, for a client that can set a variable but not add a flag.
        #[arg(long)]
        writes: bool,
        /// Serve over HTTP instead, at http://ADDR/mcp (127.0.0.1:7341 when no address is
        /// given), for a client that cannot start `lum` itself. Off this machine's loopback, or
        /// with --writes, a client must send `Authorization: Bearer` with the token `lum mcp
        /// token` prints: loopback is every user of this machine. There
        /// is no TLS: off the machine, put Tailscale or a reverse proxy in front.
        #[arg(long, value_name = "ADDR", num_args = 0..=1, default_missing_value = "127.0.0.1:7341")]
        listen: Option<String>,
        /// Ask for the token on loopback too: for a tunnel or reverse proxy in front, which
        /// reaches this from elsewhere through loopback.
        #[arg(long, requires = "listen")]
        require_token: bool,
    },

    /// Run one of the operations an assistant can do, as `lum mcp`, Siri and Gemini run it.
    ///
    /// Give its parameters as name=value (`lum assist complete_task id=0193a`), or all of them
    /// as one JSON object with --args. Records are named by identifier, never by row number.
    /// --list says every operation and what it takes. One that erases permanently runs only
    /// with confirm=true, since nothing can undo it. With --json, both answer as every other
    /// command does.
    Assist {
        /// The operation, such as list_tasks or add_task.
        #[arg(required_unless_present = "list", add = clap_complete::ArgValueCandidates::new(complete::operations))]
        operation: Option<String>,
        /// Its parameters, each as name=value.
        #[arg(value_name = "NAME=VALUE", allow_hyphen_values = true)]
        given: Vec<String>,
        /// Its parameters as one JSON object, or `-` to read that from standard input.
        #[arg(long, value_name = "JSON", conflicts_with = "list")]
        args: Option<String>,
        /// Say every operation, with what it takes, instead of running one.
        #[arg(long, conflicts_with_all = ["operation", "given"])]
        list: bool,
    },

    /// Say what could come next in a quick-add line, a filter, or a project's or label's name,
    /// as typed so far: for a shell or an editor completing one.
    Complete {
        /// What is being typed.
        #[arg(value_enum)]
        kind: complete::Typed,
        /// What has been typed so far, completed at its end.
        #[arg(default_value = "", allow_hyphen_values = true)]
        text: String,
    },

    /// Print a shell completion script, which completes project, label and filter names from
    /// the store as one types.
    Completions {
        /// Which shell.
        shell: clap_complete::Shell,
    },
}

/// What `lum mcp` does besides serving.
#[derive(Subcommand, Debug)]
pub(crate) enum McpCommand {
    /// Print the token an HTTP client sends (`Authorization: Bearer <token>`), making one the
    /// first time. It is this device's, in the profile, and never syncs.
    Token {
        /// Replace it, so a client given the old one is refused.
        #[arg(long)]
        new: bool,
    },
    /// Make a Claude Desktop extension, a file that adds Lumenna to Claude Desktop once opened with it.
    ///
    /// It runs this lum, on your usual profile, and reads alone until you turn on its Allow changes
    /// setting. With --macos and --windows it carries those programs instead, for a computer with
    /// no lum.
    Bundle {
        /// Where to write it.
        #[arg(value_name = "FILE", default_value = lumenna_host::claude_desktop::FILE)]
        file: PathBuf,
        /// The lum for macOS to carry, universal.
        #[arg(long, value_name = "LUM", requires = "windows")]
        macos: Option<PathBuf>,
        /// The lum.exe for Windows to carry, x64.
        #[arg(long, value_name = "LUM", requires = "macos")]
        windows: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant, reason = "parsed once a run from the command line: boxing Edit would buy nothing")]
pub(crate) enum TaskCommand {
    /// Add a task, written the way you would say it.
    ///
    /// Everything is optional except the title: a date phrase, `p1` to `p4`, `#project`,
    /// `@label`, and an estimate like `45m`. What was understood is read back before it is
    /// saved.
    #[command(visible_alias = "a")]
    Add {
        /// The task, in quick-add form.
        text: Vec<String>,
        /// Save it without printing what was understood.
        #[arg(long)]
        quiet: bool,
    },

    /// List tasks, optionally filtered.
    #[command(visible_alias = "ls")]
    List {
        /// A filter query, such as `#work & (p1 | overdue)` or `today & energy: low`.
        query: Vec<String>,
    },

    /// Show everything about one task.
    Show {
        /// A row number from the last listing, or an identifier.
        id: String,
    },

    /// Change a task.
    Edit {
        /// A row number from the last listing, or an identifier.
        id: String,
        /// A new title.
        #[arg(long)]
        title: Option<String>,
        /// A date phrase, or `none` to clear it. A date without a repetition keeps the one
        /// the task has.
        #[arg(long)]
        due: Option<String>,
        /// A repetition, such as `every monday` or `every! 2 weeks`, or `none` to stop it
        /// repeating.
        #[arg(long)]
        repeat: Option<String>,
        /// 1 to 4, where 1 is highest.
        #[arg(long)]
        priority: Option<u8>,
        /// How long it should take, such as `45m`, or `none` to clear it.
        #[arg(long)]
        estimate: Option<String>,
        /// Replacement notes.
        #[arg(long)]
        notes: Option<String>,
        /// Move it to a project by name.
        #[arg(long, add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: Option<String>,
        /// Put it under a section of its project (of the new one, given `--project`) by
        /// name, or `none` to take it out of the one it is under.
        #[arg(long)]
        section: Option<String>,
        /// The labels it should wear, comma-separated, replacing its own. An empty string
        /// takes them all off. New names become labels.
        #[arg(long)]
        labels: Option<String>,
        /// How long one sitting of it is, such as `45m`, for work planned in pieces, or `none`
        /// to plan it whole.
        #[arg(long)]
        sittings: Option<String>,
        /// When it may be begun, such as `monday`: until then it is left out of the listings
        /// and the planner. `someday` keeps it until it is given a date; `none` starts it now.
        #[arg(long)]
        start: Option<String>,
        /// The day it must be done by, such as `friday`, or `none`.
        #[arg(long)]
        deadline: Option<String>,
        /// What it takes of your energy: `low`, `medium`, `high`, or `none` for not rated.
        /// Planning puts demanding work in your best hours and plans less on a low day.
        #[arg(long)]
        energy: Option<String>,
        /// One emoji the apps draw beside its title, or `none`. `lum` shows none.
        #[arg(long)]
        emoji: Option<String>,
        /// A field of your own, such as `--field Client=Acme`; `--field Client=` takes it off.
        /// Given again for another.
        #[arg(long = "field", value_name = "NAME=TEXT")]
        fields: Vec<String>,
    },

    /// Mark a task done.
    #[command(visible_alias = "d")]
    Done {
        /// A row number from the last listing, or an identifier.
        id: String,
    },

    /// Undo the most recent completion of a task.
    Undone {
        /// A row number from the last listing, or an identifier.
        id: String,
    },

    /// Move a task to the trash. Recoverable with `lum task restore`.
    Rm {
        /// A row number from the last listing, or an identifier.
        id: String,
    },

    /// Take a task back out of the trash.
    Restore {
        /// A row number from the last listing, or an identifier.
        id: String,
    },
    /// Hold a task's due time to one place's time zone, or let it float with this device's
    /// (`none`).
    Zone {
        /// A row number from the last listing, or an identifier.
        id: String,
        /// A place's zone, such as `America/New_York` or `Europe/London`, or `none`.
        zone: String,
    },

    /// What has happened to a task, and what makes up its urgency.
    History {
        /// A row number from the last listing, or an identifier.
        id: String,
    },
    /// Answer the planner's question about a task, which `lum task show` and `lum review` say.
    Reconsider {
        /// A row number from the last listing, or an identifier.
        id: String,
        /// keep (asked again later), drop (to the trash), less-often (a repeating task half as
        /// often) or no-date (its due date taken away).
        answer: String,
    },
    /// Delete a task from the trash. Undo can bring it back, and it stays in the history every
    /// device keeps and in backups.
    ///
    /// With --permanently it is erased from that history too, on every device: the store
    /// begins its history again without it, and without the history of everything deleted
    /// before. Nothing can undo that.
    Erase {
        /// A row number from the last listing, or an identifier.
        id: String,
        /// Erase it permanently, from the history every device keeps.
        #[arg(long)]
        permanently: bool,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },

    /// Copy a task with its subtasks, right after it, nothing in the copy done or worked on.
    Duplicate {
        /// A row number from the last listing, or an identifier.
        id: String,
    },

    /// Move a task to another project, parent, or the top level.
    Move {
        /// A row number from the last listing, or an identifier.
        id: String,
        /// Put it under this task.
        #[arg(long, conflicts_with_all = ["project", "top", "section"])]
        parent: Option<String>,
        /// Put it in this project, by name.
        #[arg(long, conflicts_with = "top", add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: Option<String>,
        /// Take it out from under its parent.
        #[arg(long, conflicts_with = "section")]
        top: bool,
        /// Put it under this section of its project, by name or identifier, or Project/Section
        /// for another project's; `none` for no section.
        #[arg(long)]
        section: Option<String>,
    },

    /// Search titles and notes.
    Search {
        /// The text to look for.
        text: Vec<String>,
    },

    /// Say that one task cannot start until another is done.
    #[command(subcommand)]
    Depend(DependCommand),
}

#[derive(Debug, Subcommand)]
pub(crate) enum DependCommand {
    /// Add a dependency.
    Add {
        /// The task that has to wait.
        id: String,
        /// The task it waits for.
        #[arg(long)]
        on: String,
        /// How long after that is done it can start: "5 days", "2 weeks", or 0 for as soon as it is.
        #[arg(long)]
        after: Option<String>,
    },
    /// Remove a dependency.
    Rm {
        /// The task that was waiting.
        id: String,
        /// The task it was waiting for.
        #[arg(long)]
        on: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ProjectCommand {
    /// Add a project.
    Add {
        /// Its name.
        name: String,
        /// Put it under this project.
        #[arg(long, add = clap_complete::ArgValueCompleter::new(complete::projects))]
        parent: Option<String>,
    },
    /// List projects.
    List,
    /// Rename a project.
    Rename {
        /// The project to rename.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// Its new name.
        to: String,
    },
    /// Archive a project, keeping its tasks out of active views — or unarchive one that is.
    Archive {
        /// The project to archive or unarchive.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
    },
    /// Delete a project, asking whether its tasks go to the trash with it or move to the
    /// Inbox, unless --keep-tasks or --yes says.
    Rm {
        /// The project to delete.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// Keep its tasks, moved to the Inbox, instead of trashing them.
        #[arg(long)]
        keep_tasks: bool,
        /// Trash its tasks with it without asking.
        #[arg(long, conflicts_with = "keep_tasks")]
        yes: bool,
    },
    /// Copy a project with its sections, its tasks and the projects inside it.
    Duplicate {
        /// The project to copy.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
    },
    /// Fold one project into another, for two of one name made on two devices.
    ///
    /// Its tasks, sections and subprojects move into the one kept. Of two of one name, the older
    /// keeps its identifier whichever is given, and looks as the one given to keep did.
    Merge {
        /// The project to retire.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        from: String,
        /// The project to keep.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        into: String,
    },
    /// Move a project under another, or to the top level.
    Move {
        /// The project to move.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// Put it under this project.
        #[arg(long, conflicts_with = "top")]
        parent: Option<String>,
        /// Put it at the top level.
        #[arg(long)]
        top: bool,
    },
    /// Move a project one place up or down among its siblings.
    Order {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// up or down.
        direction: Way,
    },
    /// Mark a project reviewed: it leaves `lum review` until its interval comes round.
    Reviewed {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
    },
    /// Set how often a project comes up for review: every week, every 2 weeks, every month, or
    /// never.
    ReviewEvery {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// How often, such as "every 2 weeks", "month" or "never".
        every: String,
    },
    /// Set a project's urgency multiplier, roughly 0.5 to 2.0.
    ///
    /// This is not a second priority. Task priority is how much one item matters; weight is
    /// how much a whole area matters right now.
    Weight {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// The multiplier, or `inherit` to take the parent's again.
        value: String,
    },
    /// Give a project a colour, or `none`. The name always shows too.
    Colour {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// A colour name, such as `red`, or `none`.
        colour: String,
    },
    /// Give a project one emoji the apps draw beside its name, or `none`. `lum` shows none.
    Emoji {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// One emoji, or `none`.
        emoji: String,
    },
    /// Give a project a field of your own, change one or take it off.
    Field {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        name: String,
        /// The field's name and what it says, such as `Client=Acme`; `Client=` takes it off.
        #[arg(required = true, value_name = "NAME=TEXT")]
        fields: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ReminderCommand {
    /// List a task's or block's reminders: its own, or the defaults it takes.
    List {
        /// A row number from the last listing, or a task or block identifier.
        target: String,
    },
    /// Give a task or block a reminder of its own, in place of the defaults.
    Add {
        /// A row number from the last listing, or a task or block identifier.
        target: String,
        /// What it counts from: due (a task), start or end (a block); or a moment of its own,
        /// such as "tomorrow 9am".
        #[arg(long)]
        at: String,
        /// How long before, such as 5m or 1h.
        #[arg(long, conflicts_with = "after")]
        before: Option<String>,
        /// How long after, such as 5m.
        #[arg(long)]
        after: Option<String>,
    },
    /// Change when one of a task's or block's own reminders goes off.
    Edit {
        /// Its identifier, from `lum reminder list`.
        id: String,
        /// When instead: "10m before start", "at due", or a moment such as "tomorrow at 9am".
        when: String,
    },
    /// Remove one of a task's or block's own reminders.
    Rm {
        /// Its identifier, from `lum reminder list`.
        id: String,
    },
    /// Choose which devices one of a task's or block's own reminders fires on.
    Deliver {
        /// Its identifier, from `lum reminder list`.
        id: String,
        /// `all`, `only:<device>` or `except:<device>`, a device by its identifier from
        /// `lum device list`.
        on: String,
    },
    /// What comes up over the next hours.
    Upcoming {
        /// How many hours ahead.
        #[arg(long, default_value_t = 24)]
        hours: u32,
    },
    /// What came due over the last day and has not been dealt with.
    Due,
    /// Dismiss one firing, on every device.
    Dismiss {
        /// Its key, from `lum reminder due` or `lum reminder upcoming`.
        key: String,
        /// The occurrence it names, as an ISO date.
        occurrence: String,
    },
    /// Snooze one firing, on every device.
    Snooze {
        /// Its key, from `lum reminder due`.
        key: String,
        /// The occurrence it names, as an ISO date.
        occurrence: String,
        /// How long, such as 10m.
        #[arg(long)]
        r#for: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum SectionCommand {
    /// Add a section to a project, after its others.
    Add {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: String,
        /// The section's name.
        name: String,
    },
    /// List a project's sections.
    List {
        /// The project.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: String,
    },
    /// Rename a section.
    Rename {
        /// A row number from the last listing of sections, an identifier, a name, or
        /// Project/Section.
        section: String,
        /// Its new name.
        to: String,
    },
    /// Move a section one place up or down among its project's.
    Order {
        /// A row number from the last listing of sections, an identifier, a name, or
        /// Project/Section.
        section: String,
        /// up or down.
        direction: Way,
    },
    /// Delete a section, asking whether its tasks go to the trash with it or stay in the
    /// project, unless --keep-tasks or --yes says.
    Rm {
        /// A row number from the last listing of sections, an identifier, a name, or
        /// Project/Section.
        section: String,
        /// Keep its tasks in the project, under no section, instead of trashing them.
        #[arg(long)]
        keep_tasks: bool,
        /// Trash its tasks with it without asking.
        #[arg(long, conflicts_with = "keep_tasks")]
        yes: bool,
    },
    /// Add a task under a section, from a quick-add line.
    AddTask {
        /// A row number from the last listing of sections, an identifier, a name, or
        /// Project/Section.
        section: String,
        /// The task, as quick add takes it.
        text: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum LabelCommand {
    /// Add a label.
    Add {
        /// Its name, without the leading `@`.
        name: String,
    },
    /// List labels.
    List,
    /// Rename a label. Every task wearing it follows.
    Rename {
        /// The label to rename.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        name: String,
        /// Its new name.
        to: String,
    },
    /// Fold one label into another, for when a typo made a near-duplicate.
    Merge {
        /// The label to retire.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        from: String,
        /// The label to keep.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        into: String,
    },
    /// Move a label one place up or down.
    Order {
        /// The label.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        name: String,
        /// up or down.
        direction: Way,
    },
    /// Give a label a colour, or `none`. The name always shows too.
    Colour {
        /// The label.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        name: String,
        /// A colour name, such as `red`, or `none`.
        colour: String,
    },
    /// Delete a label. Tasks wearing it simply stop showing it.
    Rm {
        /// The label to delete.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::labels))]
        name: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum TemplateCommand {
    /// List templates.
    List,
    /// Save a task with its subtasks, a project with everything in it, or a block, as a template.
    #[command(group = clap::ArgGroup::new("what").required(true))]
    Save {
        /// The task: a row number from the last listing, or a task identifier.
        #[arg(long, group = "what")]
        task: Option<String>,
        /// The project, by name.
        #[arg(long, group = "what", add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: Option<String>,
        /// The block: a row number from the last listing, or a block identifier.
        #[arg(long, group = "what")]
        block: Option<String>,
        /// Of a block, the one day to save, as a block that happens once.
        #[arg(long, conflicts_with_all = ["task", "project"])]
        date: Option<String>,
        /// What to call the template. The task's, project's or block's own name if left out.
        #[arg(long)]
        name: Option<String>,
        /// Replace a template of that name.
        #[arg(long)]
        replace: bool,
    },
    /// Make what a template holds.
    New {
        /// The template's name.
        name: String,
        /// The day the first thing in it is for; the rest keeps its distance from that. Today if
        /// left out.
        #[arg(long)]
        date: Option<String>,
        /// The project to put a task or a project in. Where it was saved from if left out.
        #[arg(long, add = clap_complete::ArgValueCompleter::new(complete::projects))]
        project: Option<String>,
    },
    /// Rename a template.
    Rename {
        /// Its name.
        name: String,
        /// Its new name.
        to: String,
    },
    /// Delete a template. What was made from it stays.
    #[command(alias = "rm")]
    Delete {
        /// Its name.
        name: String,
        /// Do not ask first.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum FilterCommand {
    /// Save a filter query under a name.
    Add {
        /// What to call it.
        name: String,
        /// The query.
        query: Vec<String>,
    },
    /// List saved filters.
    List,
    /// Rename a saved filter or change its query.
    Edit {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::filters))]
        name: String,
        /// A new name.
        #[arg(long)]
        rename: Option<String>,
        /// A new query.
        #[arg(long)]
        query: Option<String>,
    },
    /// Move a saved filter one place up or down.
    Order {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::filters))]
        name: String,
        /// up or down.
        direction: Way,
    },
    /// Give a saved filter a colour, or `none`. The name always shows too.
    Colour {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::filters))]
        name: String,
        /// A colour name, such as `red`, or `none`.
        colour: String,
    },
    /// Delete a saved filter.
    Rm {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::filters))]
        name: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum CalendarCommand {
    /// Follow a calendar by the address it is published at, such as one that ends in .ics.
    Add {
        /// Its address. One that is private is better left out here, where other programs and your
        /// shell's history see it, and typed when it is asked for.
        address: Option<String>,
    },
    /// Sign in to a service that keeps calendars, and follow every one you have there: icloud, google,
    /// outlook, fastmail, nextcloud, or caldav for any other server.
    ///
    /// Google and Outlook are signed in to in your browser, which opens. For the others, asks for what
    /// it needs that is not given here, and always for the password, or reads it from standard input.
    /// What it is given is kept sealed on this device alone.
    SignIn {
        /// The service: icloud, google, outlook, fastmail, nextcloud or caldav.
        service: String,
        /// Where the server is, for nextcloud and caldav.
        #[arg(long)]
        server: Option<String>,
        /// Who signs in.
        #[arg(long)]
        user: Option<String>,
    },
    /// List the calendars you follow.
    List,
    /// List what is coming in one.
    Events {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
    },
    /// Read one again now, rather than within the hour.
    Update {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
    },
    /// Rename one on your devices. The calendar itself keeps its name.
    Rename {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
        /// What to call it.
        to: String,
    },
    /// Give one a colour, which its events are drawn in, or `none`.
    Colour {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
        /// A colour name, such as `red`, or `none`.
        colour: String,
    },
    /// Say which sets one is in, to show the calendars of a set together.
    Sets {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
        /// The sets' names, separated by commas; none to take it out of all.
        #[arg(default_value = "")]
        sets: String,
    },
    /// Leave one's events out of everything, still following it.
    Hide {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
    },
    /// Show one's events again.
    Show {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
    },
    /// Show the calendars of one set and hide the rest, or show them all.
    ShowOnly {
        /// The set. Without it, every calendar is shown.
        set: Option<String>,
    },
    /// Follow one no more: its events go with it, on every device.
    Rm {
        /// Its name.
        #[arg(add = clap_complete::ArgValueCompleter::new(complete::calendars))]
        name: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

/// What a block can be given beyond its time, length, kind and repetition.
#[derive(clap::Args, Debug, Clone, Default)]
pub(crate) struct BlockExtras {
    /// How many days it lasts, at no time of day: 1 for an all-day block. 0 gives one back its
    /// time of day.
    #[arg(long)]
    days: Option<u32>,
    /// How much of each of those days planning gives it, in minutes; 0 for whatever is free.
    #[arg(long)]
    day_minutes: Option<u32>,
    /// Where it is: a room, an address; empty clears it.
    #[arg(long)]
    location: Option<String>,
    /// How long it takes to get there, in minutes, kept free before it; 0 for none.
    #[arg(long)]
    travel: Option<u32>,
    /// The web address that joins it, or a number to call (`tel:+15551234567`); empty clears it.
    #[arg(long)]
    link: Option<String>,
    /// Notes about the block; empty clears them.
    #[arg(long)]
    notes: Option<String>,
    /// Whether tasks can be put in it: yes or no. The kind decides when left out.
    #[arg(long, value_parser = clap::builder::BoolishValueParser::new())]
    takes_tasks: Option<bool>,
    /// Whether it counts toward the hours available for work: yes or no.
    #[arg(long, value_parser = clap::builder::BoolishValueParser::new())]
    counts_capacity: Option<bool>,
    /// Whether it is fixed in time, never moved when the day slips: yes or no.
    #[arg(long, value_parser = clap::builder::BoolishValueParser::new())]
    anchored: Option<bool>,
    /// How short re-flow may make it, in minutes; 0 returns it to the kind's default.
    #[arg(long)]
    min_minutes: Option<u32>,
    /// A filter scoping which tasks are offered for it, such as `#Work` or `energy: high`; empty
    /// clears it.
    #[arg(long)]
    task_filter: Option<String>,
    /// The last day a repeating block happens, or `none` to repeat for good.
    #[arg(long)]
    until: Option<String>,
    /// A colour, by name; empty clears it.
    #[arg(long)]
    colour: Option<String>,
    /// Whether it is your best or worst hours for energy: `best`, `worst`, or `none`.
    #[arg(long)]
    hours: Option<String>,
    /// One emoji the apps draw beside its title; empty or `none` clears it. `lum` shows none.
    #[arg(long)]
    emoji: Option<String>,
    /// A field of your own, such as `--field Client=Acme`; `--field Client=` takes it off. Given
    /// again for another.
    #[arg(long = "field", value_name = "NAME=TEXT")]
    fields: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum BlockCommand {
    /// Add a block.
    Add {
        /// What to call it.
        title: String,
        /// When it starts, such as `9am`.
        #[arg(long, required_unless_present = "days")]
        at: Option<String>,
        /// How many minutes it lasts.
        #[arg(long, required_unless_present = "days")]
        minutes: Option<u32>,
        /// Which day it starts. Today if left out.
        #[arg(long)]
        date: Option<String>,
        /// work, break, or event.
        #[arg(long, default_value = "work")]
        kind: String,
        /// A repetition, such as `every weekday`.
        #[arg(long)]
        repeat: Option<String>,
        #[command(flatten)]
        extras: BlockExtras,
    },
    /// List block series.
    List,
    /// Copy a block: every day of it still to come, or, of a day `lum plan` lists or --date names,
    /// that day alone, once. The copy starts as the original ends.
    Duplicate {
        /// A row number from `lum block list` or `lum plan`, or an identifier.
        id: String,
        /// Copy only the occurrence on this day.
        #[arg(long)]
        date: Option<String>,
    },
    /// Show one block series: when, how long, what kind, and how it repeats.
    Show {
        /// A row number from `lum block list` or `lum plan`, or an identifier.
        id: String,
    },
    /// Change a block: every occurrence with --all, or one day with --date.
    ///
    /// A repeating block always needs one or the other — which occurrences a change means is
    /// never guessed. A block that happens once needs neither.
    Edit {
        /// A row number from `lum block list` or `lum plan`, or an identifier.
        id: String,
        /// A new name.
        #[arg(long)]
        title: Option<String>,
        /// A new start time, such as `9am`.
        #[arg(long)]
        at: Option<String>,
        /// A new length in minutes.
        #[arg(long)]
        minutes: Option<u32>,
        /// work, break, or event.
        #[arg(long)]
        kind: Option<String>,
        /// A new repetition, such as `every weekday`, or `none`. Every occurrence only.
        #[arg(long)]
        repeat: Option<String>,
        /// Change only the occurrence on this day.
        #[arg(long, conflicts_with = "all")]
        date: Option<String>,
        /// Change every occurrence.
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        extras: BlockExtras,
    },
    /// Open the link that joins a block.
    Join {
        /// A row number or identifier.
        id: String,
        /// Print the link rather than opening it.
        #[arg(long)]
        print: bool,
    },
    /// Open where a block is in this computer's maps, or a map in the browser.
    Map {
        /// A row number or identifier.
        id: String,
        /// Print the address rather than opening it.
        #[arg(long)]
        print: bool,
    },
    /// Cancel one day of a repeating block, leaving the rest.
    Cancel {
        /// A row number or identifier.
        id: String,
        /// Which day.
        #[arg(long)]
        date: String,
    },
    /// Put one day of a repeating block back as the series has it.
    Restore {
        /// A row number or identifier.
        id: String,
        /// Which day.
        #[arg(long)]
        date: String,
    },
    /// Make an event a calendar file, to send to somebody else.
    ///
    /// Any calendar adds it, and one sent again after a change updates the event there. Its times are
    /// in your time zone, and how long you take to get there is left out.
    Share {
        /// A row number or identifier.
        id: String,
        /// Only this day of a repeating one, as an event of its own.
        #[arg(long, value_name = "DAY")]
        date: Option<String>,
        /// Send its notes with it.
        #[arg(long)]
        notes: bool,
        /// Write to this file instead of standard output.
        #[arg(long, short, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Replace the file if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Hold a block to one place's time zone, or let it float with this device's (`none`).
    Zone {
        /// A row number or identifier.
        id: String,
        /// A place's zone, such as `America/New_York` or `Europe/London`, or `none`.
        zone: String,
    },
    /// Delete a block series.
    Rm {
        /// Its identifier.
        id: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

/// Which way to move something in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Way {
    /// One place earlier.
    Up,
    /// One place later.
    Down,
}

impl From<Way> for Direction {
    fn from(way: Way) -> Self {
        match way {
            Way::Up => Self::Up,
            Way::Down => Self::Down,
        }
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum DaemonCommand {
    /// Stay running and keep this device in sync.
    ///
    /// Also serves everything `lum rpc` does on a socket in the profile, for Emacs and other
    /// programs of yours. Stop it with Control-C.
    Run {
        /// Use the local network only: no relay, no lookup service.
        #[arg(long)]
        local_only: bool,
        /// On Windows, leave the console it was started in, writing to daemon.log in the
        /// profile instead: what the logon task asks, so closing that window does not stop it.
        #[arg(long, hide = true)]
        detach: bool,
        /// Pair with the token in this file, if this device is paired with none: for one nobody is at.
        /// Make the token with `lum pair --new-token`, and give the same one to another device in place
        /// of a code. It pairs once.
        #[arg(long, value_name = "FILE", env = "LUMENNA_PAIR_TOKEN_FILE")]
        pair_token_file: Option<PathBuf>,
    },
    /// Install `lum daemon run` as a service that starts at login.
    ///
    /// A user service on Linux and on a BTSpeak, a LaunchAgent on macOS, a task at logon on
    /// Windows. It syncs this profile, whatever its environment says.
    Install {
        /// Use the local network only: no relay, no lookup service.
        #[arg(long)]
        local_only: bool,
        /// Pair with the token in this file, if this device is paired with none: for one nobody is at.
        /// Make the token with `lum pair --new-token`, and give the same one to another device in place
        /// of a code. It pairs once.
        #[arg(long, value_name = "FILE")]
        pair_token_file: Option<PathBuf>,
        /// On Linux, start it at boot and keep it running with nobody logged in, for a computer
        /// left on by itself. It turns on lingering for your account, so your other user services
        /// do the same.
        #[arg(long)]
        at_boot: bool,
    },
    /// Stop the service and remove it.
    Uninstall,
    /// Start the installed service.
    Start,
    /// Stop the installed service until the next login, or `lum daemon start`.
    Stop,
    /// Whether the service is installed, and whether it is running.
    Status,
}

#[derive(Debug, Subcommand)]
pub(crate) enum TimerCommand {
    /// Press the timer's control: stop what runs, else start on what is offered first.
    Toggle,
}

#[derive(Debug, Subcommand)]
pub(crate) enum SyncCommand {
    /// How syncing is going, device by device.
    Status,
}

#[derive(Debug, Subcommand)]
pub(crate) enum DeviceCommand {
    /// List your paired devices.
    List,
    /// Rename a device.
    Rename {
        /// The device, by name or the start of its identifier.
        device: String,
        /// Its new name.
        name: String,
    },
    /// Stop syncing with a device.
    ///
    /// It keeps what it already has: this is for a device you replaced, not one that was
    /// stolen.
    Unpair {
        /// The device, by name or the start of its identifier.
        device: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum AccountCommand {
    /// List what this device signs in with.
    List,
    /// Sign in to a service and import its tasks: Todoist.
    ///
    /// Asks for the token its settings give you, or reads it from standard input. It is kept
    /// sealed on this device alone.
    Add {
        /// The service: todoist.
        service: String,
    },
    /// Import what is new from an account.
    Import {
        /// The account: its service, or its whole name where there are two of one service.
        account: String,
    },
    /// Hand an account to another of your devices, as soon as both are awake.
    Share {
        /// The account: its service, or its whole name where there are two of one service.
        account: String,
        /// The device, by name or the start of its identifier.
        device: String,
    },
    /// Remove an account from this device.
    Remove {
        /// The account: its service, or its whole name where there are two of one service.
        account: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum HookCommand {
    /// Add a hook. Give one thing for it to do: --notify, --post, --shortcut, --do, or a program after --.
    ///
    /// Hooks are this device's alone, and run while Lumenna's app, `lum daemon` or `lum rpc` is running,
    /// whichever device a change was made on. What happened is given to a program as JSON on its standard
    /// input and in its environment (LUMENNA_EVENT, LUMENNA_TITLE, LUMENNA_TASK, LUMENNA_BLOCK and more), and
    /// in the text of a notification or an operation as {title}, {task}, {project}, {block}, {block_title}, {date}, {start} and {end}.
    ///
    /// For example: lum hook add --when block-started --only Focus -- /home/kim/bin/quiet on
    Add(Box<HookSays>),
    /// Change a hook: what is given here, the rest as it was.
    #[command(visible_alias = "edit")]
    Change {
        /// Its number in the list, or its identifier.
        hook: String,
        #[command(flatten)]
        says: Box<HookSays>,
    },
    /// List this device's hooks, numbered, with what came of each last.
    List,
    /// Show what came of a hook lately.
    Log {
        /// Its number in the list, or its identifier.
        hook: String,
    },
    /// Do what a hook does now, for something it could have waited for.
    Try {
        /// Its number in the list, or its identifier.
        hook: String,
    },
    /// Turn a hook on again, for what happens from now on.
    On {
        /// Its number in the list, or its identifier.
        hook: String,
    },
    /// Turn a hook off, and keep it.
    Off {
        /// Its number in the list, or its identifier.
        hook: String,
    },
    /// Delete a hook.
    #[command(visible_alias = "delete")]
    Rm {
        /// Its number in the list, or its identifier.
        hook: String,
        /// Skip the confirmation.
        #[arg(long)]
        yes: bool,
    },
}

/// A hook, as it is typed.
#[derive(Debug, clap::Args)]
#[command(group(clap::ArgGroup::new("does").args(["notify", "post", "shortcut", "operation", "program"])))]
pub(crate) struct HookSays {
    /// What it waits for.
    #[arg(long, value_name = "EVENT", value_parser = lumenna_core::hooks::Event::ALL.map(lumenna_core::hooks::Event::as_str))]
    when: Option<String>,
    /// How long before its block, for block-upcoming, such as 10m.
    #[arg(long, value_name = "TIME")]
    ahead: Option<String>,
    /// Only tasks that match this filter, or blocks with these words in their title.
    #[arg(long, value_name = "FILTER")]
    only: Option<String>,
    /// How late one that waits for a time may still be done, such as 5m.
    #[arg(long, value_name = "TIME")]
    late: Option<String>,
    /// Show a notification that says this.
    #[arg(long, value_name = "TEXT")]
    notify: Option<String>,
    /// Post what happened, as JSON, to this address.
    #[arg(long, value_name = "ADDRESS")]
    post: Option<String>,
    /// Run a shortcut, on a Mac.
    #[arg(long, value_name = "NAME")]
    shortcut: Option<String>,
    /// Do one of Lumenna's operations, as `lum assist --list` names them.
    #[arg(long = "do", value_name = "OPERATION")]
    operation: Option<String>,
    /// What to give the operation, such as text='Follow up on {title}'.
    #[arg(long, value_name = "NAME=VALUE", requires = "operation")]
    with: Vec<String>,
    /// Run this program, given these arguments, with no shell.
    #[arg(last = true, value_name = "PROGRAM")]
    program: Vec<String>,
}

impl HookSays {
    /// The hook these make of `was`, or a new one.
    fn hook(&self, was: Option<Hook>) -> Result<Hook> {
        let mins = |text: &Option<String>| text.clone().map(lumenna_host::parse_minutes).transpose();
        let event = match (&self.when, &was) {
            (Some(when), _) => lumenna_core::hooks::Event::read(when).ok_or_else(|| CliError::Message(format!("there is no event called {when}")))?,
            (None, Some(was)) => was.event,
            (None, None) => return Err(CliError::Message("say what it waits for, such as --when task-completed".to_owned())),
        };
        let upcoming = event == lumenna_core::hooks::Event::BlockUpcoming;
        if self.ahead.is_some() && !upcoming {
            return Err(CliError::Message("--ahead is for block-upcoming".to_owned()));
        }
        let action = if let Some(text) = &self.notify {
            HookAction::Notify { text: text.clone() }
        } else if let Some(address) = &self.post {
            HookAction::Web { address: address.clone() }
        } else if let Some(name) = &self.shortcut {
            HookAction::Shortcut { name: name.clone() }
        } else if let Some(id) = &self.operation {
            let read = |one: &String| {
                let (name, text) = one.split_once('=').ok_or_else(|| CliError::Message(format!("'{one}' is not a name and a value, such as text=Report")))?;
                Ok(lumenna_records::automation::AutomationGiven { name: name.trim().to_owned(), text: text.to_owned() })
            };
            HookAction::Operation { id: id.clone(), given: self.with.iter().map(read).collect::<Result<_>>()? }
        } else if !self.program.is_empty() {
            HookAction::Program { line: self.program.clone() }
        } else if let Some(was) = &was {
            was.action.clone()
        } else {
            return Err(CliError::Message("give one thing for it to do: --notify, --post, --shortcut, --do, or a program after --".to_owned()));
        };
        // A filter is no words of a title, nor the other way round.
        let same = was.as_ref().filter(|was| was.event.kind() == event.kind());
        Ok(Hook {
            id: was.as_ref().map(|was| was.id.clone()).unwrap_or_default(),
            event,
            ahead_mins: mins(&self.ahead)?.or(was.as_ref().map(|was| was.ahead_mins).filter(|mins| upcoming && *mins > 0)).unwrap_or(if upcoming { 10 } else { 0 }),
            only: self.only.clone().or(same.map(|was| was.only.clone())).unwrap_or_default(),
            action,
            late_mins: mins(&self.late)?.or(was.as_ref().map(|was| was.late_mins)).unwrap_or(lumenna_records::hooks::LATE_MINS),
            on: true,
        })
    }
}

/// The hook `named` by its number in the list or its identifier.
fn hook_named(profile: &Profile, named: &str) -> Result<lumenna_records::hooks::HookView> {
    let mut hooks = profile.hooks()?.hooks;
    let at = match named.parse::<usize>() {
        Ok(number) => number.checked_sub(1).filter(|at| *at < hooks.len()),
        Err(_) => {
            let named = named.to_lowercase();
            let mut found = hooks.iter().enumerate().filter(|(_, hook)| !named.is_empty() && hook.hook.id.starts_with(&named)).map(|(at, _)| at);
            let first = found.next();
            if found.next().is_some() {
                return Err(CliError::Message(format!("'{named}' begins the identifiers of several hooks; `lum hook list` numbers them")));
            }
            first
        }
    };
    at.map(|at| hooks.swap_remove(at)).ok_or_else(|| CliError::Message(format!("there is no hook {named} on this device; `lum hook list` numbers them")))
}

#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Print a setting, or all of them.
    Get {
        /// Which setting.
        key: Option<String>,
    },
    /// Change a setting.
    Set {
        /// Which setting.
        key: String,
        /// Its new value.
        value: String,
    },
}
fn main() -> ExitCode {
    // Completing for the shell (`COMPLETE=bash lum ...`) answers and exits before anything else.
    clap_complete::CompleteEnv::with_factory(<Cli as clap::CommandFactory>::command).bin("lum").complete();
    let cli = Cli::parse();
    let format = Format::from_flag(cli.json);
    match run(&cli, format) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            anstream::eprintln!("lum: {error}");
            // A script reading --json gets the failure as JSON too, on standard output where
            // it reads every answer, not only a sentence on the terminal's error stream.
            if format == Format::Json {
                println!("{}", serde_json::json!({
                    "version": api::VERSION,
                    "error": { "reason": error.to_string(), "kind": error.kind() },
                }));
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli, format: Format) -> Result<()> {
    if let Command::Completions { shell } = &cli.command {
        // The dynamic registration, which asks `lum` itself as one types, so projects, labels and
        // filters come from the store; a shell without one gets the static script.
        let name = shell.to_string();
        match clap_complete::env::Shells::builtins().completer(&name) {
            Some(completer) => completer
                .write_registration("COMPLETE", "lum", "lum", "lum", &mut std::io::stdout())
                .map_err(|e| CliError::Message(e.to_string()))?,
            None => {
                let mut command = <Cli as clap::CommandFactory>::command();
                clap_complete::generate(*shell, &mut command, "lum", &mut std::io::stdout());
            }
        }
        return Ok(());
    }

    if let Command::Pair { new_token: true, .. } = &cli.command {
        println!("{}", lumenna_host::pairing_token()?);
        return Ok(());
    }

    // It reads no store, so it opens none.
    if let Command::Mcp { command: Some(McpCommand::Bundle { file, macos, windows }), .. } = &cli.command {
        return mcp::bundle(file, macos.as_deref().zip(windows.as_deref()));
    }

    let profile = Profile::open(cli.profile.as_deref())?;
    if matches!(cli.command, Command::Rpc) {
        return network::serve_rpc(&profile);
    }
    if let Command::Mcp { command, writes, listen, require_token } = &cli.command {
        return match command {
            Some(McpCommand::Token { new }) => {
                println!("{}", mcp::token(&profile, *new)?);
                Ok(())
            }
            Some(McpCommand::Bundle { .. }) => unreachable!("made above, with no store"),
            None => {
                let listen = listen.clone().map(|address| mcp::Listen { address, require_token: *require_token });
                mcp::serve(&profile, *writes || mcp::writes_allowed(), listen)
            }
        };
    }
    if let Command::Daemon(DaemonCommand::Run { local_only, detach, pair_token_file }) = &cli.command {
        if *detach {
            network::detach(&profile);
        }
        durability::back_up_if_due(&profile);
        return network::daemon(&profile, *local_only, pair_token_file.as_deref());
    }

    // Every client backs up opportunistically, because a schedule only exists where
    // something stays running.
    if !matches!(cli.command, Command::Backup { .. }) {
        durability::back_up_if_due(&profile);
    }

    let mut response = dispatch(&profile, &cli.command)?;
    // Row numbers count against whatever was listed last, so the listing is recorded from
    // the response rather than by each command that produces one — one place that can be
    // wrong instead of six.
    if let Some((kinds, listing)) = listing_of(&response.outcome)
        && let Err(error) = profile.remember(&kinds, &listing)
    {
        response = response.note(format!("the row numbers of this listing could not be kept ({error}), so name what is in it by identifier"));
    }
    let clock = if format == Format::Text { clock(&profile) } else { render::Clock::default() };
    render::emit(&response, format, clock);
    Ok(())
}

/// This device's `clock` setting, read after the command so `lum config set clock` takes
/// effect at once. A store that cannot answer prints the 24-hour clock rather than nothing.
fn clock(profile: &Profile) -> render::Clock {
    profile
        .settings(Some("clock".to_owned()))
        .ok()
        .and_then(|list| list.settings.into_iter().next())
        .map_or_else(render::Clock::default, |setting| {
            lumenna_app::speech::Spoken(lumenna_app::speech::English { twelve_hour: setting.value == "12-hour" })
        })
}

/// Runs one command and returns what it produced.
///
/// The one place a command becomes a [`Response`], so `lum rpc` reaches every operation the
/// command line does by building the same [`Command`]. Each arm resolves row numbers —
/// the terminal's own affordance — and calls the surface, which does the rest.
pub(crate) fn dispatch(profile: &Profile, command: &Command) -> Result<Response> {
    Ok(match command {
        Command::Completions { .. } | Command::Rpc | Command::Mcp { .. } | Command::Daemon(DaemonCommand::Run { .. }) => {
            unreachable!("handled before dispatch")
        }
        Command::Task(command) => return task(profile, command),
        Command::Project(command) => return project(profile, command),
        Command::Section(command) => {
            let section = |input: &str| profile.row(input, "section");
            Response::new(match command {
                SectionCommand::Add { project, name } => profile.add_section(project, name)?,
                SectionCommand::List { project } => return Ok(Response::new(profile.list_sections(project)?)),
                SectionCommand::Rename { section: input, to } => profile.rename_section(&section(input)?, to)?,
                SectionCommand::Order { section: input, direction } => {
                    profile.reorder_section(&section(input)?, (*direction).into())?
                }
                SectionCommand::Rm { section: input, keep_tasks, yes } => {
                    let input = section(input)?;
                    // The core's own question, whose answers are what becomes of the tasks.
                    let keep = if *keep_tasks {
                        true
                    } else if *yes {
                        false
                    } else {
                        match chosen(&profile.actions_of(Subject::Section, &input)?, ActionKind::Delete)? {
                            Choice::Answer(answer) => answer == "keep",
                            Choice::Cancelled => return Ok(Response::unchanged("nothing was deleted")),
                            Choice::NotAsked => false,
                        }
                    };
                    profile.delete_section(&input, keep)?
                }
                SectionCommand::AddTask { section: input, text } => {
                    profile.add_task_in_section(&section(input)?, &text.join(" "))?
                }
            })
        }
        Command::Label(command) => Response::new(match command {
            LabelCommand::Add { name } => profile.add_label(name)?,
            LabelCommand::List => return Ok(Response::new(profile.list_labels()?)),
            LabelCommand::Rename { name, to } => profile.rename_label(name, to)?,
            LabelCommand::Merge { from, into } => profile.merge_labels(from, into)?,
            LabelCommand::Order { name, direction } => {
                profile.reorder_label(name, (*direction).into())?
            }
            LabelCommand::Colour { name, colour } => profile.recolour_label(name, colour_given(colour))?,
            LabelCommand::Rm { name, yes } => {
                let asked = profile.actions_of(Subject::Label, name)?;
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was deleted"));
                }
                profile.delete_label(asked_about(&asked, ActionKind::Delete, name))?
            }
        }),
        Command::Calendar(command) => match command {
            CalendarCommand::Add { address } => {
                let action = lumenna_records::calendars::add();
                let text = address.clone().map_or_else(|| typed_for(&action.question, false), Ok)?;
                Response::new(profile.act_online_now(action, Answer::Text { text })?)
            }
            CalendarCommand::SignIn { service, server, user } => {
                let mut signing = CalendarSignIn { server: server.clone(), user: user.clone(), ..CalendarSignIn::to(service)? };
                while let Some(question) = signing.question() {
                    // Whoever types this command says yes to it by that.
                    if matches!(question, lumenna_host::Question::Confirm { .. }) {
                        signing = signing.agreed();
                        eprintln!("{}.", signing.asking());
                        continue;
                    }
                    let text = typed_for(&question, signing.asks_a_secret())?;
                    signing = signing.answered(&text)?;
                }
                Response::new(profile.sign_in_calendars_now(signing, Some(&crate::open::browse))?)
            }
            CalendarCommand::List => Response::new(profile.list_calendars()?),
            CalendarCommand::Events { name } => Response::new(profile.list_calendar(name)?),
            CalendarCommand::Update { name } => Response::new(profile.update_calendar_now(name)?),
            CalendarCommand::Rename { name, to } => Response::new(profile.rename_calendar(name, to)?),
            CalendarCommand::Colour { name, colour } => Response::new(profile.recolour_calendar(name, colour_given(colour))?),
            CalendarCommand::Sets { name, sets } => Response::new(profile.put_calendar_in_sets(name, sets)?),
            CalendarCommand::Hide { name } => Response::new(profile.hide_calendar(name, true)?),
            CalendarCommand::Show { name } => Response::new(profile.hide_calendar(name, false)?),
            CalendarCommand::ShowOnly { set } => Response::new(profile.show_calendars(set.as_deref())?),
            CalendarCommand::Rm { name, yes } => {
                let asked = profile.actions_of(Subject::Calendar, name)?;
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was removed"));
                }
                Response::new(profile.remove_calendar(asked_about(&asked, ActionKind::Delete, name))?)
            }
        },
        Command::Filter(command) => match command {
            FilterCommand::Add { name, query } => {
                Response::new(profile.add_filter(name, &query.join(" "))?)
            }
            FilterCommand::List => Response::new(profile.list_filters()?),
            FilterCommand::Edit { name, rename, query } => {
                Response::new(profile.edit_filter(name, rename.clone(), query.clone())?)
            }
            FilterCommand::Order { name, direction } => {
                Response::new(profile.reorder_filter(name, (*direction).into())?)
            }
            FilterCommand::Colour { name, colour } => Response::new(profile.recolour_filter(name, colour_given(colour))?),
            FilterCommand::Rm { name, yes } => {
                let asked = profile.actions_of(Subject::Filter, name)?;
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was deleted"));
                }
                Response::new(profile.delete_filter(asked_about(&asked, ActionKind::Delete, name))?)
            }
        },
        Command::Template(command) => Response::new(match command {
            TemplateCommand::List => return Ok(Response::new(profile.list_templates()?)),
            TemplateCommand::Save { task, project, block, date, name, replace } => {
                let (subject, target) = match (task, project, block) {
                    (Some(task), ..) => (Subject::Task, profile.row(task, "task")?),
                    (None, Some(project), _) => (Subject::Project, project.clone()),
                    (None, None, block) => (Subject::Series, profile.row(block.as_deref().unwrap_or_default(), "block")?),
                };
                profile.save_template(subject, &target, date.clone(), name.as_deref(), *replace)?
            }
            TemplateCommand::New { name, date, project } => profile.new_from_template(name, date.as_deref(), project.as_deref())?,
            TemplateCommand::Rename { name, to } => profile.rename_template(name, to)?,
            TemplateCommand::Delete { name, yes } => {
                let asked = profile.actions_of(Subject::Template, name)?;
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was deleted"));
                }
                profile.delete_template(asked_about(&asked, ActionKind::Delete, name))?
            }
        }),
        Command::Plan { date } => {
            let date = date.join(" ");
            Response::new(profile.plan(Some(date).filter(|d| !d.trim().is_empty()))?)
        }
        Command::Block(command) => match command {
            BlockCommand::Add { title, at, minutes, date, kind, repeat, extras } => {
                Response::new(profile.add_block(NewBlock {
                    title: title.clone(),
                    at: at.clone().unwrap_or_default(),
                    minutes: minutes.unwrap_or_default(),
                    days: extras.days,
                    day_minutes: extras.day_minutes,
                    location: extras.location.clone(),
                    travel_minutes: extras.travel,
                    link: extras.link.clone(),
                    date: date.clone(),
                    kind: kind.clone(),
                    repeat: repeat.clone(),
                    notes: extras.notes.clone(),
                    accepts_tasks: extras.takes_tasks,
                    counts_capacity: extras.counts_capacity,
                    anchored: extras.anchored,
                    min_minutes: extras.min_minutes,
                    task_filter: extras.task_filter.clone(),
                    until: extras.until.clone(),
                    colour: extras.colour.clone(),
                    hours: extras.hours.clone(),
                    emoji: extras.emoji.clone(),
                    fields: given(&extras.fields),
                })?)
            }
            BlockCommand::List => Response::new(profile.list_blocks()?),
            BlockCommand::Show { id } => Response::new(profile.show_block(&profile.row(id, "block")?)?),
            BlockCommand::Edit { id, title, at, minutes, kind, repeat, date, all, extras } => {
                let id = profile.row(id, "block")?;
                let scope = profile.block_scope(&id, date.clone(), *all, "--date <day>, or --all")?;
                let edit = BlockEdit {
                    title: title.clone(),
                    at: at.clone(),
                    minutes: *minutes,
                    days: extras.days,
                    day_minutes: extras.day_minutes,
                    location: extras.location.clone(),
                    travel_minutes: extras.travel,
                    link: extras.link.clone(),
                    kind: kind.clone(),
                    repeat: repeat.clone(),
                    notes: extras.notes.clone(),
                    notes_from: None,
                    accepts_tasks: extras.takes_tasks,
                    counts_capacity: extras.counts_capacity,
                    anchored: extras.anchored,
                    min_minutes: extras.min_minutes,
                    task_filter: extras.task_filter.clone(),
                    until: extras.until.clone(),
                    colour: extras.colour.clone(),
                    hours: extras.hours.clone(),
                    emoji: extras.emoji.clone(),
                    fields: given(&extras.fields),
                };
                Response::new(profile.edit_block(&id, edit, scope)?)
            }
            BlockCommand::Join { id, print } => open::block(profile, id, ActionKind::Join, *print)?,
            BlockCommand::Map { id, print } => open::block(profile, id, ActionKind::OpenPlace, *print)?,
            BlockCommand::Cancel { id, date } => {
                Response::new(profile.cancel_occurrence(&profile.row(id, "block")?, date)?)
            }
            BlockCommand::Restore { id, date } => {
                Response::new(profile.restore_occurrence(&profile.row(id, "block")?, date)?)
            }
            BlockCommand::Share { id, date, notes, output, force } => {
                // A row is a day of the block, and the whole of it is meant unless a day is named.
                let row = profile.row(id, "block")?;
                let block = row.split('@').next().unwrap_or(&row);
                let target = date.as_ref().map_or_else(|| block.to_owned(), |date| format!("{block}@{date}"));
                let path = output.as_ref().map(|path| path.display().to_string());
                Response::new(durability::replacing(profile.share_block(&target, *notes, path, *force))?)
            }
            BlockCommand::Duplicate { id, date } => {
                Response::new(profile.duplicate_block(&profile.row(id, "block")?, date.clone())?)
            }
            BlockCommand::Zone { id, zone } => Response::new(profile.set_block_zone(&profile.row(id, "block")?, Some(zone.clone()))?),
            BlockCommand::Rm { id, yes } => {
                let id = profile.row(id, "block")?;
                // Found as deleting it finds it, so what is asked about is what is deleted.
                let asked = profile.actions_of(Subject::Series, &id)?;
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was deleted"));
                }
                Response::new(profile.delete_block(&id)?)
            }
        },
        Command::Assign { task, block, date, minutes } => Response::new(profile.assign(
            &profile.row(task, "task")?,
            &profile.row(block, "block")?,
            date.clone(),
            *minutes,
        )?),
        Command::Unassign { assignment } => {
            Response::new(profile.unassign(&profile.row(assignment, "assignment")?)?)
        }
        Command::Skip { assignment, again } => {
            Response::new(profile.skip_sitting(&profile.row(assignment, "assignment")?, !*again)?)
        }
        Command::Reorder { assignment, direction } => {
            let direction = if direction == "up" { lumenna_host::Direction::Up } else { lumenna_host::Direction::Down };
            Response::new(profile.reorder_sitting(&profile.row(assignment, "assignment")?, direction)?)
        }
        Command::Length { assignment, minutes } => {
            let minutes = if minutes.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(minutes.trim().parse::<u32>().map_err(|_| {
                    CliError::Message(format!("'{minutes}' is not a number of minutes, or none"))
                })?)
            };
            Response::new(profile.plan_minutes(&profile.row(assignment, "assignment")?, minutes)?)
        }
        Command::End { block } => Response::new(profile.end_block_now(&profile.row(block, "block")?)?),
        Command::Extend { block, by } => {
            let minutes = match by {
                Some(by) => lumenna_host::parse_minutes(by.clone())?,
                None => lumenna_host::day::EXTEND_MINS,
            };
            Response::new(profile.extend_block(&profile.row(block, "block")?, minutes)?)
        }
        Command::EndDay => Response::new(profile.end_day(true)?),
        Command::ClearDay => Response::new(profile.end_day(false)?),
        Command::Next { start } => {
            let offered = profile.what_should_i_work_on(None)?;
            match start {
                None => Response::new(offered),
                Some(n) => {
                    let choice = offered.choices.get(n.wrapping_sub(1)).ok_or_else(|| {
                        CliError::Message(format!("there is no {n}: {}", offered.announcement))
                    })?;
                    Response::new(profile.start_on(&choice.id, None)?)
                }
            }
        }
        Command::PlanDay { date, leave, apply } => {
            let exclude = leave.iter().map(|row| profile.row(row, "task")).collect::<std::result::Result<Vec<_>, _>>()?;
            let pins = lumenna_host::DayPins { exclude, declined: Vec::new() };
            let proposal = profile.propose_day_plan(date.clone(), time_style(profile), pins, None)?;
            match apply.as_deref() {
                None => Response::new(proposal),
                Some(numbers) => {
                    let accepted = numbered(numbers, proposal.sittings.clone())?;
                    Response::new(profile.apply_day_plan(proposal, accepted, None)?)
                }
            }
        }
        Command::Replan { keep, skip, option, apply } => {
            let series = |rows: &[String]| -> Result<Vec<String>> {
                rows.iter().map(|row| Ok(profile.row(row, "block")?.split('@').next().unwrap_or_default().to_owned())).collect()
            };
            let pins = lumenna_host::ReplanPins { keep: series(keep)?, skip: series(skip)?, ..Default::default() };
            let mut proposal = profile.replan(time_style(profile), pins, None)?;
            if let Some(n) = option {
                let taken = proposal.alternatives.get(n.wrapping_sub(1)).ok_or_else(|| {
                    CliError::Message(format!("there is no option {n}: {} offered", proposal.alternatives.len()))
                })?;
                proposal = profile.replan(time_style(profile), taken.pins.clone(), None)?;
            }
            match apply.as_deref() {
                None => Response::new(proposal),
                Some(numbers) => {
                    let accepted = numbered(numbers, proposal.changes.clone())?;
                    Response::new(profile.apply_replan(proposal, accepted, None)?)
                }
            }
        }
        Command::CarryRest { block } => Response::new(profile.carry_rest_forward(&profile.row(block, "block")?)?),
        Command::Carry { assignment, to } => {
            Response::new(profile.carry_forward(&profile.row(assignment, "assignment")?, &profile.row(to, "block")?)?)
        }
        Command::Timer { what: None } => Response::new(profile.timer_now(None)?),
        Command::Timer { what: Some(TimerCommand::Toggle) } => Response::new(profile.toggle_timer(None)?),
        Command::Start { assignment } => {
            Response::new(profile.start_timer(&profile.row(assignment, "assignment")?)?)
        }
        Command::Pause { assignment } => {
            let sitting = assignment.as_deref().map(|a| profile.row(a, "assignment")).transpose()?;
            Response::new(profile.pause_timer(&profile.sitting_or_running(sitting)?)?)
        }
        Command::Stop { assignment, minutes } => {
            let sitting = assignment.as_deref().map(|a| profile.row(a, "assignment")).transpose()?;
            let timer = profile.stop_timer(&profile.sitting_or_running(sitting)?, *minutes)?;
            let capped = timer.changed && timer.capped;
            let id = timer.assignment.clone();
            let response = Response::new(timer);
            if capped {
                response.note(format!("`lum stop {id} --minutes <n>` records the real figure"))
            } else {
                response
            }
        }
        Command::Config(ConfigCommand::Get { key }) => Response::new(profile.settings(key.clone())?),
        Command::Config(ConfigCommand::Set { key, value }) => {
            Response::new(profile.set_setting(key, value)?)
        }
        Command::Pair { code, wait, local_only, new_token: _ } => {
            let by = match code {
                Some(code) => PairBy::Join(code.clone()),
                None if *wait => PairBy::Wait,
                None => PairBy::Find,
            };
            return network::pair(profile, by, *local_only);
        }
        Command::Sync { what: None, local_only } => return network::sync_once(profile, *local_only),
        Command::Sync { what: Some(SyncCommand::Status), .. } => return network::status(profile),
        Command::Daemon(DaemonCommand::Install { local_only, pair_token_file, at_boot }) => {
            return service::install(profile, *local_only, pair_token_file.as_deref(), *at_boot);
        }
        Command::Daemon(DaemonCommand::Uninstall) => return service::uninstall(profile),
        Command::Daemon(DaemonCommand::Start) => return service::start_or_stop(profile, true),
        Command::Daemon(DaemonCommand::Stop) => return service::start_or_stop(profile, false),
        Command::Daemon(DaemonCommand::Status) => return service::status(profile),
        Command::Account(command) => match command {
            AccountCommand::List => Response::new(profile.account_list()?),
            AccountCommand::Add { service } => {
                let action = profile.importing_from(service)?;
                let text = typed_for(&action.question, true)?;
                Response::new(profile.act_online_now(action, Answer::Text { text })?)
            }
            AccountCommand::Import { account } => Response::new(profile.act_online_now(profile.importing_again(account)?, Answer::Yes)?),
            AccountCommand::Share { account, device } => Response::new(profile.hand_over_account(&profile.find_account(account)?.id, device)?),
            AccountCommand::Remove { account, yes } => {
                let account = profile.find_account(account)?;
                let list = profile.account_list()?;
                let asked: Vec<_> = list.accounts.into_iter().filter(|view| view.id == account.id).flat_map(|view| view.actions).collect();
                if !confirmed(&asked, ActionKind::Delete, *yes, false)? {
                    return Ok(Response::unchanged("nothing was removed"));
                }
                Response::new(profile.take_away_account(&account.id)?)
            }
        },
        Command::Hook(command) => {
            profile.run_hooks_with(std::sync::Arc::new(lumenna_host::hooks::Computer));
            match command {
                HookCommand::Add(says) => Response::new(profile.save_hook(says.hook(None)?)?),
                HookCommand::Change { hook, says } => {
                    let was = hook_named(profile, hook)?.hook;
                    Response::new(profile.save_hook(says.hook(Some(was))?)?)
                }
                HookCommand::List => {
                    let mut list = profile.hooks()?;
                    // Nothing has the right to: nothing runs them.
                    if list.hooks.iter().any(|hook| hook.hook.on) && profile.take_hooks()?.is_some() {
                        list.notices.push(lumenna_records::hooks::NOT_RUNNING.to_owned());
                    }
                    Response::new(list)
                }
                HookCommand::Log { hook } => {
                    let line = |run: lumenna_records::hooks::HookRun| format!("{}, {}: {}", run.at, if run.done { "done" } else { "not done" }, run.said);
                    let runs: Vec<String> = hook_named(profile, hook)?.runs.into_iter().map(line).collect();
                    Response::unchanged(if runs.is_empty() { "nothing has set it off yet".to_owned() } else { runs.join("\n") })
                }
                HookCommand::Try { hook } => Response::new(profile.try_hook(&hook_named(profile, hook)?.hook.id)?),
                HookCommand::On { hook } => Response::new(profile.turn_hook(&hook_named(profile, hook)?.hook.id, true)?),
                HookCommand::Off { hook } => Response::new(profile.turn_hook(&hook_named(profile, hook)?.hook.id, false)?),
                HookCommand::Rm { hook, yes } => {
                    let hook = hook_named(profile, hook)?;
                    if !confirmed(&hook.actions, ActionKind::Delete, *yes, false)? {
                        return Ok(Response::unchanged("nothing was deleted"));
                    }
                    Response::new(profile.delete_hook(&hook.hook.id)?)
                }
            }
        }
        Command::Device(DeviceCommand::List) => return network::list_devices(profile),
        Command::Device(DeviceCommand::Rename { device, name }) => {
            return network::rename_device(profile, device, name);
        }
        Command::Device(DeviceCommand::Unpair { device, yes }) => {
            let asked = profile.actions_of(Subject::Device, device)?;
            if !confirmed(&asked, ActionKind::Unpair, *yes, false)? {
                return Ok(Response::unchanged("nothing was unpaired"));
            }
            return network::unpair_device(profile, device);
        }
        Command::Reminder(command) => match command {
            ReminderCommand::List { target } => Response::new(profile.reminders_of(profile.row_of_any(target, &["task", "block"])?)?),
            ReminderCommand::Add { target, at, before, after } => {
                let offset = match (before, after) {
                    (Some(span), _) => -i32::try_from(lumenna_host::parse_minutes(span.clone())?).unwrap_or(i32::MAX),
                    (_, Some(span)) => i32::try_from(lumenna_host::parse_minutes(span.clone())?).unwrap_or(i32::MAX),
                    (None, None) => 0,
                };
                let target = profile.row_of_any(target, &["task", "block"])?;
                // Not what it counts from: a moment of its own, read as the apps read it.
                if !matches!(at.trim(), "due" | "start" | "end") && offset == 0 {
                    Response::new(profile.add_reminder_saying(target, at.clone())?)
                } else {
                    Response::new(profile.add_reminder(target, at.clone(), offset)?)
                }
            }
            ReminderCommand::Edit { id, when } => Response::new(profile.change_reminder(id.clone(), Some(when), None)?),
            ReminderCommand::Rm { id } => Response::new(profile.remove_reminder(id.clone())?),
            ReminderCommand::Deliver { id, on } => Response::new(profile.deliver_reminder(id.clone(), on.clone())?),
            ReminderCommand::Upcoming { hours } => {
                let until = jiff::Timestamp::now()
                    .checked_add(jiff::SignedDuration::from_hours(i64::from(*hours)))
                    .unwrap_or_else(|_| jiff::Timestamp::now());
                Response::new(profile.upcoming_reminders(until.to_string())?)
            }
            ReminderCommand::Due => {
                let since = jiff::Timestamp::now()
                    .checked_sub(jiff::SignedDuration::from_hours(lumenna_app::due::LOOK_BACK_HOURS))
                    .unwrap_or_else(|_| jiff::Timestamp::now());
                Response::new(profile.reminders_due(since.to_string(), None)?)
            }
            ReminderCommand::Dismiss { key, occurrence } => Response::new(profile.dismiss_reminder(key.clone(), occurrence.clone())?),
            ReminderCommand::Snooze { key, occurrence, r#for } => {
                let minutes = r#for.as_ref().map(|span| lumenna_host::parse_minutes(span.clone())).transpose()?;
                Response::new(profile.snooze_reminder(key.clone(), occurrence.clone(), minutes)?)
            }
        },
        Command::Notify { speak } => return notify(profile, *speak),
        Command::Upcoming => Response::new(profile.upcoming()?),
        Command::Weeks { period, date } => Response::new(profile.period(period.clone(), (!date.is_empty()).then(|| date.join(" ")))?),
        Command::Print { what, date, braille, timeline, output, force } => {
            use lumenna_records::paper::Kind;
            // What is made of it is the options' to say.
            let (period, _) = lumenna_records::paper::chosen(what)
                .filter(|(_, kind)| *kind == Kind::Page)
                .ok_or_else(|| CliError::Message(format!("'{what}' is not a day, week, month, quarter or year")))?;
            let kind = if *timeline { Kind::Timeline } else if *braille { Kind::Braille } else { Kind::Page };
            if !kind.is_of(period) {
                return Err(CliError::Message("a timeline is of a day or a week".to_owned()));
            }
            let (now, (snapshot, _)) = (jiff::ZonedDateTime::now(), profile.snapshot()?);
            let day = (!date.is_empty()).then(|| date.join(" "));
            let day = lumenna_records::resolve::date(day.as_deref(), &now, snapshot.settings.week_start)?;
            let made = lumenna_print::file(&snapshot, period, day, &now, time_style(profile), kind);
            let output = output.as_ref().map(|file| file.display().to_string());
            let on_paper = kind == Kind::Page;
            let notices = if on_paper { Vec::new() } else { made.details }.into_iter().chain(made.notices).collect();
            Response::new(durability::replacing(profile.exported(if on_paper { "html" } else { "brf" }, made.text, notices, output, *force))?)
        }
        Command::History => Response::new(profile.history()?),
        Command::Review => Response::new(profile.review()?),
        Command::Report => Response::new(profile.report()?),
        Command::Ahead => Response::new(profile.look_ahead()?),
        Command::Energy { level: None } => Response::unchanged(profile.energy_today()?.announcement),
        Command::Energy { level: Some(level) } => Response::new(profile.check_in_energy(level, None)?),
        Command::Undo => Response::new(profile.undo()?),
        Command::Redo => Response::new(profile.redo()?),
        Command::Backup { to } => {
            Response::new(profile.backup(to.as_ref().map(|p| p.display().to_string()))?)
        }
        Command::Restore { file } => Response::new(profile.restore(&file.display().to_string())?),
        Command::Export { format, output, force } => {
            return durability::export(profile, (*format).into(), output.as_deref(), *force);
        }
        Command::Import { file, columns, day_first, month_first } => {
            let mut answers = columns.clone();
            answers.extend(day_first.then(|| "day-first".to_owned()));
            answers.extend(month_first.then(|| "month-first".to_owned()));
            match profile.import(&file.display().to_string(), &answers)? {
                lumenna_host::Imported::Asks { question } => return Err(durability::unsaid(&question)),
                imported => Response::new(imported),
            }
        }
        Command::EraseDeleted { yes } => {
            let actions = lumenna_host::actions::store_actions();
            if !confirmed(&actions, ActionKind::EraseEverythingDeleted, *yes, true)? {
                return Ok(Response::unchanged("nothing was erased"));
            }
            Response::new(profile.erase_everything_deleted()?)
        }
        Command::Assist { list: true, .. } => assist::list(),
        Command::Assist { operation, given, args, .. } => {
            return assist::run(profile, operation.as_deref().unwrap_or_default(), given, args.as_deref());
        }
        Command::Complete { kind, text } => Response::new(profile.complete_typed((*kind).into(), text)?),
    })
}

/// Task commands, gathered under `lum task` the way blocks are under `lum block`.
fn task(profile: &Profile, command: &TaskCommand) -> Result<Response> {
    let id = |input: &str| profile.row(input, "task");
    Ok(match command {
        TaskCommand::Add { text, quiet } => {
            let response = Response::new(profile.add_task(&text.join(" "))?);
            if *quiet { response.quietly() } else { response }
        }
        TaskCommand::List { query } => Response::new(profile.list_tasks(&query.join(" "))?),
        TaskCommand::Show { id: input } => Response::new(profile.show_task(&id(input)?)?),
        TaskCommand::Edit { id: input, title, due, repeat, priority, estimate, notes, project, section, labels, sittings, start, deadline, energy, emoji, fields } => {
            Response::new(profile.edit_task(&id(input)?, TaskEdit {
                title: title.clone(),
                due: due.clone(),
                repeat: repeat.clone(),
                priority: *priority,
                estimate: estimate.clone(),
                notes: notes.clone(),
                notes_from: None,
                project: project.clone(),
                section: section.clone(),
                labels: labels.as_ref().map(|l| {
                    l.split(',').map(str::trim).filter(|n| !n.is_empty()).map(ToOwned::to_owned).collect()
                }),
                sittings: sittings.clone(),
                start: start.clone(),
                deadline: deadline.clone(),
                energy: energy.clone(),
                emoji: emoji.clone(),
                fields: given(fields),
            })?)
        }
        TaskCommand::Done { id: input } => Response::new(profile.complete_task(&id(input)?)?),
        TaskCommand::Undone { id: input } => Response::new(profile.uncomplete_task(&id(input)?)?),
        TaskCommand::Rm { id: input } => {
            let mut change = profile.trash_task(&id(input)?)?;
            change.announcement.push_str(" (recover it with `lum task restore`)");
            Response::new(change)
        }
        TaskCommand::History { id: input } => Response::new(profile.task_history(&id(input)?)?),
        TaskCommand::Reconsider { id: input, answer } => Response::new(profile.reconsider(&id(input)?, answer)?),
        TaskCommand::Restore { id: input } => Response::new(profile.restore_task(&id(input)?)?),
        TaskCommand::Duplicate { id: input } => Response::new(profile.duplicate_task(&id(input)?)?),
        TaskCommand::Zone { id: input, zone } => Response::new(profile.set_task_zone(&id(input)?, Some(zone.clone()))?),
        TaskCommand::Erase { id: input, permanently: false, yes } => {
            let id = id(input)?;
            let actions = profile.show_task(&id)?.task.actions;
            if !confirmed(&actions, ActionKind::DeleteForGood, *yes, true)? {
                return Ok(Response::unchanged("nothing was deleted"));
            }
            Response::new(profile.erase_task(&id)?)
        }
        TaskCommand::Erase { id: input, permanently: true, yes } => {
            let id = id(input)?;
            let actions = profile.show_task(&id)?.task.actions;
            if !confirmed(&actions, ActionKind::ErasePermanently, *yes, true)? {
                return Ok(Response::unchanged("nothing was erased"));
            }
            Response::new(profile.erase_task_permanently(&id)?)
        }
        TaskCommand::Move { id: input, parent, project, top, section } => {
            if let Some(section) = section {
                let section = Some(section.as_str()).filter(|s| !s.eq_ignore_ascii_case("none"));
                return Ok(Response::new(profile.move_task_into(&id(input)?, project.as_deref(), section)?));
            }
            let to = match (parent, project, top) {
                (Some(parent), _, _) => MoveTarget::Parent { id: id(parent)? },
                (_, Some(project), _) => MoveTarget::Project { name: project.clone() },
                (_, _, true) => MoveTarget::Top,
                _ => {
                    return Err(CliError::Message(
                        "say where: --parent, --project, --section, or --top".to_owned(),
                    ));
                }
            };
            Response::new(profile.move_task(&id(input)?, to)?)
        }
        TaskCommand::Search { text } => Response::new(profile.search_tasks(&text.join(" "))?),
        TaskCommand::Depend(DependCommand::Add { id: input, on, after }) => {
            Response::new(match after {
                Some(after) => profile.wait_after(&id(input)?, &id(on)?, after)?,
                None => profile.add_dependency(&id(input)?, &id(on)?)?,
            })
        }
        TaskCommand::Depend(DependCommand::Rm { id: input, on }) => {
            Response::new(profile.remove_dependency(&id(input)?, &id(on)?)?)
        }
    })
}

fn project(profile: &Profile, command: &ProjectCommand) -> Result<Response> {
    Ok(Response::new(match command {
        ProjectCommand::Add { name, parent } => profile.add_project(name, parent.clone())?,
        ProjectCommand::List => return Ok(Response::new(profile.list_projects()?)),
        ProjectCommand::Rename { name, to } => profile.rename_project(name, to)?,
        ProjectCommand::Archive { name } => profile.archive_project(name)?,
        ProjectCommand::Move { name, parent, top } => {
            if parent.is_none() && !top {
                return Err(CliError::Message("say where: --parent <project>, or --top".to_owned()));
            }
            profile.move_project(name, parent.clone())?
        }
        ProjectCommand::Duplicate { name } => profile.duplicate_project(name)?,
        ProjectCommand::Merge { from, into } => profile.merge_projects(from, into)?,
        ProjectCommand::Order { name, direction } => {
            profile.reorder_project(name, (*direction).into())?
        }
        ProjectCommand::Rm { name, keep_tasks, yes } => {
            // The core's own question, whose answers are what becomes of the tasks.
            let asked = profile.actions_of(Subject::Project, name)?;
            let keep = if *keep_tasks {
                true
            } else if *yes {
                false
            } else {
                match chosen(&asked, ActionKind::Delete)? {
                    Choice::Answer(answer) => answer == "keep",
                    Choice::Cancelled => return Ok(Response::unchanged("nothing was deleted")),
                    // A script, or a project that asks nothing (the Inbox, refused below): as
                    // before the question, its tasks go with it.
                    Choice::NotAsked => false,
                }
            };
            profile.delete_project(asked_about(&asked, ActionKind::Delete, name), keep)?
        }
        ProjectCommand::Reviewed { name } => profile.mark_reviewed(name)?,
        ProjectCommand::ReviewEvery { name, every } => profile.review_every(name, every)?,
        ProjectCommand::Weight { name, value } => {
            profile.weigh_project(name, lumenna_host::parse_weight(value.clone())?)?
        }
        ProjectCommand::Colour { name, colour } => profile.recolour_project(name, colour_given(colour))?,
        ProjectCommand::Emoji { name, emoji } => profile.set_project_emoji(name, emoji)?,
        ProjectCommand::Field { name, fields } => profile.edit_project(name, None, None, None, Some(fields))?,
    }))
}

/// The fields given, if any were.
fn given(fields: &[String]) -> Option<Vec<String>> {
    (!fields.is_empty()).then(|| fields.to_vec())
}

/// A listing's rows, as `(kind, identifier)`.
type Listed = Vec<(String, String)>;

/// What a response puts in the last listing, if anything: the kinds it lists, even with no
/// row of one, and its rows.
///
/// Only listings do: a mutation must not overwrite the numbering the user is working
/// against, or `lum task done 1` twice in a row would mean two different tasks.
fn listing_of(outcome: &Outcome) -> Option<(Vec<String>, Listed)> {
    match outcome {
        Outcome::Rows(rows) => {
            let mut kinds = vec![rows.noun.clone()];
            kinds.extend(rows.rows.iter().map(|row| row.role.clone()));
            kinds.dedup();
            Some((kinds, rows.rows.iter().map(|row| (row.role.clone(), row.id.clone())).collect()))
        }
        // Blocks and assignments are numbered within their own kinds but listed together,
        // which is what lets `lum start 1` work straight after `lum plan`.
        Outcome::Plan(plan) => Some((
            vec!["block".to_owned(), "assignment".to_owned()],
            plan.blocks
                .iter()
                .flat_map(|block| {
                    std::iter::once(("block".to_owned(), block.id.clone())).chain(
                        block.assignments.iter().map(|a| ("assignment".to_owned(), a.id.clone())),
                    )
                })
                .collect(),
        )),
        Outcome::Change(_)
        | Outcome::Task(_)
        | Outcome::Block(_)
        | Outcome::Filters(_)
        | Outcome::Calendars(_)
        | Outcome::Templates(_)
        | Outcome::Settings(_)
        | Outcome::Timer(_)
        | Outcome::Choices(_)
        | Outcome::Hooks(_)
        | Outcome::History(_)
        | Outcome::Replan(_)
        | Outcome::DayPlan(_)
        | Outcome::Replanned(_)
        | Outcome::DayPlanned(_)
        | Outcome::DueReminders(_)
        | Outcome::Reminders(_)
        | Outcome::Server(_)
        | Outcome::Backup(_)
        | Outcome::Restore(_)
        | Outcome::Export(_)
        | Outcome::Shared(_)
        | Outcome::Import(_)
        | Outcome::Paired(_)
        | Outcome::Synced(_)
        | Outcome::SyncStatus(_)
        | Outcome::Devices(_)
        | Outcome::Accounts(_)
        | Outcome::Operations(_)
        | Outcome::Completions(_) => None,
    }
}

/// A colour named on the command line: `none` clears it.
fn colour_given(colour: &str) -> Option<String> {
    Some(colour.to_owned()).filter(|c| !c.eq_ignore_ascii_case("none"))
}

/// Asks the question the core puts before the action of `kind` among `actions`, the actions
/// of the record it acts on as the surface found it, when it asks one: the same words every
/// client asks. `--yes` answers it; without a terminal to ask at, a `strict` one is refused
/// and any other goes ahead, as a script expects.
fn confirmed(actions: &[lumenna_host::Action], kind: ActionKind, yes: bool, strict: bool) -> Result<bool> {
    use std::io::IsTerminal;
    let question = actions.iter().find(|a| a.kind == kind).map(|a| a.question.clone());
    let Some(lumenna_host::Question::Confirm { title, message, .. }) = question else { return Ok(true) };
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        if strict {
            // The whole question, so a script's author learns what --yes agrees to.
            return Err(lumenna_host::LumennaError::new(format!("{title} {message} Nothing here can ask, so pass --yes")).into());
        }
        return Ok(true);
    }
    anstream::eprint!("{title} {message} Type yes to confirm: ");
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    Ok(answer.trim() == "yes")
}

/// What answers `action`, which asks for something secret: typed at the terminal without showing, or
/// the first line of standard input. Never an argument, which other programs can read.
fn typed_for(question: &lumenna_host::Question, secret: bool) -> Result<String> {
    use std::io::IsTerminal;
    let lumenna_host::Question::Text { label, hint, .. } = question else { return Ok(String::new()) };
    if std::io::stdin().is_terminal() {
        if secret {
            return Ok(rpassword::prompt_password(format!("{hint} {label}: "))?);
        }
        eprint!("{hint} {label}: ");
    }
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

/// What the action of `kind` among `actions` acts on, for doing what was just agreed to: the
/// record asked about, by its identifier, whatever has been given its name while the question was
/// open. `named` where no such action was found, for the operation to refuse.
fn asked_about<'a>(actions: &'a [lumenna_host::Action], kind: ActionKind, named: &'a str) -> &'a str {
    actions.iter().find(|a| a.kind == kind).map_or(named, |a| a.target.as_str())
}

/// What a choice of answers came to.
enum Choice {
    /// The answer's identifier, as the core gave it.
    Answer(String),
    /// The person gave none of them.
    Cancelled,
    /// Nothing asked: no such question, or no terminal to ask at.
    NotAsked,
}

/// Asks the choice of answers the core puts before the action of `kind` among `actions`, at
/// the terminal: each answer offered by its identifier, which is what is typed.
fn chosen(actions: &[lumenna_host::Action], kind: ActionKind) -> Result<Choice> {
    use std::io::IsTerminal;
    let question = actions.iter().find(|a| a.kind == kind).map(|a| a.question.clone());
    let Some(lumenna_host::Question::Choose { title, message, answers }) = question else { return Ok(Choice::NotAsked) };
    if !std::io::stdin().is_terminal() {
        return Ok(Choice::NotAsked);
    }
    let offered: Vec<String> = answers.iter().map(|a| format!("{} ({})", a.id, a.title)).collect();
    anstream::eprint!("{title} {message} Type {}: ", offered.join(" or "));
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let answer = answer.trim();
    Ok(answers
        .iter()
        .find(|a| a.id.eq_ignore_ascii_case(answer))
        .map_or(Choice::Cancelled, |a| Choice::Answer(a.id.clone())))
}

/// The clock a proposal is said in: this device's `clock` setting.
fn time_style(profile: &Profile) -> lumenna_host::TimeStyle {
    if clock(profile).0.twelve_hour { lumenna_host::TimeStyle::TwelveHour } else { lumenna_host::TimeStyle::TwentyFourHour }
}

/// The items of a proposal `--apply` names: `all`, or numbers as printed, such as 1,3.
fn numbered<T: Clone>(numbers: &str, items: Vec<T>) -> Result<Vec<T>> {
    if numbers == "all" {
        return Ok(items);
    }
    numbers
        .split(',')
        .map(|number| {
            let n: usize = number
                .trim()
                .parse()
                .map_err(|_| CliError::Message(format!("'{number}' is not the number of a change")))?;
            items.get(n.wrapping_sub(1)).cloned().ok_or_else(|| {
                CliError::Message(format!("there is no change {n}: {} proposed", items.len()))
            })
        })
        .collect()
}

/// `lum notify`: says each reminder as it comes due, until stopped. Only one process on a
/// device gives them; while another does (a desktop app), this waits its turn.
fn notify(profile: &Profile, speak: bool) -> Result<Response> {
    use std::io::Write;
    let mut said_waiting = false;
    let lock = loop {
        if let Some(lock) = profile.take_reminders()? {
            break lock;
        }
        if !said_waiting {
            println!("Another app on this device gives reminders; waiting for it to stop.");
            said_waiting = true;
        }
        std::thread::sleep(std::time::Duration::from_secs(5));
    };
    // Once, here, rather than an identifier read out after every reminder.
    println!("Saying reminders as they come due. `lum reminder due` lists them with what dismissing or snoozing one takes. Ctrl+C stops.");
    // It stays running, so it keeps taking the automatic backup.
    durability::back_up_hourly(profile.shared());
    let say = |text: &str| {
        // The bell first, so a speakup or braille user knows a reminder arrived.
        print!("\u{7}");
        println!("{text}");
        let _ = std::io::stdout().flush();
        if speak {
            let _ = std::process::Command::new("spd-say").arg("--wait").arg(text).status();
        }
    };
    loop {
        let given = profile.deliver_reminders(lock.clone(), None)?;
        if !given.missed_summary.is_empty() {
            say(&given.missed_summary);
        }
        for notification in &given.due {
            say(&notification.text);
        }
        std::thread::sleep(std::time::Duration::from_secs(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_asked_about_is_deleted_though_another_has_taken_its_name_since() {
        let directory = tempfile::tempdir().unwrap();
        let lumenna = lumenna_host::Lumenna::open_at(directory.path()).unwrap();
        lumenna.add_label("errands").unwrap();
        let asked = lumenna.actions_of(Subject::Label, "errands").unwrap();
        // What another device's sync may do while the question is open.
        lumenna.rename_label("errands", "shopping").unwrap();
        lumenna.add_label("errands").unwrap();
        lumenna.delete_label(asked_about(&asked, ActionKind::Delete, "errands")).unwrap();
        let left: Vec<_> = lumenna.list_labels().unwrap().rows.into_iter().map(|r| r.title).collect();
        assert_eq!(left, ["errands"]);
    }
}
