import { QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { createAppQueryClient } from "@/app/queryClient";
import { useToastStore } from "@/app/store/toastStore";
import { useApplications, useUpdateApplication } from "@/features/board/hooks";
import { useSystemEvents } from "@/features/sync/hooks";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";
import { application } from "@/test/desktop";
import fixtures from "../../../../tests/contracts/m2_ipc_contracts.json";

afterEach(() => {
  setTauriAdapterOverride(null);
  useToastStore.setState({ toasts: [] });
});

function deferred() {
  let resolve!: (value: unknown) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<unknown>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function board() {
  const client = createAppQueryClient();
  const other = { ...application, id: "second", jobId: null };
  const rows = [application, other];
  const first = deferred();
  const second = deferred();
  const writes = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  setTauriAdapterOverride({
    isAvailable: () => true,
    listen: async () => () => undefined,
    invoke: async (command, args) => {
      if (command === "list_applications") return rows;
      if (command === "update_application") return writes(args?.request);
      throw Error("Unexpected IPC: " + command);
    },
  });
  const { result } = renderHook(() => ({ items: useApplications().data, update: useUpdateApplication() }), {
    wrapper: ({ children }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
  });
  const stages = () => result.current.items?.map((row) => row.stage);
  return { client, rows, other, result, first, second, writes, stages };
}

it("keeps a second card moving if a different move fails, even during a background refresh", async () => {
  const { client, rows, other, result, first, second, writes, stages } = board();
  await waitFor(() => expect(stages()).toEqual(["saved", "saved"]));
  act(() => {
    result.current.update.mutate({ id: application.id, patch: { stage: "applied" } });
    result.current.update.mutate({ id: other.id, patch: { stage: "offer" } });
  });
  await waitFor(() => expect(stages()).toEqual(["applied", "offer"]));
  first.reject({ code: "internal" });
  await waitFor(() => expect(useToastStore.getState().toasts).toHaveLength(1));
  await act(() => client.invalidateQueries({ queryKey: workspaceKeys.applications }));
  await waitFor(() => expect(stages()).toEqual(["saved", "offer"]));
  expect(writes).toHaveBeenLastCalledWith({ id: other.id, stage: "offer" });
  rows[1] = { ...other, stage: "offer", position: 3 };
  second.resolve(rows[1]);
  await waitFor(() => expect(result.current.items?.[1]?.position).toBe(3));
});

it("shows the latest rapid move but falls back to the last confirmed stage on failure", async () => {
  const { rows, result, first, second, writes, stages } = board();
  await waitFor(() => expect(stages()).toEqual(["saved", "saved"]));
  act(() => {
    result.current.update.mutate({ id: application.id, patch: { stage: "applied" } });
    result.current.update.mutate({ id: application.id, patch: { stage: "interview" } });
  });
  await waitFor(() => expect(stages()).toEqual(["interview", "saved"]));
  expect(writes).toHaveBeenCalledTimes(1);
  rows[0] = { ...application, stage: "applied", position: 4 };
  first.resolve(rows[0]);
  await waitFor(() => expect(writes).toHaveBeenCalledTimes(2));
  expect(stages()).toEqual(["interview", "saved"]);
  second.reject({ code: "internal" });
  await waitFor(() => expect(stages()).toEqual(["applied", "saved"]));
  expect(result.current.items?.[0]?.position).toBe(4);
});

function eventBridge() {
  const client = createAppQueryClient();
  const listeners = new Map<string, (payload: unknown) => void>();
  const invoke = vi.fn();
  setTauriAdapterOverride({
    isAvailable: () => true,
    invoke,
    listen: async (event, handler) => {
      listeners.set(event, handler);
      return () => listeners.delete(event);
    },
  });
  return { client, listeners, invoke };
}

it("expires last-checked timestamps after a background sync even without new matches", () => {
  const { client, listeners } = eventBridge();
  client.setQueryData(workspaceKeys.savedSearches, []);
  client.setQueryData(workspaceKeys.unread, 2);
  renderHook(useSystemEvents, {
    wrapper: ({ children }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>,
  });
  act(() => listeners.get("library://changed")!({ added: 0 }));
  expect(client.getQueryState(workspaceKeys.savedSearches)?.isInvalidated).toBe(true);
  expect(client.getQueryData(workspaceKeys.unread)).toBe(2);
});

it("refreshes the open inbox and expires cached alert lists when the desktop reports new matches", async () => {
  const { client, listeners, invoke } = eventBridge();
  invoke.mockResolvedValueOnce([]).mockResolvedValueOnce(fixtures.valid.searchPage.items);
  client.setQueryData(workspaceKeys.alerts("inactive"), []);
  const { result } = renderHook(
    () => {
      useSystemEvents();
      return useQuery({ queryKey: workspaceKeys.alerts("active"), queryFn: () => workspaceApi.savedSearchAlerts("active") });
    },
    { wrapper: ({ children }) => <QueryClientProvider client={client}>{children}</QueryClientProvider> },
  );
  await waitFor(() => expect(result.current.data).toEqual([]));
  act(() => listeners.get("alerts://changed")!(1));
  expect(client.getQueryData(workspaceKeys.unread)).toBe(1);
  expect(client.getQueryState(workspaceKeys.alerts("inactive"))?.isInvalidated).toBe(true);
  await waitFor(() => expect(result.current.data?.[0]?.id).toBe(fixtures.valid.searchPage.items[0]!.id));
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(invoke).toHaveBeenLastCalledWith("saved_search_alerts", { request: { savedSearchId: "active", unreadOnly: false } });
});
