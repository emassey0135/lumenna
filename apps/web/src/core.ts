// The page's handle on the core, which runs in a worker (worker.ts). Every call is a promise.

import * as Comlink from "comlink";
import type { Api } from "./worker";
import { STOPPED } from "./stopped";

const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });

export const core: Comlink.Remote<Api> = Comlink.wrap<Api>(worker);

/** Calls `then` if the core stops: the worker heard its module trap (`STOPPED`, which Comlink
 * passes over), or it could not be loaded, an event that carries no message. */
export function whenStopped(then: () => void): void {
  worker.addEventListener("message", (event) => event.data === STOPPED && then());
  worker.addEventListener("error", (event) => event.message || then());
}

export type { FixedWords, Offered, Said, Screen, Shown, ShownDay, ShownDayItem, ShownDetails, ShownAsking, ShownChoice, ShownDevice, ShownItem, ShownLine, ShownReminders } from "./worker";
export type {
  Action,
  ActingOn,
  // A list row's action in short (`ListView::offered`); the worker's own `Offered` is a completion.
  Offered as ShortAction,
  Swatch,
  Answer,
  Asking,
  BlockFormView,
  Due,
  DueEvent,
  Notice,
  PairEvent,
  PairingView,
  SettingView,
  SettingsView,
  ProposalView,
  ShellEvent,
  Choice,
  DueReminder,
  ReminderList,
  ReminderView,
  Setting,
  BlockFields,
  SidebarEntry,
  Drawing,
  DrawnBox,
  HeldView,
  ExportChoice,
  CustomField,
  FormField,
  PairingWords,
  PickerWords,
  ProposalWords,
  Question,
  Place,
  PlanAssignment,
  PlanBlock,
  RowView,
  ScreenAction,
  KeyCommand,
  KeyGroup,
  QuickAddWords,
  DetailsWords,
  DetailsLine,
  FolderWords,
  ShellWords,
  DueButton,
  SettingsPage,
  SettingsButton,
  CommandState,
  TaskDetail,
  TaskFields,
} from "./core/lumenna_web.js";

// The core's enumerations, which are numbers: compared by their names here, never by value.
export {
  ActionKind,
  Asks,
  BoxLook,
  Capitals,
  DayKind,
  DayMove,
  ExportFormat,
  FieldKind,
  FilePurpose,
  Grip,
  SettingKind,
  Side,
  SidebarGroup,
  Subject,
  Syntax,
  TimeStyle,
} from "./core/lumenna_web.js";
