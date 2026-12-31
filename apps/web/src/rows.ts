// What every tree of the place shown does with its rows, the tasks', the day's and the blocks'
// alike: the row in hand is the app's, a key names the row it was pressed on, Enter is the core's
// `open`, and the Menu key, Shift+F10 or a right-click opens the row's menu once the app has it in
// hand. What each key runs is the core's.

import { useMemo, useState } from "react";
import type { FocusEvent, KeyboardEvent, MouseEvent } from "react";
import type { Key, Selection } from "react-aria-components";
import { keyOn, rowShown, sharedKey } from "./actions";
import { isPlacing, rowKey } from "./landing";
import { asksForMenu } from "./RowMenu";
import { send } from "./session";

// Whether focus was last beside the place shown, in the places, the details or the reminders due. A
// dialog is over all of them, and its closing gives focus back where it was.
let beside = false;
document.addEventListener("focusin", (event) => {
  if ((event.target as Element).closest(".app > nav, .app > aside, .app > header")) beside = true;
});

/** The rows of the place shown: `focus` the one in hand, `has` whether a key is one of them. */
export function useRows(focus: string | null | undefined, has: (key: string) => boolean) {
  const [menu, setMenu] = useState(false);
  // The same keys while the row in hand is the same: a new array each time is a new selection
  // to React Aria, which says "… selected" for each while the tree has focus.
  const selectedKeys = useMemo(() => (focus ? [focus] : []), [focus]);

  const openMenu = (key: string) => void send({ tag: "Focus", value0: key }).then(() => setMenu(true));

  return {
    openMenu,
    /** Whether the menu of the row in hand is open. */
    menu,
    setMenu,
    /** For the element around the tree: Space and Delete are caught on the way down, before the
     * tree takes Space for selection. */
    around: {
      // Focus coming in from beside, on the row in hand as before, is no selection to the tree, and
      // the app would go on acting from the list the person has left.
      onFocusCapture(event: FocusEvent) {
        const key = rowKey(event);
        const entered = beside && !isPlacing();
        beside = false;
        if (entered && key && has(key)) void send({ tag: "Focus", value0: key });
      },
      onKeyDownCapture(event: KeyboardEvent) {
        const key = rowKey(event);
        if (!key || !has(key)) return;
        if (asksForMenu(event)) {
          event.preventDefault();
          openMenu(key);
          return;
        }
        const pressed = sharedKey(event);
        if (!pressed) return;
        event.preventDefault();
        event.stopPropagation();
        void send(keyOn(rowShown(key), pressed));
      },
      onContextMenu(event: MouseEvent) {
        const key = rowKey(event);
        if (!key || !has(key)) return;
        event.preventDefault();
        openMenu(key);
      },
    },
    /** For the tree itself. */
    tree: {
      selectionMode: "single" as const,
      selectionBehavior: "replace" as const,
      disallowEmptySelection: true,
      selectedKeys,
      onSelectionChange(selection: Selection) {
        if (selection === "all") return;
        const [chosen] = [...selection];
        if (chosen !== undefined) void send({ tag: "Focus", value0: String(chosen) });
      },
      onAction: (key: Key) => void send(keyOn(rowShown(String(key)), "open")),
    },
  };
}
