// Every block series, as the app lists them: its actions are the core's, in its menu; Enter
// changes one, Delete deletes it, asking first. What the list offers of its own (New block, Undo,
// Redo) is the core's, as buttons above it (ScreenActions.tsx).

import { useMemo, useRef } from "react";
import { Tree, TreeItem, TreeItemContent } from "react-aria-components";
import type { Screen, ShellEvent } from "./core";
import { actOn, rowShown, shortActions } from "./actions";
import { useCommand } from "./commands";
import { RowMenu } from "./RowMenu";
import { useRows } from "./rows";
import { send } from "./session";
import { EmojiMark } from "./Emoji";
import { SwatchMark } from "./Swatch";
import { brailleOnRow } from "./braille";
import { ScreenActions } from "./ScreenActions";

export function Blocks(props: { screen: Screen }) {
  const list = props.screen.list;
  const items = useMemo(() => list?.items ?? [], [list]);
  const tree = useRef<HTMLDivElement>(null);
  const rows = useRows(props.screen.focus, (id) => items.some((item) => item.row.id === id));
  const inHand = items.find((item) => item.row.id === props.screen.focus);

  const add = () => void send({ tag: "Block", value0: { tag: "New", start: null, minutes: null } });
  useCommand("new-block", add);

  /** Sends `event`; what comes back lands focus and is said as every turn is (session.ts). */
  const act = (event: ShellEvent) => void send(event);

  return (
    <>
      <h2>{props.screen.title}</h2>
      <p className="quiet" id="blocks-readback">
        {items.length > 0 ? list?.readback : ""}
      </p>
      <div className="buttons">
        <ScreenActions actions={props.screen.screenActions} />
        <RowMenu actions={shortActions(list, inHand)} onAction={(action) => inHand && act(actOn(rowShown(inHand.row.id), action))} isOpen={rows.menu} onOpenChange={rows.setMenu} />
      </div>
      <div {...rows.around}>
        <Tree
          ref={tree}
          aria-label={props.screen.title}
          aria-describedby="blocks-readback"
          items={items.map((item) => ({ id: item.row.id, item }))}
          {...rows.tree}
          renderEmptyState={() => <p className="quiet">{list?.empty}</p>}
        >
          {(node) => (
            <TreeItem id={node.id} textValue={node.item.text}>
              <TreeItemContent>
                <div className="row" ref={brailleOnRow(node.item.text, node.item.braille)}>
                  <SwatchMark swatch={node.item.row.swatch} />
                  <EmojiMark emoji={node.item.row.emoji} />
                  {node.item.text}
                </div>
              </TreeItemContent>
            </TreeItem>
          )}
        </Tree>
      </div>
    </>
  );
}
