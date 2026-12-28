// Tasks, with the filter above them, as the app shows them (crates/app).
//
// A React Aria tree, so a subtask's level and every row's position are the tree's to say. What
// is listed, what is folded and which row is in hand are the app's: the tree draws the screen
// and sends back what the person did. Each row's actions are the core's, in its menu (the Menu
// key, Shift+F10, a right-click, or Actions). Space runs Mark Done, Mark Not Done or Restore,
// whichever the row has; Delete what removes it; Enter what the core's `open` runs there (a
// task's details, a trashed task restored). What the list offers of its own (New task, the
// filter, Undo, Redo) is the core's, as buttons above it (ScreenActions.tsx). After a change focus
// goes where the app puts it — the same task if it is still listed, else whatever now holds its
// place — and only then is the change said, as every turn is (session.ts).

import { useEffect, useMemo, useRef, useState } from "react";
import { Button, Collection, Tree, TreeItem, TreeItemContent } from "react-aria-components";
import type { Key } from "react-aria-components";
import type { Screen, ShellEvent, ShortAction, ShownItem } from "./core";
import { ActionKind, Syntax } from "./core";
import { CompletingField } from "./Completing";
import { actOn, byKind, keyPressed, rowShown, shortActions } from "./actions";
import { useCommand } from "./commands";
import { RowMenu } from "./RowMenu";
import { useRows } from "./rows";
import { say } from "./say";
import { send, settled, shown } from "./session";
import { nest } from "./tree";
import type { Node } from "./tree";
import { EmojiMark } from "./Emoji";
import { SwatchMark } from "./Swatch";
import { brailleOnRow } from "./braille";
import { ScreenActions } from "./ScreenActions";
import { words } from "./words";

