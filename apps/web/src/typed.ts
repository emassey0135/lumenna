// What a field shows while it is typed in: what was typed, at once, so the caret stays put, and
// the app's own word for it once nothing typed is still on its way. An answer for earlier typing
// shown in between would undo what was typed since.

import { useEffect, useRef, useState } from "react";
import type { CustomField, FormField, Said, Screen } from "./core";

/**
 * The app's `value` as a form shows it, and how typing goes into it: `type(next, sending)` shows
 * `next` and hands back what the app answers to `sending`. `read` finds the value in the screen an
 * answer brings, the last one's being the form as all the typing left it. `of` names what the form
 * is about: another one shows its own value, whatever is on its way.
 */
export function useTyped<T>(value: T, read: (screen: Screen) => T | undefined, of?: string) {
  const [shown, setShown] = useState(value);
  const pending = useRef(0);
  const about = useRef(of);
  useEffect(() => {
    const another = about.current !== of;
    about.current = of;
    if (another || pending.current === 0) setShown(value);
  }, [JSON.stringify(value), of]);

  const type = (next: T | ((now: T) => T), sending: Promise<Said>): Promise<Said> => {
    setShown(next);
    pending.current++;
    const told = of;
    return sending.finally(() => pending.current--).then((turn) => {
      const answer = read(turn.screen);
      if (pending.current === 0 && about.current === told && answer !== undefined) setShown(answer);
      return turn;
    });
  };
  return [shown, type] as const;
}

/** What the values of a form are kept in: a member for each of Lumenna's fields, the person's own in a list. */
type Values = { custom: CustomField[] };

/**
 * A field's place in the form's values. A field is named as the core names it ("accepts_tasks"),
 * which is what its edit sends back; the values record is typed as BoltFFI writes its fields.
 */
const memberOf = (field: FormField) => field.key.replace(/_([a-z])/g, (_, letter: string) => letter.toUpperCase());

/** Whether a line of a form is one of the person's own fields, whose label is its name. */
export const isOwn = (field: FormField) => field.key.startsWith("field:");

/** What `values` hold for `field`. */
export function held(values: Values, field: FormField): unknown {
  if (isOwn(field)) return values.custom.find((own) => own.name === field.label)?.text ?? "";
  return (values as unknown as Record<string, unknown>)[memberOf(field)];
}

/** `values` with `value` for `field`. */
export function holding<T extends Values>(values: T, field: FormField, value: unknown): T {
  if (isOwn(field)) {
    return { ...values, custom: values.custom.map((own) => (own.name === field.label ? { ...own, text: String(value) } : own)) };
  }
  return { ...values, [memberOf(field)]: value };
}
