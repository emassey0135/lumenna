// Reminders: given while this tab is open, and a task's or block's own list.
//
// The tab that owns the store is this browser's one deliverer (a browser has no lock to take):
// every twenty seconds, and on coming back to the tab, it asks the core what came due since it
// last looked, from when it opened. Each is said through the live region, always, and shown as
// a notification where the browser allows; acting on one is in the page, in Reminders due,
// whose buttons are the core's Dismiss and Snooze, at a block's end with work left short its
// Carry Forward, when a block's work outruns its time its Replan, and when a sitting's planned
// length runs out with its timer running its Stop timer and no Snooze, each handed back by its id
// (`DueEvent::Press`). Its text is a button too, which opens what it is about. When each fires, what it says and what its buttons do are the core's; this
// decides nothing about them.
//
// A browser has no device settings the core can keep (no file system), so whether reminders
// are on in this browser is kept in its storage, under the core's name for the setting.

import { useEffect, useRef } from "react";
import { Button, Dialog, Heading, Modal } from "react-aria-components";
import { send } from "./session";
import type { ActingOn, Due, DueEvent, DueReminder, ShortAction, ShownReminders } from "./core";
import { actOn, rowHeld } from "./actions";
import { ActionKind, Side } from "./core";
import { words } from "./words";

const ON = "lumenna:reminders";
/** The choice made in this page, which stands though the browser refused to keep it. */
let chosen: boolean | undefined;

/** The choice kept in this browser: on unless turned off here. */
function kept(): boolean {
  try {
    return localStorage.getItem(ON) !== "false";
  } catch {
    return true;
  }
}

/** Whether reminders are on in this browser. */
export function remindersOn(): boolean {
  return chosen ?? kept();
}

/** Whether the choice made here goes with the page, since the browser refused to keep it: what it
 * would give when next opened is the other. */
export function remindersUnkept(): boolean {
  return remindersOn() !== kept();
}

/** Turns reminders on or off in this browser; on asks to show notifications. */
export function setRemindersOn(on: boolean): void {
  chosen = on;
  try {
    localStorage.setItem(ON, on ? "true" : "false");
  } catch {
    // Storage refused: the choice lasts as long as the page (`remindersUnkept`).
  }
  if (on) void askToNotify();
}

/**
 * Asks to show notifications, once: when a reminder is first added or reminders are turned on.
 * Refused, reminders are still said and listed in the page.
 */
export async function askToNotify(): Promise<void> {
  try {
    if ("Notification" in window && Notification.permission === "default") await Notification.requestPermission();
  } catch {
    // A browser that cannot ask; the page says them anyway.
  }
}

/**
 * Gives this browser's reminders while the tab is open: every twenty seconds, and on coming
 * back to the tab, the app looks for what came due since the last look, from when the tab
 * opened. What came due, what each says and which are still listed are the app's, and so is
 * taking looks asked for while one is under way as one after it: a look skipped here while
 * another was on its way was lost, coming back to the tab included.
 */
export function useDelivery(ready: boolean): void {
  useEffect(() => {
    if (!ready) return;
    // From when the tab opened: nothing is owed from before.
    let since = new Date().toISOString();
    const look = () => {
      const now = new Date().toISOString();
      const from = since;
      since = now;
      if (remindersOn()) void send({ tag: "Due", value0: { tag: "Look", since: from, now } });
    };
    const timer = setInterval(() => void look(), 20_000);
    const back = () => {
      if (document.visibilityState === "visible") void look();
    };
    document.addEventListener("visibilitychange", back);
    window.addEventListener("focus", back);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", back);
      window.removeEventListener("focus", back);
    };
  }, [ready]);
}

/** What came due and was not dealt with, each with the core's buttons in the core's order. In
 * the banner. Which reminder is in hand after a button is the app's (`dueHeld`), landed as every
 * side list's is (session.ts). */
