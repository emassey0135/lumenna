// Finding a row, and putting focus on one once it is drawn. Which row, and when, are the app's
// (`landing` in session.ts).

/** The key of the row an event happened in, if any. */
export function rowKey(event: { target: EventTarget }): string | undefined {
  return (event.target as HTMLElement).closest<HTMLElement>('[role="row"]')?.dataset.key;
}

/** The key of the row holding `element`, if any. */
export function rowOf(element: Element | null): string | undefined {
  return element?.closest<HTMLElement>('[role="row"]')?.dataset.key;
}

/** Whether focus is moving now because the app moved it, not the person. */
let placing = false;
export const isPlacing = (): boolean => placing;

/**
 * Puts focus on the row `key` once the tree has drawn it, or on the tree itself when nothing is
 * in hand, for as long as `free` says focus is still the app's to move. A React Aria tree builds
 * its collection in a pass of its own, so the row can be a frame or two behind the screen; and a
 * place just gone to draws another tree, so `find` looks for it each time.
 */
export function landOn(find: () => HTMLElement | null, key: string | undefined, free: () => boolean = () => true): Promise<void> {
  return new Promise((resolve) => {
    let tries = 0;
    const step = () => {
      if (!free()) {
        resolve();
        return;
      }
      const tree = find();
      const row = key === undefined ? undefined : tree?.querySelector<HTMLElement>(`[role="row"][data-key="${CSS.escape(key)}"]`);
      if (!row && key !== undefined && tries++ < 20) {
        requestAnimationFrame(step);
        return;
      }
      placing = true;
      (row ?? tree)?.focus();
      placing = false;
      resolve();
    };
    requestAnimationFrame(step);
  });
}
