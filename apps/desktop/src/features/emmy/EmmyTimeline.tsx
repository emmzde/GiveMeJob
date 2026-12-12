import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, Bookmark, Check, CircleAlert, Clock3, Copy, FileSearch, GitCompareArrows, Search, Sparkles, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { EmmyComparisonTable } from "@/features/emmy/EmmyComparisonTable";
import { EmmyJobCard } from "@/features/emmy/EmmyJobCard";
import { EmmyAvatar } from "@/features/emmy/EmmyAvatar";
import { canReplayConversation, localListingNotice } from "@/features/emmy/sourcePolicy";
import { matchCopy } from "@/features/match/matchCopy";
import { hasEvidence } from "@/features/match/matchPresentation";
import type { JobId } from "@/lib/catalog";
import type { EmmyMessage, EmmyStateEvent, EmmyToolCall, EmmyToolResult, LlmError, ShortlistPreview } from "@/lib/emmy";
import { t } from "@/lib/i18n";

type TimelineItem =
  | { kind: "message"; key: string; message: EmmyMessage }
  | { kind: "optimistic"; key: "optimistic"; text: string }
  | { kind: "live"; key: "live"; event: EmmyStateEvent };

interface EmmyTimelineProps {
  messages: readonly EmmyMessage[];
  optimisticText: string | null;
  liveEvent: EmmyStateEvent | null;
  revealMessageId: string | null;
  confirmationPending: string | null;
  onConfirm(preview: ShortlistPreview, confirmed: boolean): void;
  onOpenJob(jobId: JobId): void;
  onQuickReply(text: string): void;
  onRevealComplete(messageId: string): void;
}

export function EmmyTimeline(props: EmmyTimelineProps) {
  const items = useMemo<TimelineItem[]>(() => {
    // Never turn an old, locally archived answer into a one-click cloud prompt.
    const replay = canReplayConversation(props.messages);
    const timeline: TimelineItem[] = props.messages.map((message) => ({
      kind: "message" as const,
      key: message.id,
      message: !replay && message.content.type === "assistant"
        ? { ...message, content: { ...message.content, quickReplies: [] } }
        : message,
    }));
    if (props.optimisticText) {
      timeline.push({ kind: "optimistic", key: "optimistic", text: props.optimisticText });
    }
    if (props.liveEvent && (props.liveEvent.state === "thinking" || props.liveEvent.state === "searching")) {
      timeline.push({ kind: "live", key: "live", event: props.liveEvent });
    }
    return timeline;
  }, [props.liveEvent, props.messages, props.optimisticText]);

  const shared = {
    confirmationPending: props.confirmationPending,
    onConfirm: props.onConfirm,
    onOpenJob: props.onOpenJob,
    onQuickReply: props.onQuickReply,
    onRevealComplete: props.onRevealComplete,
    revealMessageId: props.revealMessageId,
  };
  return (
    <div className="emmy-scroll-frame">
      {items.length > 50 ? (
        <VirtualTimeline items={items} {...shared} />
      ) : (
        <SimpleTimeline items={items} {...shared} />
      )}
    </div>
  );
}

type TimelineRenderProps = Pick<
  EmmyTimelineProps,
  "confirmationPending" | "onConfirm" | "onOpenJob" | "onQuickReply" | "onRevealComplete" | "revealMessageId"
>;

