import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Bookmark,
  ChevronDown,
  X,
  Search,
  CircleGauge,
  FileSearch,
  GitCompareArrows,
  Maximize2,
  Minimize2,
  Plus,
  RotateCcw,
  Settings,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import type { FormEvent, KeyboardEvent } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { EmmyMascot } from "@/features/emmy/EmmyMascot";
import { EmmyTimeline } from "@/features/emmy/EmmyTimeline";
import { canReplayConversation } from "@/features/emmy/sourcePolicy";
import { EmmyModelPicker } from "@/features/emmy/EmmyModelPicker";
import { emmyConversationQueryKey, emmyConversationsQueryKey, useEmmyConfiguration } from "@/features/emmy/hooks";

import { emmyApi } from "@/lib/emmy";
import type { EmmyConversation, EmmyState, EmmyStateEvent, EmmyTurnResult, ShortlistPreview } from "@/lib/emmy";
import { getLocaleTag, t } from "@/lib/i18n";
import type { MessageKey } from "@/lib/i18n";

const starterReplies = [
  { icon: FileSearch, labelKey: "emmyPromptFind", replyKey: "emmyPromptSearchText" },
  { icon: GitCompareArrows, labelKey: "emmyPromptCompare", replyKey: "emmyStarterCompare" },
  { icon: CircleGauge, labelKey: "emmyPromptMatch", replyKey: "emmyStarterMatch" },
  { icon: Bookmark, labelKey: "emmyPromptSaved", replyKey: "emmyStarterShortlist" },
] as const satisfies ReadonlyArray<{ icon: LucideIcon; labelKey: MessageKey; replyKey: MessageKey }>;

// Temporary drafts stay local to the query client, never in settings, IPC or localStorage.
const draftsKey = ["emmy", "composer-drafts"] as const;
type Drafts = { activeId: string | null; values: Record<string, string> };

