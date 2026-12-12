import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { desktop } from "@/test/desktop";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { t } from "@/lib/i18n";
afterEach(() => setTauriAdapterOverride(null));
it("opens via Ctrl+K, navigates to the board and accepts a free-text search", async () => {
  desktop();
  await screen.findByRole("navigation", { name: t("mainNavigation") }, { timeout: 5000 });
  fireEvent.keyDown(window, { ctrlKey: true, key: "k" });
  const palette = await screen.findByRole("dialog", { name: t("commandPalette") });
  fireEvent.click(within(palette).getByText(t("navBoard")));
  await screen.findByRole("heading", { name: t("navBoard") });
  fireEvent.keyDown(window, { ctrlKey: true, key: "k" });
  const input = await screen.findByPlaceholderText(t("commandSearch"));
  fireEvent.change(input, { target: { value: "Kotlin" } });
  fireEvent.click(await screen.findByText(/Kotlin/));
  expect(await screen.findByDisplayValue("Kotlin")).toBeVisible();
});

it("looks up jobs in the catalog with a Russian keyboard layout and opens the chosen result", async () => {
  const { invoke } = desktop();
  await screen.findByRole("navigation", { name: t("mainNavigation") });
  fireEvent.keyDown(window, { ctrlKey: true, code: "KeyK", key: "л" });
  const dialog = await screen.findByRole("dialog", { name: t("commandPalette") });
  const input = within(dialog).getByPlaceholderText(t("commandSearch"));
  expect(input).toHaveFocus();
  fireEvent.change(input, { target: { value: "Engineer" } });
  fireEvent.click(await within(dialog).findByText("Data engineer"));
  expect(invoke).toHaveBeenCalledWith("search_jobs", {
    request: expect.objectContaining({ text: "Engineer", limit: 4 }),
  });
  expect(await screen.findByRole("heading", { name: "Data engineer" })).toBeVisible();
  expect(screen.getByPlaceholderText(t("searchPlaceholder"))).toHaveValue("Engineer");
  expect(dialog).not.toBeInTheDocument();
});

it("switches search scopes with Tab, keeps the term and backs out before restoring focus", async () => {
  const { invoke } = desktop();
  const search = await screen.findByPlaceholderText(t("searchPlaceholder"));
  await waitFor(() => expect(search).toBeEnabled());
  search.focus();
  expect(search).toHaveFocus();
  fireEvent.keyDown(search, { ctrlKey: true, key: "k", isComposing: true });
  expect(screen.queryByRole("dialog", { name: t("commandPalette") })).not.toBeInTheDocument();
  fireEvent.keyDown(search, { ctrlKey: true, key: "k" });
  const dialog = await screen.findByRole("dialog", { name: t("commandPalette") });
  const input = () => within(dialog).getByPlaceholderText(t("commandSearch"));
  fireEvent.change(input(), { target: { value: "Engineer" } });
  fireEvent.keyDown(input(), { key: "Tab" });
  expect(within(dialog).getByRole("button", { name: t("commandScopeJobs") })).toHaveAttribute("aria-pressed", "true");
  expect(input()).toHaveValue("Engineer");
  expect(input()).toHaveFocus();
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("search_jobs", {
    request: expect.objectContaining({ text: "Engineer", limit: 12 }),
  }));

  fireEvent.keyDown(input(), { key: "Tab", shiftKey: true });
  fireEvent.keyDown(input(), { key: "Tab", shiftKey: true });
  expect(within(dialog).getByRole("button", { name: t("commandScopeActions") })).toHaveAttribute("aria-pressed", "true");
  expect(within(dialog).queryByText("Data engineer")).not.toBeInTheDocument();
  fireEvent.click(within(dialog).getByRole("button", { name: t("clearSearch") }));
  expect(input()).toHaveValue("");
  expect(input()).toHaveFocus();
  fireEvent.keyDown(input(), { key: "Escape" });
  expect(within(dialog).getByRole("button", { name: t("commandScopeAll") })).toHaveAttribute("aria-pressed", "true");
  fireEvent.keyDown(input(), { key: "Escape" });
  expect(dialog).not.toBeInTheDocument();
  expect(search).toHaveFocus();
});
