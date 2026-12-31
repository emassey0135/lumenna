// The details of the task in hand, as the app keeps them (crates/app).
//
// A form of labelled fields. What is typed is the app's draft: it follows the store while
// nothing is typed, keeps typing when the store changes underneath, and saving sends only the
// fields that changed against the task as it was when the typing began, so a concurrent edit to
// another field on another device is not reverted.

import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import {
  Button,
  Form,
  Input,
  Label,
  ListBox,
  ListBoxItem,
  Popover,
  Select,
  SelectValue,
  Text,
  TextArea,
  TextField,
} from "react-aria-components";
import { actOn } from "./actions";
import { useCommand } from "./commands";
import { CompletingField } from "./Completing";
import type { FormField, Screen, ShellEvent, TaskFields } from "./core";
import { FieldKind } from "./core";
import { send } from "./session";
import { held, holding, isOwn, useTyped } from "./typed";
import { words } from "./words";

export interface DetailsHandle {
  /** Puts focus on the first field. */
  focus(): void;
}

export const Details = forwardRef<DetailsHandle, { screen: Screen }>(function Details(props, ref) {
  const details = props.screen.details;
  const whole = useRef<HTMLFormElement>(null);
  const another = useRef<HTMLInputElement>(null);
  // The line of one of the person's own fields focus is in, which goes with its field: saved
  // empty, or taken off elsewhere. Focus goes to the line that adds one then, not nowhere.
  const own = useRef<HTMLInputElement | null>(null);
  useEffect(() => {
    if (!own.current || own.current.isConnected) return;
    own.current = null;
    if (document.activeElement === document.body) another.current?.focus();
  });
  // The app's draft as it is typed; another task's, or the store's moving while nothing is typed,
  // replaces it.
  const [fields, type] = useTyped<TaskFields | undefined>(details?.fields, (screen) => screen.details?.fields, details?.task.id);

  useImperativeHandle(ref, () => ({ focus: () => whole.current?.querySelector<HTMLElement>("input:not([tabindex='-1']), textarea, button")?.focus() }));

  /** Sends `event`; what comes back is said as every turn is (session.ts). */
  const act = (event: ShellEvent) => void send(event);
  const save = () => void act({ tag: "Details", value0: { tag: "Save" } });

  useCommand("save-task", () => {
    if (!details) return false;
    save();
  });

  const said = words().details;
  if (!details || !fields) {
    return <p className="quiet">{said.none}</p>;
  }
  const { task, projects, projectLines, form } = details;

  const set = (field: FormField, value: string | number) => {
    void type((now) => now && holding(now, field, value), send({ tag: "Details", value0: { tag: "Field", key: field.key, value: String(value) } }));
  };

  // Each field as the core describes it. The title is one line, so Enter saves; the project
  // is a choice of the projects the core offers, found by typing its name. An option has no
  // level of its own in ARIA, so one says the core's level in its name where it changes, after
  // the title, as the desktop apps' rows do; it is indented to be seen.
  const control = (field: FormField) => {
    const key = field.key;
    const value = held(fields, field);
    const help = field.hint && (
      <Text slot="description" className="quiet">
        {field.hint}
      </Text>
    );
    if (field.kind === FieldKind.Choice) {
      const items: { id: string | number; title: string; depth: number; said: string }[] =
        key === "project"
          ? [
              ...projects.map((option, index) => ({ id: option.id, title: option.title, depth: option.depth ?? 0, said: projectLines[index] ?? option.title })),
              // An archived project is offered to no task, but the one this task is in stays
              // its value until another is chosen.
              ...(projects.some((option) => option.id === fields.project) ? [] : [{ id: fields.project, title: fields.project, depth: 0, said: fields.project }]),
            ]
          : (field.options ?? []).map((option) => ({
              id: key === "priority" ? Number(option.id) : option.id,
              title: option.title,
              depth: 0,
              said: option.title,
            }));
      return (
        <Select key={field.key} className="field" value={value as string | number} onChange={(chosen) => set(field, key === "priority" ? Number(chosen) : String(chosen))}>
          <Label>{field.label}</Label>
          <Button>
            <SelectValue />
          </Button>
          {help}
          <Popover>
            <ListBox items={items}>
              {(item) => (
                <ListBoxItem
                  id={item.id}
                  textValue={item.title}
                  aria-label={item.said === item.title ? undefined : item.said}
                  style={item.depth > 0 ? { paddingInlineStart: `${item.depth * 1.25 + 0.5}em` } : undefined}
                >
                  {item.title}
                </ListBoxItem>
              )}
            </ListBox>
          </Popover>
        </Select>
      );
    }
    if (field.syntax != null) {
      return (
        <CompletingField key={field.key} label={field.label} value={String(value)} onChange={(text) => set(field, text)} syntax={field.syntax} description={field.hint} placeholder={field.example || undefined} inputRef={key === "another_field" ? another : undefined} />
      );
    }
    const multiline = field.kind === FieldKind.Lines;
    return (
      <TextField key={field.key} className="field" value={String(value)} onChange={(text) => set(field, text)}>
        <Label>{field.label}</Label>
        {multiline ? (
          <TextArea rows={4} placeholder={field.example || undefined} />
        ) : (
          <Input
            placeholder={field.example || undefined}
            onFocus={(event) => void (own.current = isOwn(field) ? event.currentTarget : null)}
            onBlur={() => void (own.current = null)}
          />
        )}
        {help}
      </TextField>
    );
  };

  // Several lines take the width; the rest go two to a row.
  const groups: FormField[][] = [];
  for (const field of form) {
    const wide = field.kind === FieldKind.Lines;
    const last = groups[groups.length - 1];
    if (!wide && last && last[0].kind !== FieldKind.Lines) last.push(field);
    else groups.push([field]);
  }

  return (
    <Form
      ref={whole}
      aria-label={said.title}
      onSubmit={(event) => {
        event.preventDefault();
        save();
      }}
    >
      {groups.map((group) =>
        group.length === 1 && group[0].kind === FieldKind.Lines ? (
          control(group[0])
        ) : (
          <div key={group[0].key} className="pair">
            {group.map(control)}
          </div>
        ),
      )}
      <section aria-labelledby="waits-for" aria-describedby="waits-for-hint">
        <h3 id="waits-for">{said.waits}</h3>
        <p id="waits-for-hint" className="quiet">
          {said.waitsHint}
        </p>
        {task.depends.length === 0 ? (
          <p className="quiet">{said.waitsNone}</p>
        ) : (
          <ul className="plain">
            {task.depends.map((other) => (
              <li key={other.id}>{other.title}</li>
            ))}
          </ul>
        )}
      </section>
      {/* What the details list besides the form, in the core's words: its state, the rule it
          repeats by, its history, which is on its own screen only, never in a list. What it
          waits for is the list above. */}
      {details.lines
        .filter((line) => line.key !== "waits")
        .map((line) =>
          line.key === "state" ? (
            <TextField key={line.key} className="field" value={line.value} isReadOnly>
              <Label>{line.label}</Label>
              <Input />
            </TextField>
          ) : (
            <section key={line.key} aria-labelledby={`about-${line.key}`}>
              <h3 id={`about-${line.key}`}>{line.label}</h3>
              <p>{line.value}</p>
            </section>
          ),
        )}
      <div className="buttons">
        <Button type="submit">{said.save}</Button>
        {(task.offered ?? []).map((action) => (
          <Button
            key={`${action.kind}:${action.other ?? ""}`}
            className={action.destructive ? "react-aria-Button destructive" : "react-aria-Button"}
            onPress={() => void act(actOn({ tag: "Details" }, action))}
          >
            {action.sentence ?? action.title}
          </Button>
        ))}
      </div>
    </Form>
  );
});
