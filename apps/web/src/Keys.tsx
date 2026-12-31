// The keyboard shortcuts: every key the web binds, in one table, which both the bindings and
// the dialog listing them read, so the help cannot miss one.
//
// The commands and their names are the desktop apps' shared table (`lumenna_app::keys`),
// so a command is called what it is called everywhere, and the web has every one of them. A
// browser keeps many of the shared keys for itself, and a page cannot have them: Ctrl+N, Ctrl+W,
// Ctrl+T, Ctrl+1 to 4, Ctrl+Page Up and Down, F5, F6, Ctrl+F, Ctrl+K, Ctrl+B, Ctrl+S. Those
// commands are on Alt+Shift and a letter here, the same letter where it is free, which no
// browser and no screen reader takes (`WEB`). What only the web has is `own`, its words the core's.

import { Button, Dialog, Heading, Modal } from "react-aria-components";
import type { KeyGroup } from "./core";
import { commandTitle, words } from "./words";

/**
 * The key the web uses for each shared command, by the table's id, where it differs from the
 * shared one, the same on every platform. Letters a browser or ChromeOS takes with Alt+Shift are
 * never used: A (inactive dialogs), B (bookmarks bar), I (feedback), L (the shelf's launcher),
 * M (Files), N (notifications), S (the status area), T (the toolbar).
 */
export const WEB: Record<string, string[]> = {
  // Q for quick add, which it opens.
  "new-task": ["Alt+Shift+Q"],
  // C for the calendar a block sits on.
  "new-block": ["Alt+Shift+C"],
  "sync-now": ["Alt+Shift+Y"],
  settings: ["Alt+Shift+E"],
  // The tab is Lumenna's window: closing it is the browser's own key. Nothing else to bind.
  "close-window": ["Ctrl+W"],
  filter: ["Alt+Shift+F"],
  "go-today": ["Alt+Shift+1"],
  "go-tasks": ["Alt+Shift+2"],
  "go-blocks": ["Alt+Shift+3"],
  "go-trash": ["Alt+Shift+4"],
  "go-history": ["Alt+Shift+5"],
  "go-review": ["Alt+Shift+6"],
  "go-report": ["Alt+Shift+7"],
  "go-upcoming": ["Alt+Shift+8"],
  "go-weeks": ["Alt+Shift+9"],
  "go-ahead": ["Alt+Shift+0"],
  "next-pane": ["Alt+Shift+Period"],
  "previous-pane": ["Alt+Shift+Comma"],
  "mark-done": ["Alt+Shift+K"],
  // V, the last letter of "save" left free.
  "save-task": ["Alt+Shift+V"],
  "put-in-block": ["Alt+Shift+W"],
  // P for project.
  "move-to-project": ["Alt+Shift+P"],
  "previous-day": ["Alt+Shift+Page Up"],
  "next-day": ["Alt+Shift+Page Down"],
  "go-to-now": ["Alt+Shift+O"],
  "go-to-day": ["Alt+Shift+G"],
  // R for remaining: T and L are the browser's. Ctrl+Shift+T reopens a closed tab.
  "time-left": ["Alt+Shift+R"],
  // The browser's own, which would print the page: the app has Lumenna's day to print instead.
  print: ["Ctrl+P"],
  // H for how one is today: E is Settings', N the browser's.
  "energy-today": ["Alt+Shift+H"],
  "keyboard-help": ["?"],
};

/**
 * Shared commands a page cannot have at all: Quit would be the browser's, every tab of it, not
 * Lumenna's; and a second window would be a page without the store, which one tab alone has open.
 */
const NOT_ON_THE_WEB = new Set(["quit", "new-window"]);

/** The web's own keys: a group of the table's, or one of its own, and what goes in it. */
function own(): KeyGroup[] {
  const said = words();
  return [
    {
      id: "lists",
      title: "",
      commands: [
        { id: "expand", title: said.expandTheRow, keys: [said.rightArrow] },
        { id: "collapse", title: said.collapseTheRow, keys: [said.leftArrow] },
      ],
    },
    {
      id: "dialogs",
      title: said.inADialog,
      commands: [
        { id: "complete", title: said.offerCompletions, keys: [said.downArrow, "Ctrl+Space"] },
        { id: "close-dialog", title: said.closeTheDialog, keys: [said.escape] },
      ],
    },
  ];
}

/** A Mac's browser takes Command where others take Ctrl, and calls Alt Option. */
export const mac = /Mac|iPhone|iPad/.test(navigator.platform);