export function TaskList(props: { screen: Screen }) {
  const { screen } = props;
  const list = screen.list;
  // The filter field is there wherever the core offers the place's filter among its own actions.
  const filterable = (screen.screenActions ?? []).some((action) => action.id === "filter");
  const items = useMemo(() => list?.items ?? [], [list]);
  const [filter, setFilter] = useState(screen.query);
  const tree = useRef<HTMLDivElement>(null);
  const filterField = useRef<HTMLInputElement>(null);
  const rows = useRows(screen.focus, (id) => items.some((item) => item.row.id === id));

  // A new place starts from its own query. Compared by what the place is: every turn brings a
  // new object, and resetting on each put the field back to the app's answer for earlier typing,
  // losing a key typed since ("@ca" came out "@a").
  const placeIs = JSON.stringify(screen.place ?? null);
  useEffect(() => setFilter(screen.query), [placeIs]);

  const nodes = useMemo(() => nest(items, (item) => item.row.id, (item) => item.row.depth), [items]);
  const expanded = useMemo(() => new Set<Key>(items.filter((item) => item.row.expanded).map((item) => item.row.id)), [items]);
  const inHand = items.find((item) => item.row.id === screen.focus);

  /** Sends `event`; what comes back lands focus and is said as every turn is (session.ts). */
  const act = (event: ShellEvent) => void send(event);

  // Filter Tasks: the filter, all of it selected so typing replaces it, where the place has one.
  useCommand("filter", () => {
    if (!filterable || !filterField.current) return false;
    filterField.current.focus();
    filterField.current.select();
  });

  // The Task menu's commands, on the task in hand here, before the details' copy of them: what
  // each runs, or why it runs nothing, is the core's.
  const onSelected = (id: string) => () => {
    if (!inHand) return false;
    act(keyPressed(id));
  };
  useCommand("mark-done", onSelected("mark-done"), 1);
  useCommand("put-in-block", onSelected("put-in-block"), 1);
  useCommand("move-to-project", onSelected("move-to-project"), 1);

  // Left and Right fold a row: the row's own Expand or Collapse, run through the app.
  const fold = (keys: Set<Key>) => {
    const changed = items.find((item) => item.row.expanded != null && item.row.expanded !== keys.has(item.row.id));
    const action = changed && byKind(shortActions(list, changed), ActionKind.Expand, ActionKind.Collapse);
    if (action) act(actOn(rowShown(changed.row.id), action));
  };

  return (
    <>
      <h2>{screen.title}</h2>
      <div className="buttons">
        <ScreenActions actions={screen.screenActions} />
        <RowMenu
          actions={shortActions(list, inHand)}
          onAction={(action: ShortAction) => inHand && act(actOn(rowShown(inHand.row.id), action))}
          isOpen={rows.menu}
          onOpenChange={rows.setMenu}
        />
      </div>
      {filterable && (
        <CompletingField
          label={words().quickAdd.filter}
          value={filter}
          syntax={Syntax.Filter}
          inputRef={filterField}
          placeholder={words().quickAdd.filterHint}
          onChange={(text) => {
            setFilter(text);
            void send({ tag: "Filter", value0: text });
          }}
          onEnter={async () => {
            // Finishing the filter says what it found, then goes to it: what the line as typed
            // found, which may still be on its way.
            await settled();
            const found = shown()?.list;
            if (!found) return;
            say(found.refusal ?? found.readback);
            tree.current?.querySelector<HTMLElement>('[role="row"]')?.focus();
          }}
        />
      )}
      {/* An empty list says so once, in its own words below; a filter's problem always shows. */}
      <p className="quiet" id="readback">
        {list?.refusal ?? (items.length > 0 ? list?.readback : "")}
      </p>
      <div {...rows.around}>
        <Tree
          ref={tree}
          aria-label={screen.title}
          aria-describedby="readback"
          items={nodes}
          {...rows.tree}
          expandedKeys={expanded}
          onExpandedChange={fold}
          renderEmptyState={() => <p className="quiet">{list?.empty}</p>}
        >
          {function item(node: Node<ShownItem>) {
            const done = byKind(shortActions(list, node.item), ActionKind.MarkDone, ActionKind.MarkNotDone);
            return (
              <TreeItem id={node.id} textValue={node.item.text}>
                <TreeItemContent>
                  {({ hasChildItems }) => (
                    <div className="row" ref={brailleOnRow(node.item.text, node.item.braille)}>
                      {hasChildItems && (
                        <Button slot="chevron" className="chevron">
                          ›
                        </Button>
                      )}
                      {/* For a pointer: Mark Done (or not done) at a click, as a sighted user looks
                          for it. Hidden from screen readers and out of the tab order, where Space and
                          the row's menu already do it and the row says its state; its own pointer
                          events stop here, so the row behind it is neither selected nor opened. */}
                      {done && (
                        <span
                          className="done-box"
                          aria-hidden="true"
                          data-checked={done.kind === ActionKind.MarkNotDone || undefined}
                          title={done.sentence ?? done.title}
                          onPointerDown={(event) => event.stopPropagation()}
                          onPointerUp={(event) => event.stopPropagation()}
                          onClick={(event) => {
                            event.stopPropagation();
                            act(actOn(rowShown(node.id), done));
                          }}
                        />
                      )}
                      <SwatchMark swatch={node.item.row.swatch} />
                      <EmojiMark emoji={node.item.row.emoji} />
                      {/* A row heading those beneath it (a section, a day of Upcoming, a heading of
                          the time report) is a heading where the core says so (`item.heading`):
                          inside the row's cell, since a treegrid's row must stay a row, so the
                          screen reader's heading keys find it and the tree keeps its keys. Below
                          the screen's own h2, a level deeper for each level of the tree. */}
                      {node.item.heading ? (
                        <span role="heading" aria-level={3 + node.item.row.depth}>
                          {node.item.text}
                        </span>
                      ) : (
                        node.item.text
                      )}
                    </div>
                  )}
                </TreeItemContent>
                <Collection items={node.children}>{item}</Collection>
              </TreeItem>
            );
          }}
        </Tree>
      </div>
    </>
  );
}
