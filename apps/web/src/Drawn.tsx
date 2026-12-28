// "Lumenna stopped responding": what the page shows once it can no longer draw or do anything, with
// the one button that goes on from there. Two things bring it: the core's module trapping, which
// takes all that was not saved with it (App.tsx), and an error while drawing, which React answers by
// taking the whole page away (`Drawn`). There the app is alive in its worker, holding everything the
// person had typed and open, so it is drawn again rather than begun again.

import { Component, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { Button } from "react-aria-components";
import { returnToList, send } from "./session";
import { loadWords, words } from "./words";
import type { Words } from "./words";

/** An alert, which a screen reader says as it appears, and Start again in focus. */
export function Stopped(props: { onStartAgain: () => void }) {
  // An error before the core's words were read has them to ask for.
  const [said, setSaid] = useState<Words | undefined>(() => {
    try {
      return words();
    } catch {
      return undefined;
    }
  });
  useEffect(() => {
    if (!said) void loadWords().then(() => setSaid(words()), () => undefined);
  }, [said]);
  if (!said) return null;
  return (
    <main className="app">
      <h1>{said.metadata.name}</h1>
      <p role="alert">{said.stoppedResponding}</p>
      <div className="buttons">
        <Button autoFocus onPress={props.onStartAgain}>
          {said.startAgain}
        </Button>
      </div>
    </main>
  );
}

interface Props {
  children: ReactNode;
  /** Told as the page stops being drawn, and as it is drawn again. */
  onStopped?: (stopped: boolean) => void;
}

/** How long a page drawn again stands before an error is taken for another, not the same one back. */
const STEADY = 5000;

/**
 * Draws its children, and in their place the stopped screen once drawing them throws. It draws them
 * again only as Start again is pressed, never by itself, so an error that comes straight back cannot
 * loop; and each press that it does come back from does more: first the page as it was, then from the
 * Tasks, in case it is the place shown that cannot be drawn, then the page loaded afresh, which alone
 * loses what was typed and not saved.
 */
export class Drawn extends Component<Props, { stopped: boolean; tries: number }> {
  state = { stopped: false, tries: 0 };
  private steady: ReturnType<typeof setTimeout> | undefined;

  static getDerivedStateFromError() {
    return { stopped: true };
  }

  componentDidCatch() {
    clearTimeout(this.steady);
    this.props.onStopped?.(true);
  }

  componentWillUnmount() {
    clearTimeout(this.steady);
  }

  private startAgain = async () => {
    const tries = this.state.tries + 1;
    if (tries > 2) return location.reload();
    if (tries === 2) await send({ tag: "Open", value0: { tag: "Tasks" } }).catch(() => undefined);
    this.setState({ stopped: false, tries }, () => {
      if (this.state.stopped) return;
      this.steady = setTimeout(() => this.setState({ tries: 0 }), STEADY);
      this.props.onStopped?.(false);
      returnToList();
    });
  };

  render() {
    // A screen of its own each time it stops: an alert that was there already is not said again.
    if (this.state.stopped) return <Stopped key={this.state.tries} onStartAgain={() => void this.startAgain()} />;
    return this.props.children;
  }
}
