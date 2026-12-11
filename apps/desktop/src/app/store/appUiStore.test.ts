import { beforeEach, expect, it } from "vitest";
import { resetAppUiStore, useAppUiStore } from "./appUiStore";
import { jobIdSchema } from "@/lib/catalog";
beforeEach(() => resetAppUiStore());
it("keeps Emmy independent of job details", () => {
  const ui = useAppUiStore.getState();
  ui.toggleEmmy();
  ui.selectJob(jobIdSchema.parse("42"));
  ui.setDetailOpen(false);
  expect(useAppUiStore.getState()).toMatchObject({ emmyOpen: true, selectedId: "42", detailOpen: false });
});
it("caps comparison at four and clears the tray on request", () => {
  const ui = useAppUiStore.getState();
  for (const id of ["1", "2", "3", "4", "5"]) ui.toggleCompare(jobIdSchema.parse(id));
  expect(useAppUiStore.getState().compareIds).toEqual(["1", "2", "3", "4"]);
  ui.setCompareOpen(true);
  ui.clearCompare();
  expect(useAppUiStore.getState()).toMatchObject({ compareIds: [], compareOpen: false });
});
