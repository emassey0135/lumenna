// The planner: a day as it is lived, as a tree, as the app shows it (crates/app).
//
// The first row is the summary — what a glance at a timeline gives a sighted user. Then
// blocks in time order with their sittings beneath them, free time as rows of its own, and
// now as a position rather than a highlight. Opening the day puts it on now, not midnight. Which
// day is shown, which row is in hand and what is folded are the app's.
//
// What the day offers of its own (its moves, New block, What should I work on?, Undo and Redo)
// is the core's, as buttons above it (ScreenActions.tsx). Each row's actions are the core's, in
// its menu (the Menu key, Shift+F10, a right-click, or Actions). On a sitting, Space runs its
// timer action (start, pause or resume) and Delete unassigns it; on a block, Enter changes it and
// Delete deletes it; on free time, Enter adds a block there; on a cancelled day, Enter restores it.

import { useMemo, useRef, useState } from "react";
import { Button, Collection, Toolbar, Tree, TreeItem, TreeItemContent } from "react-aria-components";
import type { Key } from "react-aria-components";
import type { Screen, ShellEvent, ShownDayItem } from "./core";
import { ActionKind, DayKind } from "./core";
import { actOn, byKind, rowShown } from "./actions";
import { useCommand } from "./commands";
import { RowMenu } from "./RowMenu";
import { useRows } from "./rows";
import { send } from "./session";
import { nest } from "./tree";
import type { Node } from "./tree";
import { EmojiMark } from "./Emoji";
import { SwatchMark } from "./Swatch";
import { brailleOnRow } from "./braille";
import { ScreenActions } from "./ScreenActions";
import { Timeline } from "./Timeline";
import { groupTitle, words } from "./words";

/** Each kind of row's class, for the styles: the kind crosses as a number. */
const KIND_CLASS: Record<DayKind, string> = {
  [DayKind.Summary]: "summary",
  [DayKind.Block]: "block",
  [DayKind.Sitting]: "sitting",
  [DayKind.Free]: "free",
  [DayKind.Now]: "now",
  [DayKind.Cancelled]: "cancelled",
};

export function Day(props: { screen: Screen }) {
  const day = props.screen.day;
  const items = useMemo(() => day?.items ?? [], [day]);
  const tree = useRef<HTMLDivElement>(null);
  const rows = useRows(props.screen.focus, (key) => items.some((item) => item.key === key));
  const [dayMenu, setDayMenu] = useState(false);
  const nodes = useMemo(() => nest(items, (item) => item.key, (item) => item.depth), [items]);
  const expanded = useMemo(() => new Set<Key>(items.filter((i) => i.expanded).map((i) => i.key)), [items]);
  const inHand = items.find((item) => item.key === props.screen.focus);

  const addBlock = () => void send({ tag: "Block", value0: { tag: "New", start: null, minutes: null } });

  /** Sends `event`; what comes back lands focus and is said as every turn is (session.ts). */
  const act = (event: ShellEvent) => void send(event);

  useCommand("new-block", addBlock);

  // Left and Right fold a block: its own Expand or Collapse, run through the app.
  const fold = (open: Set<Key>) => {
    const changed = items.find((item) => item.expanded != null && item.expanded !== open.has(item.key));
    const action = changed && byKind(changed.offered, ActionKind.Expand, ActionKind.Collapse);
    if (action) act(actOn(rowShown(changed.key), action));
  };

  return (
    <>
      <h2>{day?.title ?? props.screen.title}</h2>
      {/* A toolbar is one Tab stop, its buttons a press of the arrows apart (ARIA's toolbar pattern):
          Today's own actions, the core's (the day's moves, New block, Undo), then its menus. */}
      <Toolbar className="buttons" aria-label={groupTitle("day")}>
        <ScreenActions actions={props.screen.screenActions} />
        {/* The day's own actions, wherever focus is: its summary row offers them too. */}
        <RowMenu
          label={words().dayActions}
          actions={day?.offered ?? []}
          onAction={(action) => act(actOn({ tag: "Day" }, action))}
          isOpen={dayMenu}
          onOpenChange={setDayMenu}
        />
        <RowMenu actions={inHand?.offered ?? []} onAction={(action) => inHand && act(actOn(rowShown(inHand.key), action))} isOpen={rows.menu} onOpenChange={rows.setMenu} />
      </Toolbar>
      <div className="beside">
      <div {...rows.around}>
        <Tree
          ref={tree}
          aria-label={words().theDay}
          items={nodes}
          {...rows.tree}
          expandedKeys={expanded}
          onExpandedChange={fold}
        >
          {function item(node: Node<ShownDayItem>) {
            return (
              <TreeItem id={node.id} textValue={node.item.text}>
                <TreeItemContent>
                  {({ hasChildItems }) => (
                    <div className={`row ${KIND_CLASS[node.item.kind]}`} ref={brailleOnRow(node.item.text, node.item.braille)}>
                      {hasChildItems && (
                        <Button slot="chevron" className="chevron">
                          ›
                        </Button>
                      )}
                      <SwatchMark swatch={node.item.block?.swatch} />
                      {/* A sitting's is its task's, a block's its series'. */}
                      <EmojiMark emoji={node.item.sitting ? node.item.sitting.emoji : node.item.block?.emoji} />
                      {node.item.text}
                    </div>
                  )}
                </TreeItemContent>
                <Collection items={node.children}>{item}</Collection>
              </TreeItem>
            );
          }}
        </Tree>
      </div>
        <Timeline drawing={props.screen.drawing} onMenu={rows.openMenu} />
      </div>
    </>
  );
}
