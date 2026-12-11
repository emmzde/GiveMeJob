import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { application, backup, desktop } from "@/test/desktop";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { t, type MessageKey } from "@/lib/i18n";
import { useAppUiStore } from "@/app/store/appUiStore";

afterEach(() => setTauriAdapterOverride(null));
async function click(key: MessageKey) {
  const button = await screen.findByRole("button", { name: t(key) });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
}
async function navigate(key: MessageKey) {
  const nav = await screen.findByRole("navigation", { name: t("mainNavigation") });
  fireEvent.click(within(nav).getByText(t(key)));
}

describe("v2 desktop journeys", () => {
  it("asks before networking and remembers an offline first launch", async () => {
    const { invoke } = desktop(false);
    await click("next");
    expect(
      (await screen.findAllByRole("switch")).every((element) => element.getAttribute("aria-checked") === "false"),
    ).toBe(true);
    await click("offlineStart");
    await screen.findByText("Data engineer");
    expect(invoke).toHaveBeenCalledWith("save_app_settings", {
      request: expect.objectContaining({ syncAuto: false, checkUpdates: false, onboardingCompleted: true }),
    });
    expect(invoke.mock.calls.flat()).not.toContain("sync_start");
  });
  it("uses the short upgrade path with separate privacy choices", async () => {
    const { invoke } = desktop(true, {
      app_settings: {
        onboardingCompleted: false,
        syncAuto: false,
        syncIntervalHours: 6,
        notifyNewMatches: true,
        notifyReminders: true,
        checkUpdates: false,
        autoBackup: true,
      },
    });
    await screen.findByText(t("upgradeTitle"));
    fireEvent.click(screen.getByRole("switch", { name: t("autoSync") }));
    await click("welcomeStart");
    await screen.findByText("Data engineer");
    expect(invoke).toHaveBeenCalledWith("save_app_settings", {
      request: expect.objectContaining({ syncAuto: true, checkUpdates: false }),
    });
  });
  it("submits a query, filters by company and reopens its saved search", async () => {
    const { invoke } = desktop();
    await screen.findByText("Data engineer");
    fireEvent.change(screen.getByPlaceholderText(t("searchPlaceholder")), { target: { value: "Python" } });
    await click("search");
    await click("companies");
    fireEvent.change(await screen.findByLabelText(t("company")), { target: { value: "Acme" } });
    await click("add");
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("search_jobs", {
        request: expect.objectContaining({ companies: ["Acme"], text: "Python" }),
      }),
    );
    await click("saveSearch");
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByLabelText(t("savedSearchName")), { target: { value: "Acme alerts" } });
    fireEvent.click(within(dialog).getByRole("button", { name: t("saveSearch") }));
    const saved = await screen.findByText("Acme alerts");
    await click("clearSearch");
    fireEvent.click(saved);
    await waitFor(() => expect(screen.getByPlaceholderText(t("searchPlaceholder"))).toHaveValue("Python"));
    expect(invoke).toHaveBeenCalledWith("save_saved_search", {
      request: expect.objectContaining({ notify: true, query: expect.objectContaining({ companies: ["Acme"] }) }),
    });
  });
  it("tracks, changes stage with the keyboard and schedules a reminder", async () => {
    const { invoke } = desktop();
    await click("trackJob");
    await screen.findByText(t("trackedToast"));
    await navigate("navBoard");
    const card = await screen.findByRole("button", { name: /Senior Python Engineer, Acme/ });
    fireEvent.keyDown(card, { altKey: true, key: "ArrowRight" });
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("update_application", {
        request: expect.objectContaining({ id: application.id, stage: "applied" }),
      }),
    );
    fireEvent.click(await screen.findByRole("button", { name: new RegExp("Acme, " + t("stageApplied")) }));
    await click("addReminder");
    fireEvent.change(screen.getByLabelText(t("reminder")), { target: { value: "Follow up" } });
    fireEvent.change(screen.getByLabelText(t("when")), { target: { value: "2027-01-01T12:00" } });
    await click("save");
    await screen.findByText("Follow up");
    expect(invoke).toHaveBeenCalledWith("add_reminder", {
      request: { applicationId: application.id, dueAt: new Date("2027-01-01T12:00").toISOString(), title: "Follow up" },
    });
  });
  it("compares two real job IDs and lets the user remove one", async () => {
    const { invoke } = desktop();
    await click("compare");
    fireEvent.click(screen.getByText("Data engineer"));
    await click("compare");
    await click("compareOpen");
    const table = await screen.findByRole("table");
    expect(within(table).getByText("Data engineer")).toBeVisible();
    expect(invoke).toHaveBeenCalledWith("compare_jobs", { request: { jobIds: ["42", "43"] } });
    fireEvent.click(within(table).getAllByRole("button", { name: t("compareRemove") })[0]!);
    await screen.findByText(t("compareNeedTwo"));
  });
  it("reviews the résumé before applying recognized skills and experience", async () => {
    const { invoke } = desktop();
    await navigate("navProfile");
    fireEvent.click(await screen.findByText(t("importResume")));
    await click("applyResume");
    expect(screen.getByLabelText(t("years"))).toHaveValue(4);
    expect(invoke.mock.calls.flat()).not.toContain("save_profile");
    await click("saveProfile");
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_profile", {
        request: expect.objectContaining({ skills: ["Python"], yearsExperience: 4, headline: "Backend Engineer" }),
      }),
    );
  });
  it("creates a backup and asks for confirmation before restoring", async () => {
    const { invoke } = desktop();
    await navigate("navSettings");
    await click("data");
    await click("createBackup");
    await screen.findByText(t("backupCreated"));
    await click("openBackup");
    await screen.findByText(t("restoreTitle"));
    expect(invoke.mock.calls.flat()).not.toContain("restore_backup");
    await click("backupRestore");
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("restore_backup", { request: { path: backup.path } }));
    await screen.findByText(t("backupRestored"));
    expect(screen.queryByText(t("upgradeTitle"))).toBeNull();
  });
  it("applies theme and language across the workspace", async () => {
    desktop();
    await navigate("navSettings");
    await click("themeLight");
    fireEvent.click(await screen.findByRole("button", { name: "English" }));
    await screen.findByRole("heading", { name: "Settings" });
    expect(document.documentElement.lang).toBe("en");
    expect(useAppUiStore.getState().theme).toBe("light");
  });
});