export function EmmyPanel({ onClose }: { onClose(): void }) {
  const configuration = useEmmyConfiguration();
  const customModel = Boolean(configuration.data?.customApi?.baseUrl);
  const queryClient = useQueryClient();
  const setScreen = useAppUiStore((state) => state.setScreen);
  const selectJob = useAppUiStore((state) => state.selectJob);
  const expanded = useAppUiStore((s) => s.emmyExpanded);
  const panelOpen = useAppUiStore((s) => s.emmyOpen);
  const [sendFailed, setSendFailed] = useState(false);
  const [drafts, setDrafts] = useState<Drafts>(() =>
    queryClient.getQueryData<Drafts>(draftsKey) ?? { activeId: null, values: {} },
  );
  const [activeId, setActiveId] = useState(drafts.activeId);
  const draft = drafts.values[activeId ?? "new"] ?? "";
  const [historyQuery, setHistoryQuery] = useState("");

  function setDraft(value: string): void {
    const id = activeId ?? "new";
    const values = { ...drafts.values };
    if (value) values[id] = value;
    else delete values[id];
    const next = { activeId: value ? activeId : null, values };
    setDrafts(next);
    queryClient.setQueryData(draftsKey, next);
  }
  const [optimisticText, setOptimisticText] = useState<string | null>(null);
  const [liveEvent, setLiveEvent] = useState<EmmyStateEvent | null>(null);
  const [revealMessageId, setRevealMessageId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [confirmationPending, setConfirmationPending] = useState<string | null>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const historyButtonRef = useRef<HTMLButtonElement>(null);
  const historyPopoverRef = useRef<HTMLDivElement>(null);

  const conversations = useQuery({
    enabled: configuration.data?.available === true,
    queryFn: () => emmyApi.listConversations(),
    queryKey: emmyConversationsQueryKey,
    retry: false,
    staleTime: 15_000,
  });
  const history = useMemo(() => {
    const query = historyQuery.trim().toLocaleLowerCase();
    return conversations.data?.filter((item) => item.title.toLocaleLowerCase().includes(query)) ?? [];
  }, [conversations.data, historyQuery]);
  const resolvedActiveId = activeId;
  const conversation = useQuery({
    enabled: resolvedActiveId !== null && configuration.data?.available === true,
    queryFn: () => emmyApi.loadConversation(resolvedActiveId ?? ""),
    queryKey: emmyConversationQueryKey(resolvedActiveId ?? "none"),
    retry: false,
  });

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void emmyApi
      .watchState((event) => {
        if (!disposed) setLiveEvent(event);
      })
      .then((next) => {
        if (disposed) next();
        else unlisten = next;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (liveEvent?.state !== "success" && liveEvent?.state !== "empty") return;
    const timer = window.setTimeout(() => {
      setLiveEvent({ state: "idle", tool: null, step: 0 });
    }, 1_600);
    return () => window.clearTimeout(timer);
  }, [liveEvent]);

  useEffect(() => {
    if (!historyOpen) return;
    const frame = window.requestAnimationFrame(() => {
      const popover = historyPopoverRef.current;
      const firstControl = popover?.querySelector<HTMLElement>("input, button");
      (firstControl ?? popover)?.focus();
    });
    const closeOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      setHistoryOpen(false);
      window.requestAnimationFrame(() => historyButtonRef.current?.focus());
    };
    const closeOnOutsidePointer = (event: PointerEvent) => {
      if (!(event.target instanceof Node)) return;
      if (historyPopoverRef.current?.contains(event.target)) return;
      if (historyButtonRef.current?.contains(event.target)) return;
      setHistoryOpen(false);
    };
    document.addEventListener("keydown", closeOnEscape);
    document.addEventListener("pointerdown", closeOnOutsidePointer);
    return () => {
      window.cancelAnimationFrame(frame);
      document.removeEventListener("keydown", closeOnEscape);
      document.removeEventListener("pointerdown", closeOnOutsidePointer);
    };
  }, [historyOpen]);

  const available = configuration.data?.available === true;
  useEffect(() => {
    if (available && !composerRef.current?.closest("[inert]")) composerRef.current?.focus({ preventScroll: true });
  }, [available, expanded, panelOpen]);

  const mascotState: EmmyState = !available ? "offline" : (liveEvent?.state ?? (busy ? "thinking" : "idle"));
  const stateLabel = labelForState(mascotState);
  const messages = conversation.data?.messages ?? [];
  const hasTimeline = messages.length > 0 || optimisticText !== null || busy;
  const welcome = available && !hasTimeline && !conversation.isError && !(activeId && conversation.isPending);
  const conversationTitle = useMemo(
    () => conversations.data?.find((item) => item.id === resolvedActiveId)?.title ?? t("emmyNewConversation"),
    [conversations.data, resolvedActiveId],
  );

  function updateConversationCache(result: EmmyTurnResult): void {
    queryClient.setQueryData<EmmyConversation>(emmyConversationQueryKey(result.conversationId), (current) =>
      current
        ? {
            ...current,
            messages: mergeMessages(current.messages, result.messages),
          }
        : current,
    );
  }

  async function sendText(rawText: string): Promise<void> {
    const text = rawText.trim();
    if (!available || busy || text.length === 0) return;
    setBusy(true);
    setSendFailed(false);
    setDraft("");
    setOptimisticText(text);
    setLiveEvent({ state: "thinking", tool: null, step: 0 });
    try {
      const result = await emmyApi.sendMessage({
        ...(resolvedActiveId ? { conversationId: resolvedActiveId } : {}),
        text,
      });
      setActiveId(result.conversationId);
      const latestAssistant = [...result.messages].reverse().find((message) => message.content.type === "assistant");
      setRevealMessageId(latestAssistant?.id ?? null);
      updateConversationCache(result);
      setLiveEvent({ state: result.state, tool: null, step: 0 });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: emmyConversationsQueryKey }),
        queryClient.invalidateQueries({ queryKey: emmyConversationQueryKey(result.conversationId) }),
      ]);
    } catch {
      setSendFailed(true);
      setDraft(text);
      setLiveEvent({ state: "error", tool: null, step: 0 });
    } finally {
      setOptimisticText(null);
      setBusy(false);
      requestAnimationFrame(() => composerRef.current?.focus());
    }
  }

  function submit(event: FormEvent<HTMLFormElement>): void {
    event.preventDefault();
    void sendText(draft);
  }

  function handleComposerKeyDown(event: KeyboardEvent<HTMLTextAreaElement>): void {
    if (event.key !== "Enter" || event.shiftKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    void sendText(draft);
  }

  function insertPrompt(text: string): void {
    setDraft((draft.trim() ? draft.trimEnd() + "\n" + text : text).slice(0, 4_000));
    requestAnimationFrame(() => {
      const composer = composerRef.current;
      composer?.focus();
      if (composer) composer.setSelectionRange(composer.value.length, composer.value.length);
    });
  }

  function startNewConversation(): void {
    if (busy) return;
    setHistoryOpen(false);
    setActiveId(null);
    setSendFailed(false);
    setOptimisticText(null);
    setRevealMessageId(null);
    setLiveEvent(available ? { state: "idle", tool: null, step: 0 } : null);
    setConfirmationPending(null);
    requestAnimationFrame(() => composerRef.current?.focus());
  }

  async function confirmShortlist(preview: ShortlistPreview, confirmed: boolean): Promise<void> {
    if (!resolvedActiveId || confirmationPending) return;
    setConfirmationPending(preview.confirmationId);
    try {
      const result = await emmyApi.confirmShortlist({
        conversationId: resolvedActiveId,
        confirmationId: preview.confirmationId,
        confirmed,
      });
      updateConversationCache(result);
      setLiveEvent({ state: result.state, tool: "set_shortlist", step: 0 });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: emmyConversationQueryKey(resolvedActiveId) }),
        queryClient.invalidateQueries({ queryKey: emmyConversationsQueryKey }),
        queryClient.invalidateQueries({ queryKey: ["workspace"] }),
      ]);
    } catch {
      setLiveEvent({ state: "error", tool: "set_shortlist", step: 0 });
    } finally {
      setConfirmationPending(null);
      requestAnimationFrame(() => composerRef.current?.focus());
    }
  }

  function openJob(jobId: Parameters<typeof selectJob>[0]): void {
    setScreen("search");
    selectJob(jobId);
  }

  function openSettings(): void {
    useAppUiStore.getState().openSettings("emmy");
    onClose();
  }

  return (
    <aside
      aria-label={t("emmyPanelLabel")}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || historyOpen || event.defaultPrevented || event.nativeEvent.isComposing) return;
        event.preventDefault();
        if (expanded) useAppUiStore.setState({ emmyExpanded: false });
        else onClose();
      }}
      className="emmy-panel relative flex h-full min-w-0 flex-col bg-[var(--surface)]"
      data-available={available}
    >
      <header className="emmy-header relative">
        <span className="emmy-brand">Emmy AI</span>
        <span className="action-divider" />
        {!available && <span className="emmy-connection">{t(configuration.isPending ? "aiChecking" : "aiOffline")}</span>}
        <Button
          aria-controls="emmy-history-popover"
          hidden={!available}
          aria-expanded={historyOpen}
          aria-label={t("emmyHistory")}
          className="group min-w-0 flex-1 justify-start gap-1.5 px-1.5 text-[13px] font-semibold"
          disabled={!available || busy || confirmationPending !== null}
          onClick={() => {
            setHistoryQuery("");
            setHistoryOpen((open) => !open);
          }}
          title={t("emmyHistory")}
          ref={historyButtonRef}
          type="button"
          variant="ghost"
        >
          <span className="truncate">{conversationTitle}</span>
          <ChevronDown
            aria-hidden="true"
            className="size-3.5 shrink-0 text-[var(--text-tertiary)] transition-transform duration-300 ease-[var(--ease)] group-aria-[expanded=true]:rotate-180"
          />
          <span className="sr-only">{stateLabel}</span>
        </Button>
        <Button
          aria-label={t("emmyNewConversation")}
          className="size-7 px-0"
          title={t("emmyNewConversation")}
          hidden={!available}
          disabled={!available || busy || confirmationPending !== null}
          onClick={startNewConversation}
          type="button"
          variant="ghost"
        >
          <Plus aria-hidden="true" className="size-4" />
        </Button>
        <Button
          icon
          variant="ghost"
          aria-label={t(expanded ? "dockChat" : "showChat")}
          title={t(expanded ? "dockChat" : "showChat")}
          onClick={() => useAppUiStore.setState({ emmyExpanded: !expanded })}
        >
          {expanded ? <Minimize2 aria-hidden /> : <Maximize2 aria-hidden />}
        </Button>
        <Button aria-label={t("closeEmmy")} title={t("closeEmmy")} className="size-7 px-0" onClick={onClose} type="button" variant="ghost">
          <X aria-hidden="true" className="size-4" />
        </Button>
        {historyOpen ? (
          <div
            aria-label={t("emmyRecentConversations")}
            className="emmy-history-popover absolute left-2 right-2 top-10 z-20 overflow-hidden rounded-[var(--r-3)] border border-[var(--line-strong)] bg-[var(--surface)] shadow-[var(--shadow-pop)]"
            id="emmy-history-popover"
            onBlur={(event) => {
              const next = event.relatedTarget;
              if (next instanceof Node && event.currentTarget.contains(next)) return;
              if (next === historyButtonRef.current) return;
              setHistoryOpen(false);
            }}
            ref={historyPopoverRef}
            role="region"
            tabIndex={-1}
          >
            {(conversations.data?.length ?? 0) > 3 ? (
              <label className="emmy-history-search">
                <Search aria-hidden="true" />
                <input
                  type="search"
                  aria-label={t("emmyFindChat")}
                  placeholder={t("emmyFindChat")}
                  value={historyQuery}
                  onChange={(event) => setHistoryQuery(event.currentTarget.value)}
                />
              </label>
            ) : (
              <p className="emmy-history-label">{t("emmyRecentConversations")}</p>
            )}
            <div className="emmy-history-list">
              {history.length ? (
                history.map((item) => (
                  <button
                    aria-current={item.id === resolvedActiveId ? "true" : undefined}
                    className="block w-full rounded-[var(--r-2)] px-2 py-2 text-left text-[13px] leading-4 text-[var(--text-secondary)] hover:bg-[var(--hover)] aria-[current=true]:bg-[var(--active)] aria-[current=true]:text-[var(--text)]"
                    key={item.id}
                    onClick={() => {
                      setActiveId(item.id);
                      setSendFailed(false);
                      setRevealMessageId(null);
                      setHistoryOpen(false);
                      requestAnimationFrame(() => historyButtonRef.current?.focus());
                    }}
                    type="button"
                  >
                    <span className="block truncate font-medium">{item.title}</span>
                    <span className="mt-0.5 block text-xs text-[var(--text-tertiary)]">
                      {new Intl.DateTimeFormat(getLocaleTag(), { day: "numeric", month: "short" }).format(
                        new Date(item.updatedAt),
                      )}
                    </span>
                  </button>
                ))
              ) : (
                <p className="emmy-history-label">{t(historyQuery ? "emmyNoChats" : "emmyHistoryEmpty")}</p>
              )}
            </div>
          </div>
        ) : null}
      </header>

      <div className="emmy-thread" data-welcome={welcome}>
        {configuration.isPending ? (
          <div aria-label={t("aiChecking")} className="flex min-h-0 flex-1 flex-col gap-3 p-3" role="status">
            <div className="h-20 animate-pulse rounded-[var(--r-2)] bg-[var(--surface)]" />
            <div className="h-28 animate-pulse rounded-[var(--r-2)] bg-[var(--surface)]" />
          </div>
        ) : !available ? (
          <OfflineState onSettings={openSettings} />
        ) : conversation.isError ? (
          <div className="grid min-h-0 flex-1 place-items-center p-6 text-center">
            <div>
              <EmmyMascot className="mx-auto size-24" state="error" />
              <p className="mt-3 text-sm font-semibold">{t("emmyConversationError")}</p>
              <Button className="mt-3" onClick={() => void conversation.refetch()} type="button" variant="default">
                <RotateCcw aria-hidden="true" className="size-4" />
                {t("profileRetry")}
              </Button>
            </div>
          </div>
        ) : conversation.isPending && resolvedActiveId ? (
          <div aria-label={t("emmyConversationLoading")} className="flex min-h-0 flex-1 flex-col gap-3 p-3" role="status">
            <div className="ml-auto h-12 w-3/4 animate-pulse rounded-[var(--r-2)] bg-[var(--surface)]" />
            <div className="h-20 w-5/6 animate-pulse rounded-[var(--r-2)] bg-[var(--surface)]" />
          </div>
        ) : hasTimeline ? (
          <EmmyTimeline
            key={resolvedActiveId ?? "new"}
            confirmationPending={confirmationPending}
            liveEvent={busy ? liveEvent : null}
            messages={messages}
            onConfirm={(preview, confirmed) => void confirmShortlist(preview, confirmed)}
            onOpenJob={openJob}
            onQuickReply={(reply) => draft.trim() ? insertPrompt(reply) : void sendText(reply)}
            onRevealComplete={(messageId) => {
              setRevealMessageId((current) => (current === messageId ? null : current));
            }}
            optimisticText={optimisticText}
            revealMessageId={revealMessageId}
          />
        ) : (
          <div className="emmy-welcome">
            <EmmyMascot className="emmy-welcome-mascot" interactive state="idle" trackPointer />
            <h2 className="emmy-welcome-title">{t("emmyWelcomeTitle")}</h2>
          </div>
        )}

        <form className="emmy-form" onSubmit={submit} hidden={!available}>
          {!canReplayConversation(messages) && (
            <p className="mb-2 text-xs text-[var(--text-secondary)]" role="status">
              {getLocaleTag().startsWith("ru")
                ? "История остаётся на устройстве. Emmy увидит только новое сообщение. Для диалога с памятью начните новый чат."
                : "History stays on this device. Emmy sees only the new message. Start a new chat to use memory."}
            </p>
          )}
          {sendFailed && (
            <p className="field-error mb-2" role="alert">
              {t("sendFailed")}
            </p>
          )}
          <div className="emmy-composer-shell">
            <label className="sr-only" htmlFor="emmy-composer">
              {available ? t("emmyInputPlaceholder") : t("emmyUnavailable")}
            </label>
            <textarea
              aria-label={available ? t("emmyInputPlaceholder") : t("emmyUnavailable")}
              className="block max-h-32 min-h-8 min-w-0 flex-1 resize-none overflow-y-auto bg-transparent px-0.5 py-1.5 text-[13px] leading-5 text-[var(--text)] outline-none placeholder:text-[var(--text-placeholder)] disabled:text-[var(--text-disabled)]"
              disabled={!available || busy}
              id="emmy-composer"
              maxLength={4_000}
              onBlur={() => {
                if (available && !busy) setLiveEvent({ state: "idle", tool: null, step: 0 });
              }}
              onChange={(event) => setDraft(event.currentTarget.value)}
              onFocus={() => {
                if (available && !busy) setLiveEvent({ state: "listening", tool: null, step: 0 });
              }}
              onKeyDown={handleComposerKeyDown}
              placeholder={available ? t("emmyInputPlaceholder") : t("emmyOfflineInputPlaceholder")}
              ref={composerRef}
              rows={1}
              value={draft}
            />
            <div className="composer-controls">
              {available && customModel && !busy && draft.length < 3_500 ? (
                <EmmyModelPicker disabled={confirmationPending !== null} />
              ) : (
                <span className="composer-hint">
                  {draft.length >= 3_500 ? draft.length + " / 4 000" : busy ? t("emmyWorking") : available ? t("composerHint") : t("aiOffline")}
                </span>
              )}
              <button
                aria-label={busy ? t("emmyWorking") : t("emmySend")}
                className="emmy-send-button group grid size-8 shrink-0 place-items-center rounded-[var(--r-2)] border border-[var(--text)] bg-[var(--text)] text-[var(--bg)] transition-[transform,opacity,background-color,border-color,box-shadow] duration-300 ease-[var(--ease)] active:scale-[0.96] hover:opacity-90 disabled:border-[var(--line)] disabled:bg-[var(--surface-3)] disabled:text-[var(--text-disabled)] disabled:active:scale-100"
                disabled={!available || busy || draft.trim().length === 0}
                type="submit"
              >
                <svg aria-hidden="true" className="size-4" fill="none" viewBox="0 0 20 20">
                  <path
                    d="M4 10 10 4l6 6M10 5v11"
                    stroke="currentColor"
                    strokeLinecap="square"
                    strokeLinejoin="miter"
                    strokeWidth="1.6"
                  />
                </svg>
              </button>
            </div>
          </div>
        </form>
        {welcome && <StarterReplies onReply={insertPrompt} />}
      </div>
    </aside>
  );
}

