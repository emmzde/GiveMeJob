import { fireEvent, screen } from "@testing-library/react";
import axe from "axe-core";
import { afterEach, expect, it } from "vitest";
import { desktop } from "./desktop";
import { t } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";

afterEach(() => setTauriAdapterOverride(null));
it.each([
  "navSearch",
  "navBoard",
  "navSettings",
  "navProfile",
  "navCalendar",
  "navStudio",
  "navInbox",
  "navForYou",
  "onboarding",
] as const)(
  "has accessible landmarks and controls on %s",
  async (page) => {
    const { view } = desktop(page !== "onboarding");
    if (page === "onboarding") await screen.findByText(t("next"));
    else {
      await screen.findByText("Data engineer");
      if (page !== "navSearch") {
        fireEvent.click(screen.getByText(t(page)));
        await screen.findByRole("heading", { name: t(page), level: 1 });
      }
    }
    const report = await axe.run(view.container, { rules: { "color-contrast": { enabled: false } } });
    expect(report.violations.map((v) => [v.id, v.nodes.map((n) => [n.target, n.failureSummary])])).toEqual([]);
  },
  15000,
);