// Follow incoming content, including attachments that resize after the first paint.
// Once the reader scrolls up, never pull them away from what they are reading.
function useFollowLatest(items: TimelineItem[]) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  const lastTop = useRef(0);
  const [away, setAway] = useState(false);
  const sending = items.some((item) => item.kind === "optimistic");

  function goToEnd(): void {
    const viewport = viewportRef.current;
    if (!viewport) return;
    viewport.scrollTo({ top: viewport.scrollHeight });
    lastTop.current = viewport.scrollTop;
  }

  useLayoutEffect(() => {
    if (sending) following.current = true;
    if (following.current) goToEnd();
  }, [items.length, sending]);

  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) return;
    const track = () => {
      const atEnd = viewport.scrollHeight - viewport.clientHeight - viewport.scrollTop < 36;
      // A resize can queue a scroll event before its observer fires. Only an upward
      // scroll can opt out of following; extra height alone is not a user gesture.
      if (atEnd || viewport.scrollTop < lastTop.current - 1) following.current = atEnd;
      lastTop.current = viewport.scrollTop;
      setAway(!following.current);
    };
    const observer = new ResizeObserver(() => {
      if (following.current) goToEnd();
      else track();
    });
    observer.observe(viewport);
    if (viewport.firstElementChild) observer.observe(viewport.firstElementChild);
    viewport.addEventListener("scroll", track, { passive: true });
    return () => {
      viewport.removeEventListener("scroll", track);
      observer.disconnect();
    };
  }, []);

  const jump = away && !sending ? (
    <button
      aria-label={t("emmyScrollBottom")}
      className="emmy-jump"
      title={t("emmyScrollBottom")}
      onClick={() => {
        following.current = true;
        setAway(false);
        goToEnd();
      }}
      type="button"
    >
      <ArrowDown aria-hidden="true" />
    </button>
  ) : null;
  return { viewportRef, following, jump };
}

function SimpleTimeline({ items, ...props }: { items: TimelineItem[] } & TimelineRenderProps) {
  const { viewportRef, jump } = useFollowLatest(items);
  return (
    <>
      <div
        aria-live="polite"
        aria-relevant="additions text"
        className="scroll-region min-h-0 flex-1 overflow-y-auto px-3 py-4"
        ref={viewportRef}
        role="log"
      >
        <div className="space-y-4">
          {items.map((item) => (
            <TimelineItemView item={item} key={item.key} {...props} />
          ))}
        </div>
      </div>
      {jump}
    </>
  );
}

function VirtualTimeline({ items, ...props }: { items: TimelineItem[] } & TimelineRenderProps) {
  const { viewportRef, following, jump } = useFollowLatest(items);
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: items.length,
    estimateSize: () => 132,
    getScrollElement: () => viewportRef.current,
    overscan: 6,
  });
  useEffect(() => {
    if (following.current) virtualizer.scrollToIndex(items.length - 1, { align: "end" });
  }, [items.length, virtualizer, following]);
  return (
    <>
      <div
        aria-live="polite"
        aria-relevant="additions text"
        className="scroll-region min-h-0 flex-1 overflow-y-auto px-3"
        ref={viewportRef}
        role="log"
      >
        <div className="relative w-full" style={{ height: virtualizer.getTotalSize() }}>
          {virtualizer.getVirtualItems().map((virtualItem) => {
            const item = items[virtualItem.index];
            if (!item) return null;
            return (
              <div
                className="absolute left-0 top-0 w-full py-2"
                data-index={virtualItem.index}
                key={item.key}
                ref={virtualizer.measureElement}
                style={{ transform: `translateY(${virtualItem.start}px)` }}
              >
                <TimelineItemView item={item} {...props} />
              </div>
            );
          })}
        </div>
      </div>
      {jump}
    </>
  );
}

function TimelineItemView({
  confirmationPending,
  item,
  onConfirm,
  onOpenJob,
  onQuickReply,
  onRevealComplete,
  revealMessageId,
}: { item: TimelineItem } & TimelineRenderProps) {
  if (item.kind === "optimistic") return <UserBubble text={item.text} />;
  if (item.kind === "live") return <LiveActivity event={item.event} />;
  const { message } = item;
  switch (message.content.type) {
    case "user":
      return <UserBubble text={message.content.text} />;
    case "notice":
      return <Notice error={message.content.error} />;
    case "tool":
      return (
        <ToolActivity
          busy={
            message.content.result.type === "set_shortlist" &&
            confirmationPending === message.content.result.preview.confirmationId
          }
          call={message.content.call}
          onConfirm={onConfirm}
          result={message.content.result}
        />
      );
    case "assistant":
      return (
        <AssistantMessage
          content={message.content}
          onComplete={() => onRevealComplete(message.id)}
          onOpenJob={onOpenJob}
          onQuickReply={onQuickReply}
          revealing={message.id === revealMessageId}
        />
      );
  }
}