function spoken(key: string): string {
  return mac ? key.replace(/\bCtrl\+/g, "Command+").replace(/\bAlt\+/g, "Option+") : key;
}

/**
 * Whether `event` is `key`, written as the table writes it ("Alt+Shift+Page Up"). Letters and
 * digits are matched by the physical key, since Option+Shift+K on a Mac types a symbol.
 */
export function matches(key: string, event: KeyboardEvent): boolean {
  const parts = key.split("+");
  const name = parts.pop() ?? "";
  const want = new Set(parts);
  const ctrl = mac ? event.metaKey : event.ctrlKey;
  if (want.has("Ctrl") !== ctrl || want.has("Alt") !== event.altKey || want.has("Shift") !== event.shiftKey) {
    return false;
  }
  if (/^[A-Z]$/.test(name)) return event.code === `Key${name}`;
  if (/^[0-9]$/.test(name)) return event.code === `Digit${name}`;
  if (name === "Comma" || name === "Period") return event.code === name;
  return event.key === name.replace(/ /g, "");
}

/** Whether `event` happened where text is typed. */
function inText(event: KeyboardEvent): boolean {
  return Boolean((event.target as HTMLElement | null)?.closest("input, textarea, [contenteditable='true']"));
}

/**
 * The shared command `event` is the web's key for, if any. On a Mac, Option+Shift with a letter,
 * a digit, a comma or a full stop types a symbol, so in a text field those are left to type —
 * all but Save Changes, which belongs in a field. Elsewhere Alt+Shift+letter types nothing.
 */
export function commandFor(event: KeyboardEvent): string | undefined {
  for (const [id, keys] of Object.entries(WEB)) {
    if (id === "close-window" || id === "keyboard-help") continue;
    if (!keys.some((key) => matches(key, event))) continue;
    const types = event.altKey && /^(Key|Digit)|^(Comma|Period)$/.test(event.code);
    if (mac && types && id !== "save-task" && inText(event)) return undefined;
    return id;
  }
  return undefined;
}

/**
 * The groups the dialog lists: the shared table's, in its order, each command with the key the
 * web uses for it, and the web's own keys added to the group they belong to, a group of the
 * web's own placed before Help.
 */
export function listed(shared: KeyGroup[]): KeyGroup[] {
  const OWN = own();
  const groups = shared.map((group) => {
    const own = OWN.find((o) => o.id === group.id)?.commands ?? [];
    return {
      ...group,
      commands: [
        ...group.commands
          .filter((s) => !NOT_ON_THE_WEB.has(s.id))
          .map((s) => ({ ...s, keys: WEB[s.id] ?? s.keys })),
        ...own,
      ],
    };
  });
  const help = groups.findIndex((group) => group.id === "help");
  const added = OWN.filter((own) => !shared.some((group) => group.id === own.id));
  groups.splice(help < 0 ? groups.length : help, 0, ...added);
  return groups.filter((group) => group.commands.length > 0);
}

/** Whether a key press is "?" outside a text field or a dialog: the help's own key. */
export function asksForKeys(event: KeyboardEvent): boolean {
  if (event.key !== "?" || event.ctrlKey || event.metaKey || event.altKey) return false;
  const target = event.target as HTMLElement | null;
  return !target?.closest(
    "input, textarea, select, [contenteditable='true'], [role='combobox'], [role='dialog'], [role='alertdialog']",
  );
}

export function KeyboardShortcuts(props: { isOpen: boolean; onClose: () => void }) {
  const groups = listed(words().keyGroups);

  return (
    <Modal isDismissable isOpen={props.isOpen} onOpenChange={(open) => !open && props.onClose()}>
      <Dialog className="react-aria-Dialog wide">
        <Heading slot="title">{commandTitle("keyboard-help")}</Heading>
        {groups.map((group) => (
          <section key={group.id} aria-labelledby={`keys-${group.id}`}>
            <h3 id={`keys-${group.id}`}>{group.title}</h3>
            <table className="keys" aria-labelledby={`keys-${group.id}`}>
              <thead>
                <tr>
                  <th scope="col">{words().key}</th>
                  <th scope="col">{words().command}</th>
                </tr>
              </thead>
              <tbody>
                {group.commands.map((shortcut) => (
                  <tr key={shortcut.id}>
                    <td>{shortcut.keys.map(spoken).join(` ${words().or} `)}</td>
                    <td>{shortcut.title}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        ))}
        <div className="buttons">
          <Button onPress={props.onClose}>{words().close}</Button>
        </div>
      </Dialog>
    </Modal>
  );
}
