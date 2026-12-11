import { fireEvent, screen, within } from "@testing-library/react";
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