type AssistantContent = Extract<EmmyMessage["content"], { type: "assistant" }>;

function AssistantMessage({
  content,
  onComplete,
  onOpenJob,
  onQuickReply,
  revealing,
}: {
  content: AssistantContent;
  onComplete(): void;
  onOpenJob(jobId: JobId): void;
  onQuickReply(text: string): void;
  revealing: boolean;
}) {
  return (
    <div className="emmy-response flex items-start gap-2">
      <EmmyAvatar className="mt-0.5 size-8 shrink-0" state={revealing ? "thinking" : "idle"} />
      <div className="min-w-0 flex-1">
        <StreamingCopy
          active={revealing}
          key={revealing ? "streaming" : "complete"}
          onComplete={onComplete}
          text={content.text}
        />
        {!revealing ? (
          <div className="emmy-answer-attachments">
            {content.jobCards.length > 0 ? (
              <div className="mt-2 border-y border-[var(--line)]">
                {content.jobCards.map((job) => (
                  <EmmyJobCard job={job} key={job.id} onOpen={() => onOpenJob(job.id)} />
                ))}
              </div>
            ) : null}
            {content.comparison ? <EmmyComparisonTable comparison={content.comparison} onOpen={onOpenJob} /> : null}
            {content.text.trim() && <CopyResponse text={content.text} />}
            {content.quickReplies.length > 0 ? (
              <div className="mt-2 flex flex-wrap gap-1.5" role="group" aria-label={t("emmyQuickReplies")}>
                {content.quickReplies.map((reply) => (
                  <button
                    className="rounded-[var(--r-2)] border border-[var(--line)] bg-[var(--bg)] px-2.5 py-1.5 text-left text-xs leading-4 text-[var(--text-secondary)] hover:border-[var(--line-strong)] hover:text-[var(--text)]"
                    key={reply}
                    onClick={() => onQuickReply(reply)}
                    type="button"
                  >
                    {reply}
                  </button>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}
      </div>
    </div>
  );
}

function CopyResponse({ text }: { text: string }) {
  const [status, setStatus] = useState<"emmyCopy" | "emmyCopied" | "emmyCopyError">("emmyCopy");

  useEffect(() => {
    if (status === "emmyCopy") return;
    const timer = window.setTimeout(() => setStatus("emmyCopy"), 1_800);
    return () => window.clearTimeout(timer);
  }, [status]);

  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      setStatus("emmyCopied");
    } catch {
      setStatus("emmyCopyError");
    }
  }

  return (
    <button
      type="button"
      className="emmy-copy"
      aria-label={t(status)}
      title={t(status)}
      onClick={() => void copy()}
    >
      {status === "emmyCopied" ? <Check aria-hidden="true" /> : <Copy aria-hidden="true" />}
      <span aria-live="polite">{status !== "emmyCopy" ? t(status) : null}</span>
    </button>
  );
}

function StreamingCopy({ active, onComplete, text }: { active: boolean; onComplete(): void; text: string }) {
  const characters = useMemo(() => active && text.length <= 1_000 ? Array.from(text) : [], [active, text]);
  const [visibleCount, setVisibleCount] = useState(0);
  const onCompleteRef = useRef(onComplete);

  useEffect(() => {
    onCompleteRef.current = onComplete;
  }, [onComplete]);

  useEffect(() => {
    if (!active) return;

    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches || characters.length === 0) {
      const completion = window.setTimeout(() => {
        setVisibleCount(characters.length);
        onCompleteRef.current();
      }, 0);
      return () => window.clearTimeout(completion);
    }

    let shown = 0;
    const chunkSize = Math.max(1, Math.ceil(characters.length / 11));
    const interval = window.setInterval(() => {
      shown = Math.min(characters.length, shown + chunkSize);
      setVisibleCount(shown);
      if (shown < characters.length) return;
      window.clearInterval(interval);
      onCompleteRef.current();
    }, 16);

    return () => window.clearInterval(interval);
  }, [active, characters.length]);

  return (
    <article
      aria-busy={active}
      aria-label={text}
      className="whitespace-pre-wrap break-words text-[13px] leading-[1.55] text-[var(--text)]"
      data-streaming={active}
    >
      <span aria-hidden="true" className={active ? "emmy-streaming-copy" : undefined}>
        {characters.length ? characters.slice(0, visibleCount).join("") : text}
      </span>
    </article>
  );
}

function UserBubble({ text }: { text: string }) {
  return (
    <div className="flex justify-end">
      <p className="emmy-question">{text}</p>
    </div>
  );
}

function Notice({ error }: { error: LlmError }) {
  return (
    <div
      className="flex items-start gap-2 rounded-[var(--r-2)] border border-[var(--line)] bg-[var(--warn-soft)] p-2.5 text-[13px] leading-[1.55] text-[var(--warn)]"
      role="status"
    >
      <CircleAlert aria-hidden="true" className="mt-0.5 size-3.5 shrink-0" />
      <span>{errorLabel(error)}</span>
    </div>
  );
}

function LiveActivity({ event }: { event: EmmyStateEvent }) {
  const label = event.tool ? toolLabel(event.tool) : t("emmyThinking");
  return (
    <div className="emmy-live-activity" data-searching={event.state === "searching"} role="status">
      <ThinkingSpark />
      <span className="emmy-shimmer-text">{label}</span>
    </div>
  );
}

/** Eight-ray spark: rotates in eased steps while its rays breathe in sequence. */
function ThinkingSpark() {
  return (
    <svg aria-hidden="true" className="emmy-thinking-spark" fill="none" viewBox="0 0 24 24">
      <defs>
        <linearGradient gradientUnits="userSpaceOnUse" id="emmy-spark-gradient" x1="4" x2="20" y1="20" y2="4">
          <stop offset="0" stopColor="#5EEAD4" />
          <stop offset="0.55" stopColor="#8B9CFF" />
          <stop offset="1" stopColor="#C084FC" />
        </linearGradient>
      </defs>
      <g className="emmy-spark-rotor" stroke="url(#emmy-spark-gradient)" strokeLinecap="round" strokeWidth="2.4">
        {Array.from({ length: 8 }, (_, index) => (
          <line
            className="emmy-spark-ray"
            key={index}
            style={{ "--ray": index } as React.CSSProperties}
            transform={`rotate(${index * 45} 12 12)`}
            x1="12"
            x2="12"
            y1={index % 2 === 0 ? 2.5 : 5.2}
            y2="9.2"
          />
        ))}
      </g>
    </svg>
  );
}

function ToolActivity({
  busy,
  call,
  onConfirm,
  result,
}: {
  busy: boolean;
  call: EmmyToolCall;
  onConfirm(preview: ShortlistPreview, confirmed: boolean): void;
  result: EmmyToolResult;
}) {
  const preview = result.type === "set_shortlist" ? result.preview : null;
  return (
    <div className="rounded-[var(--r-2)] border border-[var(--line)] bg-[var(--surface)] p-2.5">
      <div className="flex items-center gap-2 text-xs leading-4 text-[var(--text-secondary)]">
        <ToolGlyph name={call.name} />
        <span className="font-medium">{toolLabel(call.name)}</span>
        {preview?.status === "pending" ? (
          <Clock3 aria-hidden="true" className="ml-auto size-3.5 text-[var(--text-tertiary)]" />
        ) : preview?.status === "cancelled" ? (
          <X aria-hidden="true" className="ml-auto size-3.5 text-[var(--text-tertiary)]" />
        ) : (
          <Check aria-hidden="true" className="ml-auto size-3.5 text-[var(--good)]" />
        )}
      </div>
      <p className="mt-1 text-xs leading-4 text-[var(--text-tertiary)]">{toolResultLabel(result)}</p>
      {preview ? (
        <div className="mt-2 border-t border-[var(--line)] pt-2">
          <p className="text-[13px] font-medium leading-5 text-[var(--text)]">{preview.job.title}</p>
          <p className="mt-0.5 text-xs leading-4 text-[var(--text-tertiary)]">
            {preview.job.company} · <SourceCredit source={preview.job.source} jobId={preview.job.id} attribution={preview.job.attribution} />
          </p>
          {preview.status === "pending" ? (
            <div className="mt-2 flex gap-2">
              <Button
                className="h-7 px-2 text-xs"
                disabled={busy}
                onClick={() => onConfirm(preview, true)}
                type="button"
                variant="primary"
              >
                {preview.saved ? t("emmyConfirmSave") : t("emmyConfirmRemove")}
              </Button>
              <Button
                className="h-7 px-2 text-xs"
                disabled={busy}
                onClick={() => onConfirm(preview, false)}
                type="button"
                variant="ghost"
              >
                {t("cancel")}
              </Button>
            </div>
          ) : (
            <p className="mt-2 flex items-center gap-1 text-xs text-[var(--text-secondary)]" role="status">
              {preview.status === "confirmed" ? (
                <Check aria-hidden="true" className="size-3 text-[var(--good)]" />
              ) : (
                <X aria-hidden="true" className="size-3" />
              )}
              {preview.status === "confirmed" ? t("emmyConfirmationDone") : t("emmyConfirmationCancelled")}
            </p>
          )}
        </div>
      ) : null}
    </div>
  );
}

function ToolGlyph({ name }: { name: EmmyToolCall["name"] }) {
  switch (name) {
    case "search_jobs":
      return <Search aria-hidden="true" className="size-3.5 text-[var(--text-tertiary)]" />;
    case "get_job":
      return <FileSearch aria-hidden="true" className="size-3.5 text-[var(--text-tertiary)]" />;
    case "compare_jobs":
      return <GitCompareArrows aria-hidden="true" className="size-3.5 text-[var(--text-tertiary)]" />;
    case "get_match_breakdown":
      return <Sparkles aria-hidden="true" className="size-3.5 text-[var(--text-tertiary)]" />;
    case "set_shortlist":
      return <Bookmark aria-hidden="true" className="size-3.5 text-[var(--text-tertiary)]" />;
  }
}

function toolLabel(name: EmmyToolCall["name"]): string {
  switch (name) {
    case "search_jobs":
      return t("emmyToolSearch");
    case "get_job":
      return t("emmyToolGetJob");
    case "compare_jobs":
      return t("emmyToolCompare");
    case "get_match_breakdown":
      return t("emmyToolMatch");
    case "set_shortlist":
      return t("emmyToolShortlist");
  }
}

function toolResultLabel(result: EmmyToolResult): string {
  switch (result.type) {
    case "search_jobs":
      return `${result.items.length} ${t("resultsFound")}`;
    case "get_job":
      return t("emmyToolJobLoaded");
    case "compare_jobs":
      return `${t("emmyToolCompared")} ${result.comparison.rows.length}`;
    case "get_match_breakdown":
      if (result.breakdown && !hasEvidence(result.breakdown)) return matchCopy().noData;
      return result.breakdown ? `${result.breakdown.score}% ${t("matchLabel")}` : t("matchUnavailable");
    case "set_shortlist":
      return result.preview.saved ? t("emmyShortlistPreviewSave") : t("emmyShortlistPreviewRemove");
  }
}

function errorLabel(error: LlmError): string {
  switch (error.code) {
    case "rate_limit":
      return t("emmyErrorRateLimit");
    case "timeout":
      return t("emmyErrorTimeout");
    case "transport":
      return t("emmyErrorTransport");
    case "schema":
      return t("emmyErrorSchema");
    case "unavailable":
      return t("emmyErrorUnavailable");
    case "tool_limit":
      return t("emmyErrorToolLimit");
    case "source_restricted":
      return localListingNotice();
    case "invalid_request":
      return t("emmyErrorInvalidRequest");
    case "local":
      return t("emmyErrorLocal");
  }
}