function OfflineState({ onSettings }: { onSettings(): void }) {
  return (
    <div className="emmy-offline">
      <EmmyMascot className="size-36" interactive state="offline" trackPointer />
      <h2 className="mt-3 max-w-64 text-[21px] font-bold leading-7 tracking-[-0.025em]">{t("emmyOfflineTitle")}</h2>
      <p className="mt-2 max-w-72 text-[13px] leading-5 text-[var(--text-secondary)]">{t("emmyOfflineDescription")}</p>
      <Button className="mt-4 self-start" onClick={onSettings} type="button" variant="default">
        <Settings aria-hidden="true" className="size-4" />
        {t("emmyConfigureProviders")}
      </Button>
    </div>
  );
}

function StarterReplies({ onReply }: { onReply(reply: string): void }) {
  return (
    <div aria-label={t("emmyWelcomeTitle")} className="emmy-starter-list" role="group">
      {starterReplies.map(({ icon: Icon, labelKey, replyKey }) => (
        <button
          className="emmy-starter-row"
          key={replyKey}
          onClick={() => onReply(t(replyKey))}
          title={t(replyKey)}
          type="button"
        >
          <Icon aria-hidden="true" />
          {t(labelKey)}
        </button>
      ))}
    </div>
  );
}

function mergeMessages(
  current: EmmyConversation["messages"],
  incoming: EmmyTurnResult["messages"],
): EmmyConversation["messages"] {
  const byId = new Map(current.map((message) => [message.id, message]));
  for (const message of incoming) byId.set(message.id, message);
  return [...byId.values()].sort((left, right) => left.createdAt.localeCompare(right.createdAt));
}

function labelForState(state: EmmyState): string {
  switch (state) {
    case "idle":
      return t("emmyStateIdle");
    case "listening":
      return t("emmyStateListening");
    case "thinking":
      return t("emmyStateThinking");
    case "searching":
      return t("emmyStateSearching");
    case "success":
      return t("emmyStateSuccess");
    case "empty":
      return t("emmyStateEmpty");
    case "error":
      return t("emmyStateError");
    case "offline":
      return t("aiOffline");
  }
}
