import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { EmmyTimeline } from "@/features/emmy/EmmyTimeline";
import { localListingNotice } from "@/features/emmy/sourcePolicy";
import { matchCopy } from "@/features/match/matchCopy";
import { jobIdSchema } from "@/lib/catalog";
import { t } from "@/lib/i18n";
import type { EmmyMessage } from "@/lib/emmy";

const assistantMessage: EmmyMessage = {
  content: {
    comparison: null,
    jobCards: [],
    quickReplies: [],
    text: "Нашла подходящие вакансии и собрала короткое сравнение.",
    type: "assistant",
  },
  conversationId: "a".repeat(32),
  createdAt: "2026-08-03T10:00:01Z",
  id: "b".repeat(32),
  role: "assistant",
};

const handlers = {
  confirmationPending: null,
  onConfirm: () => undefined,
  onOpenJob: () => undefined,
  onQuickReply: () => undefined,
};

describe("EmmyTimeline", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it.each([null, 0])("distinguishes unknown evidence from a genuine zero: role=%s", (role) => {
    const jobId = jobIdSchema.parse("42");
    const message: EmmyMessage = {
      ...assistantMessage,
      role: "tool",
      content: {
        type: "tool",
        call: { name: "get_match_breakdown", args: { jobId } },
        result: {
          type: "get_match_breakdown",
          jobId,
          breakdown: {
            score: 0,
            components: { skills: null, role, seniority: null, location: null, salary: null },
            strengths: [],
            gaps: [],
            skills: { matched: [], missing: [], matchedSoft: [], missingSoft: [] },
            constraints: [],
            confidence: "low",
          },
        },
      },
    };
    const { container } = render(
      <EmmyTimeline
        {...handlers}
        liveEvent={null}
        messages={[message]}
        onRevealComplete={() => undefined}
        optimisticText={null}
        revealMessageId={null}
      />,
    );
    expect(container.textContent).toContain(role === null ? matchCopy().noData : "0%");
    expect(container.textContent).not.toContain(role === null ? "0%" : matchCopy().noData);
  });

  it.each([undefined, "himalayas", "jobicy", "jobtech"])("protects old suggestions with provenance %s", (source) => {
    const jobId = jobIdSchema.parse("42");
    const tool: EmmyMessage = {
      ...assistantMessage,
      id: "e".repeat(32),
      role: "tool",
      content: {
        type: "tool",
        call: { name: "get_match_breakdown", args: { jobId } },
        result: { type: "get_match_breakdown", jobId, source, breakdown: null },
      },
    };
    const reply: EmmyMessage = {
      ...assistantMessage,
      content: { type: "assistant", text: "Old answer", jobCards: [], quickReplies: ["Continue"], comparison: null },
    };
    render(
      <EmmyTimeline
        {...handlers}
        liveEvent={null}
        messages={[tool, reply]}
        onRevealComplete={() => undefined}
        optimisticText={null}
        revealMessageId={null}
      />,
    );
    expect(screen.getByText("Old answer")).toBeVisible();
    expect(!!screen.queryByText("Continue")).toBe(source === "jobicy" || source === "jobtech");
  });

  it("explains why a listing cannot be sent to Emmy", () => {
    const notice: EmmyMessage = {
      ...assistantMessage,
      content: { type: "notice", error: { code: "source_restricted" } },
    };
    render(
      <EmmyTimeline
        {...handlers}
        liveEvent={null}
        messages={[notice]}
        onRevealComplete={() => undefined}
        optimisticText={null}
        revealMessageId={null}
      />,
    );
    expect(screen.getByText(localListingNotice())).toBeVisible();
  });

  it("reveals only the selected new assistant response progressively", () => {
    vi.useFakeTimers();
    const onRevealComplete = vi.fn();
    const { container } = render(
      <EmmyTimeline
        {...handlers}
        liveEvent={null}
        messages={[assistantMessage]}
        onRevealComplete={onRevealComplete}
        optimisticText={null}
        revealMessageId={assistantMessage.id}
      />,
    );

    const copy = container.querySelector<HTMLElement>("[data-streaming='true']");
    expect(copy).not.toBeNull();
    expect(copy?.textContent).toBe("");

    act(() => vi.advanceTimersByTime(72));
    expect(copy?.textContent?.length).toBeGreaterThan(0);
    expect(copy?.textContent).not.toBe(assistantMessage.content.type === "assistant" ? assistantMessage.content.text : "");

    act(() => vi.advanceTimersByTime(5_000));
    expect(copy?.textContent).toBe(assistantMessage.content.type === "assistant" ? assistantMessage.content.text : "");
    expect(onRevealComplete).toHaveBeenCalledOnce();
  });

  it("renders history immediately and uses the monochrome SVG while waiting", () => {
    const { container } = render(
      <EmmyTimeline
        {...handlers}
        liveEvent={{ state: "thinking", step: 0, tool: null }}
        messages={[assistantMessage]}
        onRevealComplete={() => undefined}
        optimisticText={null}
        revealMessageId={null}
      />,
    );

    expect(container.querySelector("[data-streaming='false']")?.textContent).toContain("Нашла подходящие вакансии");
    expect(container.querySelector(".emmy-thinking-spark")).not.toBeNull();
    expect(container.querySelector(".lucide-sparkles")).toBeNull();
  });

  it("copies only the chosen answer and exposes clipboard failures", async () => {
    const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error("denied"));
    const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    try {
      render(
        <EmmyTimeline
          {...handlers}
          liveEvent={null}
          messages={[assistantMessage]}
          onRevealComplete={() => undefined}
          optimisticText={null}
          revealMessageId={null}
        />,
      );
      expect(writeText).not.toHaveBeenCalled();
      fireEvent.click(screen.getByRole("button", { name: t("emmyCopy") }));
      expect(await screen.findByRole("button", { name: t("emmyCopied") })).toBeVisible();
      expect(writeText).toHaveBeenCalledWith(assistantMessage.content.type === "assistant" ? assistantMessage.content.text : "");
      fireEvent.click(screen.getByRole("button", { name: t("emmyCopied") }));
      await waitFor(() => expect(screen.getByRole("button", { name: t("emmyCopyError") })).toBeVisible());
    } finally {
      if (original) Object.defineProperty(navigator, "clipboard", original);
      else Reflect.deleteProperty(navigator, "clipboard");
    }
  });
});
