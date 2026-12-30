// Settings, as the desktop apps have them: the core's pages (`SettingsView::pages`), each a tab,
// in its order and with its titles, captions and buttons. A setting applies as it is made (a
// text field when it is left), and says so.
//
// Each setting describes itself (`Setting`): its name, its control, what it can be and what
// it does. Which pages there are and which settings are on them is the core's, told as it starts
// what a browser can do (`Abilities`, worker.ts): nothing is left out here.
//
// A browser has no folder to back up into and nothing running to do it on a schedule, so a
// backup here is a download, asked for; restoring and importing read a file the person chooses.
//
// What is done from a page (`SettingsPage::offered`: Erase Everything Deleted, what each account
// offers) is a button each, the core's caption beneath and describing them: handed back to the app,
// which asks its question as any row's.

import { useEffect, useId, useRef, useState } from "react";
import {
  Button,
  Checkbox,
  Dialog,
  FieldError,
  Heading,
  Input,
  Label,
  ListBox,
  ListBoxItem,
  Modal,
  Popover,
  Select,
  SelectValue,
  Tab,
  TabList,
  TabPanel,
  Tabs,
  Text,
  TextField,
} from "react-aria-components";
import { actOn } from "./actions";
import { DevicesPage } from "./Devices";
import type { Said, Screen, Setting, SettingView, SettingsPage, SettingsView } from "./core";
import { core, SettingKind } from "./core";
import * as folders from "./backups";
import { TimePicker } from "./Pickers";
import { send } from "./session";
import { remindersOn, remindersUnkept, setRemindersOn } from "./Reminders";
import { say } from "./say";
import { useTyped } from "./typed";
import { commandTitle, words } from "./words";

export function Settings(props: {
  isOpen: boolean;
  onClose: () => void;
  settings: SettingsView | null;
  /** The Devices page, as the app has it. */
  devices: Screen["devices"];
  /** The devices list's row in hand. */
  held: Screen["devicesHeld"];
}) {
  // The core's pages, in its order, each setting on one, and only those with something on them here.
  const pages = props.settings?.pages ?? [];
  return (
    <Modal isDismissable isOpen={props.isOpen} onOpenChange={(open) => !open && props.onClose()}>
      <Dialog>
        <Heading slot="title">{commandTitle("settings")}</Heading>
        <Tabs>
          <TabList aria-label={words().settingsPages}>
            {pages.map((page) => (
              <Tab key={page.id} id={page.id}>
                {page.title}
              </Tab>
            ))}
          </TabList>
          {pages.map((page) => (
            <TabPanel key={page.id} id={page.id}>
              <Page page={page} settings={props.settings} devices={props.devices} held={props.held} />
            </TabPanel>
          ))}
        </Tabs>
        <div className="buttons">
          <Button onPress={props.onClose}>{words().close}</Button>
        </div>
      </Dialog>
    </Modal>
  );
}

/** The settings of `page`, in its order. */
function present(settings: SettingsView | null, page: SettingsPage): SettingView[] {
  return page.keys.flatMap((key) => (settings?.settings ?? []).filter((row) => row.setting.key === key));
}

/** A page's own button, by its id: its name is the core's. */
function button(page: SettingsPage, id: string): string {
  return page.buttons.find((b) => b.id === id)?.title ?? id;
}

function Page(props: { page: SettingsPage; settings: SettingsView | null; devices: Screen["devices"]; held: Screen["devicesHeld"] }) {
  const { page } = props;
  const rows = present(props.settings, page);
  return (
    <>
      {page.devices && <DevicesPage devices={props.devices} held={props.held} />}
      {page.id === "backups" && <Backups page={page} />}
      {page.id === "export" && <Exports page={page} settings={props.settings} />}
      {rows.length > 0 && <SettingRows rows={rows} settings={props.settings} />}
      {/* What the page says of its settings, beneath them: the export page's is of its buttons. */}
      {rows.length > 0 && page.caption && <p className="quiet">{page.caption}</p>}
      {page.lines.map((line, at) => (
        <p key={at}>
          <Linked line={line} />
        </p>
      ))}
      <Offers page={page} />
      {rows.length === 0 && page.lines.length > 0 && page.caption && <p className="quiet">{page.caption}</p>}
    </>
  );
}

/** A line to read, its address a link where it has one: About's website and where to report a
 * problem. */
