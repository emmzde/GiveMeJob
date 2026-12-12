import { QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createAppQueryClient } from "@/app/queryClient";
import { EmmyModelPicker } from "@/features/emmy/EmmyModelPicker";
import { t } from "@/lib/i18n";

const setCustomApi = vi.fn(async (input: { model: string }) => ({
  available: true,
  providers: [],
  customApi: { baseUrl: "https://api.example.test/v1", model: input.model, keyConfigured: true },
}));

vi.mock("@/lib/emmy", () => ({ emmyApi: { setCustomApi: (input: { model: string }) => setCustomApi(input) } }));

vi.mock("@/features/emmy/hooks", () => ({
  emmyConfigurationQueryKey: ["emmy", "configuration"],
  useEmmyConfiguration: () => ({
    data: {
      available: true,
      providers: [],
      customApi: { baseUrl: "https://api.example.test/v1", model: "model-b", keyConfigured: true },
    },
    isPending: false,
  }),
  useEmmyCustomModels: () => ({ data: ["model-a", "model-c"], isError: false }),
}));

describe("EmmyModelPicker", () => {
  it("lists endpoint models, keeps the current one and switches without touching the key", async () => {
    render(
      <QueryClientProvider client={createAppQueryClient()}>
        <EmmyModelPicker disabled={false} />
      </QueryClientProvider>,
    );
    const picker = screen.getByLabelText(t("emmyModel"));
    expect(picker).toHaveValue("model-b");
    expect([...(picker as HTMLSelectElement).options].map((option) => option.value)).toEqual([
      "model-b",
      "model-a",
      "model-c",
    ]);

    fireEvent.change(picker, { target: { value: "model-c" } });
    await waitFor(() =>
      expect(setCustomApi).toHaveBeenCalledWith({
        baseUrl: "https://api.example.test/v1",
        model: "model-c",
        key: "",
        replaceKey: false,
      }),
    );
  });
});
