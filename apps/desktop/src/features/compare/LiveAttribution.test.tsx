import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { createAppQueryClient } from "@/app/queryClient";
import { resetAppUiStore, useAppUiStore } from "@/app/store/appUiStore";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { BoardScreen } from "@/features/board/BoardScreen";
import { CompareDialog } from "@/features/compare/CompareDialog";
import { ResultSources } from "@/features/insights/Evidence";
import { jobIdSchema } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { application } from "@/test/desktop";
import contracts from "../../../../../tests/contracts/m2_ipc_contracts.json";

const listing = {
  ...contracts.valid.jobDetail,
  source: "himalayas",
  status: "active",
  lifecycle: {
    status: "active",
    origin: "sync",
    expiresAt: "2020-02-10T00:00:00Z",
    firstSeenAt: "2020-02-01T00:00:00Z",
    lastSeenAt: null,
    closedAt: null,
    sourceSyncedAt: null,
    alsoPostedOn: [],
  },
};
const tracked = { ...application, source: listing.source, jobId: listing.id };

function offlineAdapter(responses: Record<string, unknown>) {
  resetAppUiStore();
  const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
    if (command === "open_original" || command === "open_support_link") return null;
    if (command in responses) return responses[command];
    throw Error(command + ": " + JSON.stringify(args));
  });
  setTauriAdapterOverride({ isAvailable: () => true, invoke, listen: async () => () => undefined });
  return invoke;
}

afterEach(() => setTauriAdapterOverride(null));

it("credits just the returned sources once, without asserting they are live", () => {
  const invoke = offlineAdapter({});
  render(<ResultSources sources={["remoteok", "remotive", "remoteok"]} />);
  expect(screen.getAllByRole("button")).toHaveLength(2);
  expect(screen.queryByText("Himalayas")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Remote OK" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "remoteok" });
  fireEvent.click(screen.getByRole("button", { name: "Remotive" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "remotive" });
});

it("keeps board credit keyboard-accessible and separate from the draggable action", async () => {
  const invoke = offlineAdapter({ list_applications: [tracked] });
  render(<QueryClientProvider client={createAppQueryClient()}><BoardScreen /></QueryClientProvider>);
  const credit = await screen.findByRole("button", { name: "Himalayas" });
  expect(credit.parentElement?.closest("button, [role=option]")).toBeNull();
  expect(credit.tabIndex).toBe(0);
  fireEvent.click(credit);
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "himalayas" });
  expect(invoke).not.toHaveBeenCalledWith("get_job", expect.anything());
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("retains the application when its linked listing has expired", async () => {
  const invoke = offlineAdapter({
    application_detail: { application: tracked, events: [], notes: [], reminders: [], interviews: [] },
    get_job: listing,
  });
  render(
    <QueryClientProvider client={createAppQueryClient()}>
      <ApplicationDrawer applicationId={tracked.id} onClose={() => undefined} />
    </QueryClientProvider>,
  );
  expect(await screen.findByText(t("statusClosed"))).toBeVisible();
  expect(screen.getByLabelText(t("note"))).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Himalayas" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "himalayas" });
});

it("keeps notes and the provider accessible if the listing is no longer in the local library", async () => {
  const invoke = offlineAdapter({
    application_detail: { application: tracked, events: [], notes: [], reminders: [], interviews: [] },
  });
  render(
    <QueryClientProvider client={createAppQueryClient()}>
      <ApplicationDrawer applicationId={tracked.id} onClose={() => undefined} />
    </QueryClientProvider>,
  );
  expect(await screen.findByLabelText(t("note"))).toBeVisible();
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_job", { id: listing.id }));
  await waitFor(() => expect(screen.queryByRole("button", { name: t("openInSearch") })).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "Himalayas" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "himalayas" });
});

it("routes a current comparison to its job ID and an elapsed expiry to the provider", async () => {
  const active = { ...contracts.valid.jobDetail, id: "43", source: "remoteok", status: "active" };
  const invoke = offlineAdapter({
    application_for_job: null,
    compare_jobs: [listing, active].map((job) => ({ job, breakdown: null, application: null })),
  });
  useAppUiStore.setState({ compareIds: [jobIdSchema.parse(listing.id), jobIdSchema.parse(active.id)] });
  render(<QueryClientProvider client={createAppQueryClient()}><CompareDialog /></QueryClientProvider>);
  const table = within(await screen.findByRole("table", { name: t("comparison") }));
  expect(table.getByText(t("statusClosed"))).toBeVisible();
  fireEvent.click(table.getByRole("button", { name: "Himalayas" }));
  fireEvent.click(table.getByRole("button", { name: "Remote OK" }));
  expect(invoke).toHaveBeenCalledWith("open_support_link", { link: "himalayas" });
  expect(invoke).toHaveBeenCalledWith("open_original", { jobId: "43" });
});