function Linked(props: { line: string }) {
  const at = props.line.search(/https?:\/\//);
  if (at < 0) return <>{props.line}</>;
  const url = props.line.slice(at).split(/\s/)[0];
  return (
    <>
      {props.line.slice(0, at)}
      <a href={url} target="_blank" rel="noreferrer">
        {url}
      </a>
      {props.line.slice(at + url.length)}
    </>
  );
}

/** What is said of reminders turned `on` or off where the browser would not keep the choice. */
const untilClosed = (on: boolean) => (remindersUnkept() ? (on ? words().remindersOnUntilClosed : words().remindersOffUntilClosed) : undefined);

/** Settings, each a control as the core describes it. */
function SettingRows(props: { rows: SettingView[]; settings: SettingsView | null }) {
  const [on, setOn] = useState(remindersOn());

  const set = (key: string, value: string) => send({ tag: "Settings", value0: { tag: "Set", key, value } });

  const control = ({ setting, typed, problem }: SettingView) => {
    const { key, title, value, hint } = setting;
    const options = setting.options ?? [];
    // Reminders on this device, which a browser keeps itself: the core's name and hint for it.
    if (key === "reminders") {
      return (
        <div key={key}>
          <Checkbox
            className="check"
            isSelected={on}
            onChange={(checked) => {
              setRemindersOn(checked);
              setOn(checked);
              say(untilClosed(checked) ?? (checked ? words().remindersOn : words().remindersOff));
            }}
          >
            <span className="box" aria-hidden="true" />
            {title}
          </Checkbox>
          {untilClosed(on) && <p>{untilClosed(on)}</p>}
          {hint && <p className="quiet">{hint} {words().remindersWhileOpen}</p>}
        </div>
      );
    }
    if (setting.kind === SettingKind.Toggle) {
      const on = options[0]?.id ?? "true";
      const off = options[1]?.id ?? "false";
      return (
        <div key={key}>
          <Checkbox className="check" isSelected={value === on} onChange={(checked) => void set(key, checked ? on : off)}>
            <span className="box" aria-hidden="true" />
            {title}
          </Checkbox>
          {hint && <p className="quiet">{hint}</p>}
        </div>
      );
    }
    if (setting.kind === SettingKind.Choice) {
      // A value set elsewhere that is not among the options is still the value.
      const items = options.some((o) => o.id === value) ? options : [...options, { id: value, title: value, depth: 0 }];
      return (
        <Select key={key} className="field" value={value} onChange={(chosen) => void set(key, String(chosen))}>
          <Label>{title}</Label>
          <Button>
            <SelectValue />
          </Button>
          {hint && (
            <Text slot="description" className="quiet">
              {hint}
            </Text>
          )}
          <Popover>
            <ListBox items={items}>{(item) => <ListBoxItem id={item.id}>{item.title}</ListBoxItem>}</ListBox>
          </Popover>
        </Select>
      );
    }
    const description = hint || (setting.kind === SettingKind.Time ? (props.settings?.words.timeHint ?? "") : "");
    return <Line key={key} setting={setting} typed={typed} problem={problem} description={description} apply={set} />;
  };

  return <>{props.rows.map(control)}</>;
}

/** A setting that is a line: applied when it is left, as the desktop apps' are. */
function Line(props: { setting: Setting; typed: string; problem?: string | null; description: string; apply: (key: string, value: string) => Promise<Said> }) {
  const { setting } = props;
  // The app keeps what is typed too, and a refused line stays.
  const [text, type] = useTyped(props.typed, (screen) => screen.settings?.settings.find((row) => row.setting.key === setting.key)?.typed);
  const changed = () => text !== setting.value;
  const line = (
    <TextField
      className="field"
      value={text}
      isInvalid={props.problem !== undefined && props.problem !== null}
      validationBehavior="aria"
      onChange={(value) => void type(value, send({ tag: "Settings", value0: { tag: "Type", key: setting.key, value } }))}
      onBlur={() => {
        if (changed()) void props.apply(setting.key, text);
      }}
      onKeyDown={(event) => {
        if (event.key === "Enter" && changed()) void props.apply(setting.key, text);
      }}
    >
      <Label>{setting.title}</Label>
      <Input />
      {props.description && (
        <Text slot="description" className="quiet">
          {props.description}
        </Text>
      )}
      <FieldError>{props.problem}</FieldError>
    </TextField>
  );
  if (setting.kind !== SettingKind.Time) return line;
  // A time has the browser's clock beside its line; a time picked there is applied at once. The
  // two are a group named for the setting, so each clock is told from the others.
  return (
    <div role="group" aria-label={setting.title}>
      {line}
      <TimePicker
        line={text}
        onPick={(time) => void type(time, props.apply(setting.key, time))}
      />
    </div>
  );
}

/** A button that reads a file the person chooses, and says what reading it did. */
function ReadFile(props: { label: string; extensions: string[] }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <Button onPress={() => input.current?.click()}>{props.label}</Button>
      <input
        ref={input}
        type="file"
        accept={props.extensions.map((extension) => `.${extension}`).join(",")}
        hidden
        aria-hidden="true"
        tabIndex={-1}
        onChange={async (event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (!file) return;
          void send({ tag: "Settings", value0: { tag: "Import", name: file.name, bytes: new Uint8Array(await file.arrayBuffer()) } });
        }}
      />
    </>
  );
}

