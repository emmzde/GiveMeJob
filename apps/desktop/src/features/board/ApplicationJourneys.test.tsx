import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { createAppQueryClient } from "@/app/queryClient";
import { resetAppUiStore } from "@/app/store/appUiStore";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { BoardScreen } from "@/features/board/BoardScreen";
import { formatWeekdayDate, toLocalInputValue } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { application, desktop } from "@/test/desktop";

afterEach(() => setTauriAdapterOverride(null));

it("returns a manual application to the active view without a stale archive filter", async () => {
  resetAppUiStore();
  let created = false;
  const manual = { ...application, jobId: null, source: null, sourceUrl: null };
  const invoke = vi.fn(async (command: string) => {
    if (command === "list_applications") return created ? [manual] : [];
    if (command === "create_application") { created = true; return manual; }
    throw Error(command);
  });
  setTauriAdapterOverride({ isAvailable: () => true, invoke, listen: async () => () => undefined });
  render(
    <QueryClientProvider client={createAppQueryClient()}>
      <BoardScreen />
    </QueryClientProvider>,
  );
  fireEvent.click(screen.getByRole("button", { name: t("boardArchived") }));
  const filter = screen.getByRole("searchbox", { name: t("boardFilter") });
  fireEvent.change(filter, { target: { value: "Not present" } });
  fireEvent.click(screen.getByRole("button", { name: t("newApplication") }));
  const dialog = within(await screen.findByRole("dialog", { name: t("newApplication") }));
  fireEvent.change(dialog.getByLabelText(t("jobTitle")), { target: { value: application.title } });
  fireEvent.change(dialog.getByLabelText(t("company")), { target: { value: application.company } });
  fireEvent.click(dialog.getByRole("button", { name: t("addApplication") }));
  expect(await screen.findByText(application.company)).toBeVisible();
  expect(filter).toHaveValue("");
  expect(screen.getByRole("button", { name: t("boardActive") })).toHaveAttribute("aria-pressed", "true");
  expect(invoke).toHaveBeenCalledWith("create_application", { request: expect.objectContaining({
    title: application.title, jobId: null, company: application.company, stage: "saved",
  }) });
});

it("pre-fills the chosen day and persists the local meeting in UTC for the chosen application", async () => {
  const now = new Date();
  const day = new Date(now.getFullYear(), now.getMonth(), 16, 10, 0);
  const { invoke } = desktop(true, {
    list_applications: [application], application_for_job: application,
    save_interview: {
      id: "visit", applicationId: application.id, kind: "screening", startsAt: day.toISOString(),
      durationMinutes: 60, location: null, notes: null, outcome: "pending", applicationLabel: application.title,
    },
  });
  fireEvent.click(await screen.findByText(t("navCalendar")));
  const date = await screen.findByRole("button", { name: formatWeekdayDate(day) + ": " + t("addInterview") });
  fireEvent.click(date);
  const choose = await screen.findByRole("dialog", { name: t("chooseApp") });
  fireEvent.click(await within(choose).findByText(application.company + " · " + application.title));
  const input = await screen.findByLabelText(t("when"));
  expect(input).toHaveValue(toLocalInputValue(day));
  expect(screen.getByText(t("boardBeforeMeeting"))).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: t("save") }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("save_interview", {
    request: expect.objectContaining({ applicationId: application.id, startsAt: day.toISOString(), durationMinutes: 60 }),
  }));
});

it("completes a standalone reminder and cancels a calendar export without writing a file", async () => {
  const now = new Date().toISOString();
  const { invoke } = desktop(true, {
    list_reminders: [{ id: "one", title: "Call", applicationId: null, applicationLabel: null, dueAt: now, doneAt: null }],
    list_interviews: [{
      id: "two", applicationId: application.id, kind: "technical", startsAt: now, durationMinutes: 45,
      location: "Remote", notes: null, outcome: "pending", applicationLabel: "Acme",
    }],
    set_reminder_done: null,
  });
  fireEvent.click(await screen.findByText(t("navCalendar")));
  fireEvent.click(await screen.findByRole("button", { name: t("boardDone") + " · Call" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_reminder_done", { request: { id: "one", done: true } }));
  fireEvent.click(screen.getByRole("button", { name: t("exportIcs") }));
  const dialog = await screen.findByRole("dialog", { name: t("exportIcs") });
  expect(within(dialog).getByText(t("boardInterviewPrivacy"))).toBeVisible();
  fireEvent.click(within(dialog).getByRole("button", { name: t("cancel") }));
  expect(invoke.mock.calls.map(([command]) => command)).not.toContain("export_interviews_ics");
});

it("adds a note, never leaks a saved event preview and requires confirmation before deleting", async () => {
  const note = { id: "n", body: "Ask about the role", createdAt: application.createdAt, updatedAt: application.updatedAt };
  let active = false;
  const invoke = vi.fn(async (command: string) => {
    if (command === "application_detail") return {
      application, notes: active ? [note] : [], reminders: [], interviews: [],
      events: [
        { id: "1", kind: "edited", fromStage: null, toStage: null, body: "note_updated", at: note.createdAt },
        { id: "2", kind: "note", fromStage: null, toStage: null, body: "old private preview", at: note.createdAt },
      ],
    };
    if (command === "add_note") { active = true; return note; }
    if (command === "delete_note") { active = false; return null; }
    throw Error(command);
  });
  setTauriAdapterOverride({ isAvailable: () => true, invoke, listen: async () => () => undefined });
  render(
    <QueryClientProvider client={createAppQueryClient()}>
      <ApplicationDrawer applicationId={application.id} onClose={() => undefined} />
    </QueryClientProvider>,
  );
  expect(await screen.findByText(t("boardEventNoteEdited"))).toBeVisible();
  expect(screen.queryByText("old private preview")).toBeNull();
  fireEvent.change(screen.getByLabelText(t("note")), { target: { value: note.body } });
  fireEvent.click(screen.getByRole("button", { name: t("addNote") }));
  await screen.findByText(note.body);
  fireEvent.click(screen.getByRole("button", { name: t("delete") + " " + t("note") }));
  expect(active).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: t("boardDeleteItem") }));
  await waitFor(() => expect(active).toBe(false));
});

it("discloses all-time and median denominators on the board and shows manual source effectiveness", async () => {
  desktop(true, {
    list_applications: [application],
    application_stats: {
      byStage: { saved: 1, offer: 2, rejected: 2 }, total: 5, applied: 4, responded: 4, reachedInterview: 3,
      offers: 2, rejected: 2, responseRate: 1, interviewRate: 0.75, offerRate: 0.5,
      medianDaysToResponse: 2.5, responseTimeSample: 3, interviewsUpcoming: 1,
      weekly: [{ weekStart: "2026-11-02T00:00:00Z", applied: 1 }],
      bySource: [{ source: "Manual", applied: 4, responded: 4 }],
    },
  });
  fireEvent.click(await screen.findByText(t("navBoard")));
  fireEvent.click(await screen.findByRole("tab", { name: t("boardViewStats") }));
  expect(await screen.findByText(tf("boardStatsScope", { count: 4 }))).toBeVisible();
  expect(screen.getByText(tf("boardStatsTime", { count: 3 }))).toBeVisible();
  expect(screen.getByText(t("boardManual"))).toBeVisible();
});
