// Steps every suite and the screenshots take on the way to what they are about, so a name the page
// changes is changed here once. What a step should look like is for the suites to assert.

import { expect } from "@playwright/test";
import type { Page } from "@playwright/test";

/** Opens the form of a new block, from the day or the Blocks list. */
export async function newBlock(page: Page) {
  await page.getByRole("button", { name: "New block" }).click();
  const form = page.getByRole("dialog", { name: "New Block" });
  await expect(form.getByRole("textbox", { name: "Name", exact: true })).toBeFocused();
  return form;
}

/** Adds a block through its form, an hour long unless `minutes` says. */
export async function addBlock(
  page: Page,
  title: string,
  start: string,
  more: { minutes?: number; day?: string; repeat?: string; kind?: "Break"; colour?: string } = {},
) {
  const form = await newBlock(page);
  const fill = (name: string, value: string) => form.getByRole("textbox", { name, exact: true }).fill(value);
  await fill("Name", title);
  if (more.day) await fill("Day", more.day);
  await form.getByRole("textbox", { name: "Starts at" }).fill(start);
  await fill("Lasts, in minutes", String(more.minutes ?? 60));
  if (more.repeat) await fill("Repeats", more.repeat);
  for (const [name, option] of [[/Kind/, more.kind], [/Colour/, more.colour]] as const) {
    if (!option) continue;
    await form.getByRole("button", { name }).click();
    await page.getByRole("option", { name: option }).click();
  }
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toBeHidden();
}