function Backups(props: { page: SettingsPage }) {
  const folder = words().folder;
  return (
    <>
      <p>
        {folder.intro} {folders.supported ? folder.takesItself : folder.takesNone}
      </p>
      {folders.supported && <BackupFolder />}
      <div className="buttons">
        {/* Backing up now is a download here: a browser has no folder of its own. */}
        <Button onPress={() => void send({ tag: "Settings", value0: { tag: "Backup" } })}>{button(props.page, "back-up")}</Button>
        <ReadFile label={button(props.page, "restore-backup")} extensions={words().backupExtensions} />
      </div>
      <p className="quiet">{folder.restoring}</p>
    </>
  );
}

/** What is done from a page, a button each, and the core's caption of them. */
function Offers(props: { page: SettingsPage }) {
  const { offered, offeredCaption: caption } = props.page;
  const described = useId();
  if (offered.length === 0) return null;
  return (
    <>
      <div className="buttons stacked">
        {offered.map((action) => (
          <Button
            key={action.sentence}
            className={action.destructive ? "react-aria-Button destructive" : "react-aria-Button"}
            aria-describedby={caption ? described : undefined}
            onPress={() => void send(actOn({ tag: "Settings" }, action))}
          >
            {action.sentence}
          </Button>
        ))}
      </div>
      {caption && (
        <p id={described} className="quiet">
          {caption}
        </p>
      )}
    </>
  );
}

/** Automatic backups into a folder the person chose, where the browser can be given one. */
function BackupFolder() {
  // The folder chosen, with what is said of it: whether backups go there, or it must be allowed
  // again, and the button that allows it. The core's words, which name the folder.
  const [shown, setShown] = useState<{ name: string; allowed: boolean; state: string; allow: string } | undefined>();
  const [about, setAbout] = useState("");
  // What is said of each folder that may still hold what was erased, and the button that forgets it.
  const [erased, setErased] = useState<{ name: string; said: string; button: string; forget?: () => Promise<void> }[]>([]);
  const folder = words().folder;
  const lookForErased = () =>
    void folders
      .holdingErased()
      .then((found) => Promise.all(found.map(async (one) => ({ ...one, said: await core.erasedMayBeIn(one.name), button: await core.forgetFolder(one.name) }))))
      .then(setErased, () => undefined);
  const look = () =>
    void folders.folder().then(
      async (found) =>
        setShown(
          found && {
            ...found,
            state: await (found.allowed ? core.backingUpToFolder(found.name) : core.needsAskingAgain(found.name)),
            allow: await core.allowBackupsTo(found.name),
          },
        ),
      () => setShown(undefined),
    );
  useEffect(() => {
    look();
    lookForErased();
    void core.folderBackupWords().then(setAbout);
    return folders.onErased(lookForErased);
  }, []);
  const done = (said: string) => {
    say(said);
    look();
    lookForErased();
  };
  const failed = async (error: Error) => done(await core.backupFailed(error?.message ?? ""));
  const choose = () => void folders.choose().then(async (name) => name && done(await core.backingUpTo(name)), failed);
  return (
    <section aria-label={folder.section}>
      <p>{about}</p>
      {erased.map(({ name, said, button, forget }, at) => (
        <div key={at}>
          <p>{said}</p>
          {forget && (
            <div className="buttons">
              <Button onPress={() => void forget().then(async () => done(await core.forgotFolder(name)))}>{button}</Button>
            </div>
          )}
        </div>
      ))}
      {shown ? (
        <>
          <p>{shown.state}</p>
          <div className="buttons">
            {shown.allowed ? (
              <Button
                onPress={() =>
                  void folders.backUp(true).then(
                    async (name) => done(name ? await core.backedUpTo(shown.name, name) : await core.backupFailed("")),
                    failed,
                  )
                }
              >
                {folder.backUpNow}
              </Button>
            ) : (
              <Button
                onPress={() =>
                  void folders.allow().then(async (allowed) => done(allowed ? await core.backingUpTo(shown.name) : folder.stillNotAllowed))
                }
              >
                {shown.allow}
              </Button>
            )}
            <Button onPress={choose}>{folder.chooseAnother}</Button>
            <Button onPress={() => void folders.stop().then(() => done(folder.stopped))}>{folder.stop}</Button>
          </div>
        </>
      ) : (
        <div className="buttons">
          <Button onPress={choose}>{folder.choose}</Button>
        </div>
      )}
    </section>
  );
}

function Exports(props: { page: SettingsPage; settings: SettingsView | null }) {
  const choices = props.settings?.exports ?? [];
  return (
    <>
      <div className="buttons stacked">
        {choices.map((choice) => (
          <Button key={choice.format} onPress={() => void send({ tag: "Settings", value0: { tag: "Export", value0: choice.format } })}>
            {choice.label}
          </Button>
        ))}
        <ReadFile label={button(props.page, "import")} extensions={words().importableExtensions} />
      </div>
      {props.page.caption && <p className="quiet">{props.page.caption}</p>}
    </>
  );
}