export function RemindersDue(props: { due: Due[] }) {
  if (props.due.length === 0) return null;
  const deal = async (event: DueEvent) => {
    const turn = await send({ tag: "Due", value0: event });
    // The last one dealt with, the list is gone: focus goes out of it, to the banner.
    if (!turn.screen.proposal && (turn.screen.due ?? []).length === 0) {
      setTimeout(() => document.querySelector<HTMLElement>(".app > header button")?.focus(), 0);
    }
  };
  // What one is about, opened: its task with its details, its block in its day, or, of the day's
  // own (its briefing, its energy check-in), what it names. It stays listed until it is dealt with.
  const open = ({ kind, target, occurrence }: DueReminder) => {
    if (kind === "block") void send({ tag: "ShowBlock", series: target, date: occurrence });
    else void send({ tag: "Launch", value0: kind === "day" ? target : `task:${target}` });
  };
  return (
    <section className="due" aria-labelledby="due-heading" data-list="due">
      <h2 id="due-heading">{words().remindersDue}</h2>
      <ul>
        {props.due.map((due) => (
          <li key={due.id} id={`due-${due.id}`} data-key={due.id}>
            {/* A summary of what was missed is about no one thing. */}
            {due.block && due.firings[0] ? (
              <Button id={`due-text-${due.id}`} className="react-aria-Button opens" onPress={() => open(due.firings[0])}>
                {due.text}
              </Button>
            ) : (
              <span id={`due-text-${due.id}`}>{due.text}</span>
            )}
            {due.buttons.map((button) => (
              // Handed back by the reminder's id and the button's: which event that is, the core's.
              <Button key={button.id} data-button={button.id} aria-describedby={`due-text-${due.id}`} onPress={() => void deal({ tag: "Press", id: due.id, button: button.id })}>
                {button.title}
              </Button>
            ))}
          </li>
        ))}
      </ul>
    </section>
  );
}

// ---------------------------------------------------------------------------------------
// A task's or block's own: what its Reminders action opens.
// ---------------------------------------------------------------------------------------

/** Where a task's or block's list of reminders is shown: rendered once, while the app has one open. */
export function ReminderLists(props: { list: ShownReminders | null }) {
  const close = () => void send({ tag: "CloseReminders" });
  return (
    <Modal isDismissable isOpen={props.list != null} onOpenChange={(isOpen) => !isOpen && close()}>
      {props.list && <Reminders list={props.list} close={close} />}
    </Modal>
  );
}

function Reminders(props: { list: ShownReminders; close: () => void }) {
  const { list } = props;
  const adding = useRef<HTMLDivElement>(null);

  // Where focus goes after a reminder is removed is the app's (`reminders_held`): the one now
  // in its place, else Add Reminder.
  const act = async (on: ActingOn, action: ShortAction) => {
    await send(actOn(on, action));
    if (action.kind === ActionKind.New) void askToNotify();
  };

  return (
    // Named by its heading, the core's count of what it has.
    <Dialog aria-labelledby="reminders-heading" data-list="reminders">
      <Heading slot="title" id="reminders-heading">
        {list.announcement}
      </Heading>
      {list.reminders.length > 0 && (
        <ul className="reminders" aria-labelledby="reminders-heading">
          {list.reminders.map((reminder) => (
            <li key={reminder.id} data-key={reminder.id} onFocus={() => void send({ tag: "Hold", value0: Side.Reminders, value1: reminder.id })}>
              <span id={`reminder-${reminder.id}`}>{reminder.text}</span>
              {(reminder.offered ?? []).map((action) => (
                <Button key={action.kind} aria-describedby={`reminder-${reminder.id}`} onPress={() => void act(rowHeld(Side.Reminders, reminder.id), action)}>
                  {action.sentence ?? action.title}
                </Button>
              ))}
            </li>
          ))}
        </ul>
      )}
      <div className="buttons" ref={adding} data-adding>
        {(list.offered ?? []).map((action) => (
          <Button key={action.kind} onPress={() => void act({ tag: "Reminders" }, action)}>
            {action.sentence ?? action.title}
          </Button>
        ))}
        <Button onPress={props.close}>{words().close}</Button>
      </div>
    </Dialog>
  );
}
