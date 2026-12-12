import {
  Archive, ArrowRightLeft, BellRing, CalendarClock, ChevronDown, ChevronLeft, ChevronRight,
  KanbanSquare, MapPin, Plus, Search, StickyNote,
} from "lucide-react";
import { lazy, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { DragEvent, KeyboardEvent, RefObject } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { SourceCredit } from "@/components/SourceCredit";
import { Button } from "@/components/ui/button";
import { DataTable } from "@/components/ui/data-table";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState, Kbd, Segmented, Tabs } from "@/components/ui/controls";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { useApplications, useUpdateApplication } from "@/features/board/hooks";
import { NewApplicationDialog } from "@/features/board/NewApplicationDialog";
import { stageLabel } from "@/features/board/stages";
import { normalizeJobTitle } from "@/features/feed/jobPresentation";
import { formatDateTime, formatRelative, formatShortDate } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { isEditableTarget, shortcutKey } from "@/lib/keyboard";
import { providerSite } from "@/lib/support";
import { STAGES } from "@/lib/workspace";
import type { Application, Stage } from "@/lib/workspace";
import "./application-source.css";

const StatsView = lazy(() => import("@/features/board/StatsView").then((module) => ({ default: module.StatsView })));

type View = "board" | "table" | "stats";

type MoveStage = (application: Application, stage: Stage) => void;

function BoardScrollControls({ board }: { board: RefObject<HTMLDivElement | null> }) {
  const [canGoBack, setCanGoBack] = useState(false);
  const [canGoForward, setCanGoForward] = useState(false);
  useEffect(() => {
    const node = board.current;
    if (!node) return;
    const update = () => {
      setCanGoBack(node.scrollLeft > 1);
      setCanGoForward(node.scrollLeft + node.clientWidth < node.scrollWidth - 1);
    };
    const observer = new ResizeObserver(update);
    observer.observe(node);
    node.addEventListener("scroll", update, { passive: true });
    update();
    return () => {
      observer.disconnect();
      node.removeEventListener("scroll", update);
    };
  }, [board]);

  function scroll(direction: number) {
    const node = board.current;
    if (!node) return;
    const [first, second] = node.querySelectorAll<HTMLElement>(".board-column");
    if (first && second) node.scrollBy({ left: direction * (second.offsetLeft - first.offsetLeft) });
  }

  if (!canGoBack && !canGoForward) return null;
  return (
    <div className="board-scroll-controls">
      <Button icon size="sm" disabled={!canGoBack} onClick={() => scroll(-1)} aria-label={t("boardPreviousStage")}>
        <ChevronLeft />
      </Button>
      <Button icon size="sm" disabled={!canGoForward} onClick={() => scroll(1)} aria-label={t("boardNextStage")}>
        <ChevronRight />
      </Button>
    </div>
  );
}

function StagePicker({
  item,
  onChange,
  compact,
}: {
  item: Application;
  onChange: MoveStage;
  compact?: boolean;
}) {
  return (
    <label className="stage-picker" title={t("shortcutMoveStage")}>
      {compact ? (
        <ArrowRightLeft aria-hidden />
      ) : (
        <>
          <span className="stage-dot" data-stage={item.stage} aria-hidden />
          {stageLabel(item.stage)}
          <ChevronDown aria-hidden />
        </>
      )}
      <select
        aria-label={`${t("shortcutMoveStage")}: ${normalizeJobTitle(item.title)}, ${item.company}`}
        value={item.stage}
        onChange={(event) => {
          const stage = STAGES.find((value) => value === event.target.value);
          if (stage && stage !== item.stage) onChange(item, stage);
        }}
      >
        {STAGES.map((stage) => (
          <option key={stage} value={stage}>
            {stageLabel(stage)}
          </option>
        ))}
      </select>
    </label>
  );
}

function ApplicationsTable({ items, onStage }: { items: Application[]; onStage: MoveStage }) {
  const open = useAppUiStore((s) => s.openApplication);
  return (
    <div className="screen-body applications-table">
      <DataTable
        rows={items}
        label={t("navBoard")}
        rowKey={(item) => item.id}
        columns={[
          {
            label: t("jobTitle"),
            value: (a) => a.title,
            render: (a) => (
              <button className="table-title" onClick={() => open(a.id)}>
                <CompanyAvatar name={a.company} />
                <span>{normalizeJobTitle(a.title)}</span>
              </button>
            ),
          },
          {
            label: t("company"),
            value: (a) => a.company,
            render: (a) => (
              <div className="grid justify-items-start gap-0.5">
                <span>{a.company}</span>
                {a.jobId && providerSite(a.source) && <SourceCredit source={a.source} />}
              </div>
            ),
          },
          {
            label: t("applicationStage"),
            value: (a) => STAGES.indexOf(a.stage),
            render: (a) => <StagePicker item={a} onChange={onStage} />,
          },
          {
            label: t("interview"),
            value: (a) => (a.nextInterviewAt ? Date.parse(a.nextInterviewAt) : null),
            render: (a) => (a.nextInterviewAt ? formatDateTime(a.nextInterviewAt) : "—"),
          },
          {
            label: t("reminder"),
            value: (a) => (a.nextReminderAt ? Date.parse(a.nextReminderAt) : null),
            render: (a) => (a.nextReminderAt ? formatDateTime(a.nextReminderAt) : "—"),
          },
          {
            label: t("boardUpdated"),
            value: (a) => Date.parse(a.updatedAt),
            render: (a) => <span title={formatDateTime(a.updatedAt) ?? undefined}>{formatRelative(a.updatedAt)}</span>,
          },
        ]}
      />
    </div>
  );
}

function positionBetween(before: Application | undefined, after: Application | undefined): number {
  if (before && after) return (before.position + after.position) / 2;
  if (before) return before.position + 1;
  if (after) return after.position - 1;
  return 1;
}

type CardBox = { node: HTMLElement; rect: DOMRect; inside: boolean };
type BoardMove = {
  id: string;
  from: Stage;
  to: Stage;
  position: number;
  dropped: boolean;
  before: Map<string, CardBox>;
};

// Sample only the two changing lanes, once per committed drop (never on dragover).
function visibleCards(board: HTMLElement, from: Stage, to: Stage) {
  const viewport = board.getBoundingClientRect();
  const boxes = new Map<string, CardBox>();
  for (const column of board.querySelectorAll<HTMLElement>(".board-column")) {
    if (column.dataset.stage !== from && column.dataset.stage !== to) continue;
    const list = column.querySelector<HTMLElement>(".board-list");
    if (!list) continue;
    const clip = list.getBoundingClientRect();
    if (clip.right < viewport.left || clip.left > viewport.right) continue;
    for (const node of list.querySelectorAll<HTMLElement>(".board-entry")) {
      const rect = node.getBoundingClientRect();
      if (rect.top >= clip.bottom) break;
      if (rect.bottom <= clip.top) continue;
      const id = node.querySelector<HTMLElement>("[data-application-id]")?.dataset.applicationId;
      const inside = rect.left >= viewport.left && rect.right <= viewport.right && rect.top >= clip.top && rect.bottom <= clip.bottom;
      if (id) boxes.set(id, { node, rect, inside });
    }
  }
  return boxes;
}

function playMove(board: HTMLElement, move: BoardMove) {
  const host = board.parentElement;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  if (!host || reduced.matches) return;
  const after = visibleCards(board, move.from, move.to);
  const origin = host.getBoundingClientRect();
  const animations: Animation[] = [];
  const settle = { duration: 315, easing: "cubic-bezier(.18,.85,.26,1.04)" };
  let flight: HTMLElement | undefined;
  for (const [id, { node, rect, inside }] of after) {
    const start = move.before.get(id);
    if (id !== move.id) {
      if (!start) continue;
      const dy = start.rect.top - rect.top;
      if (Math.abs(dy) > 1) animations.push(node.animate({ transform: [`translateY(${dy}px)`, "translateY(0)"] }, settle));
      continue;
    }
    if (!move.dropped && move.from !== move.to && inside && start?.inside) {
      // The independent, scrolling lanes clip their children. An inert copy can
      // cross that boundary while the real control keeps focus in its new lane.
      flight = node.cloneNode(true) as HTMLElement;
      flight.inert = true;
      flight.dataset.flightFor = move.id;
      flight.setAttribute("aria-hidden", "true");
      flight.querySelector("[data-application-id]")?.removeAttribute("data-application-id");
      flight.querySelector("select")?.remove();
      flight.classList.add("board-flight");
      Object.assign(flight.style, {
        left: `${rect.left - origin.left}px`,
        top: `${rect.top - origin.top}px`,
        width: `${rect.width}px`,
      });
      host.append(flight);
      const dx = start.rect.left - rect.left;
      const dy = start.rect.top - rect.top;
      const options = { duration: 375, easing: "cubic-bezier(.21,.77,.23,1)" };
      animations.push(
        flight.animate([
          { transform: `translate(${dx}px, ${dy}px) scale(1)` },
          { transform: `translate(${dx * .55}px, ${dy * .55 - 9}px) scale(1.018)`, offset: .45 },
          { transform: "translate(0, 0) scale(1)" },
        ], options),
        node.animate({ opacity: [0, 0] }, options),
      );
    } else {
      // Drag already displayed a travelling preview; only settle at the drop.
      animations.push(node.animate([
        { opacity: .55, transform: "translateY(-8px) scale(.967)" },
        { opacity: 1, transform: "translateY(0) scale(1)" },
      ], settle));
    }
  }
  if (!animations.length) return;
  const stop = () => {
    if (!animations.length) return;
    board.removeEventListener("scroll", stop, true);
    window.removeEventListener("resize", stop);
    reduced.removeEventListener("change", stop);
    flight?.remove();
    flight = undefined;
    for (const animation of animations) animation.cancel();
    animations.length = 0;
  };
  board.addEventListener("scroll", stop, { capture: true, passive: true });
  window.addEventListener("resize", stop);
  reduced.addEventListener("change", stop);
  void Promise.allSettled(animations.map((animation) => animation.finished)).then(stop);
  return stop;
}

function Card({
  application,
  dragging,
  onOpen,
  onDragStart,
  onDragEnd,
  onMove,
}: {
  application: Application;
  dragging: boolean;
  onOpen(): void;
  onDragStart(event: DragEvent<HTMLButtonElement>): void;
  onDragEnd(): void;
  onMove(direction: -1 | 1): void;
}) {
  function onKeyDown(event: KeyboardEvent<HTMLButtonElement>): void {
    if (event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
      event.preventDefault();
      onMove(event.key === "ArrowLeft" ? -1 : 1);
    }
  }
  const upcoming = application.nextInterviewAt ?? null;
  return (
    <button
      aria-keyshortcuts="Alt+ArrowLeft Alt+ArrowRight"
      aria-label={`${normalizeJobTitle(application.title)}, ${application.company}, ${stageLabel(application.stage)}`}
      className="board-card"
      data-application-id={application.id}
      data-source={application.jobId ? providerSite(application.source) : undefined}
      data-dragging={dragging}
      draggable
      onClick={onOpen}
      onDragEnd={onDragEnd}
      onDragStart={onDragStart}
      onKeyDown={onKeyDown}
      type="button"
    >
      <span className="board-card-company">
        <CompanyAvatar name={application.company} />
        <span title={application.company}>{application.company}</span>
      </span>
      <span className="board-card-title">{normalizeJobTitle(application.title)}</span>
      {application.location && (
        <span className="card-location">
          <MapPin aria-hidden />
          {application.location}
        </span>
      )}
      {application.salaryText && <span className="card-salary">{application.salaryText}</span>}
      <span className="board-card-meta">
        {upcoming ? (
          <span className="card-interview" title={formatDateTime(upcoming) ?? undefined}>
            <CalendarClock aria-hidden="true" />
            {formatShortDate(upcoming)}
          </span>
        ) : null}
        {application.nextReminderAt ? (
          <span className="card-reminder" title={formatDateTime(application.nextReminderAt) ?? undefined}>
            <BellRing aria-hidden="true" />
            {formatShortDate(application.nextReminderAt)}
          </span>
        ) : null}
        {application.noteCount > 0 ? (
          <span>
            <StickyNote aria-hidden="true" />
            {application.noteCount}
          </span>
        ) : null}
        <span className="ml-auto" title={formatDateTime(application.updatedAt) ?? undefined}>
          {formatRelative(application.updatedAt)}
        </span>
      </span>
    </button>
  );
}

export function BoardScreen() {
  const applications = useApplications();
  const update = useUpdateApplication();
  const applicationId = useAppUiStore((state) => state.applicationId);
  const openApplication = useAppUiStore((state) => state.openApplication);
  const [view, setView] = useState<View>("board");
  const [switched, setSwitched] = useState(false);
  const board = useRef<HTMLDivElement>(null);
  const pendingMove = useRef<BoardMove | null>(null);
  const stopMove = useRef<(() => void) | undefined>(undefined);
  const focusAfterMove = useRef<{ id: string; stage: Stage } | null>(null);
  const newOpen = useAppUiStore((s) => s.newApplicationOpen);
  const setNewOpen = (newApplicationOpen: boolean) => useAppUiStore.setState({ newApplicationOpen });
  const [filter, setFilter] = useState("");
  const [newStage, setNewStage] = useState<Stage>("saved");
  const [showArchived, setShowArchived] = useState(false);
  const [dragId, setDragId] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<{ stage: Stage; index: number } | null>(null);

  const visible = useMemo(
    () => (applications.data ?? []).filter((item) => (showArchived ? item.archived : !item.archived)),
    [applications.data, showArchived],
  );
  const columns = useMemo(() => {
    const byStage = new Map<Stage, Application[]>(STAGES.map((stage) => [stage, []]));
    for (const item of visible) byStage.get(item.stage)?.push(item);
    for (const list of byStage.values()) list.sort((left, right) => left.position - right.position);
    return byStage;
  }, [visible]);

  useEffect(() => {
    function onKey(event: globalThis.KeyboardEvent): void {
      if (
        useAppUiStore.getState().emmyExpanded ||
        (event.target instanceof Element && event.target.closest(".emmy-panel"))
      )
        return;
      if (event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      if (shortcutKey(event) === "n") {
        event.preventDefault();
        setNewStage("saved");
        setNewOpen(true);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useLayoutEffect(() => () => {
    stopMove.current?.();
    stopMove.current = undefined;
    pendingMove.current = null;
  }, [view, showArchived, filter]);

  useLayoutEffect(() => {
    const move = pendingMove.current;
    if (!move) return;
    if (update.isError || !board.current) {
      pendingMove.current = null;
      return;
    }
    const target = applications.data?.find((item) => item.id === move.id);
    if (target?.stage !== move.to || target.position !== move.position) return;
    pendingMove.current = null;
    stopMove.current = playMove(board.current, move);
  }, [applications.data, update.isError]);

  // A stage change remounts the button in another column. Wait for the query update
  // rather than trying to focus its old DOM node on an arbitrary animation frame.
  useEffect(() => {
    const target = focusAfterMove.current;
    if (!target) return;
    if (view !== "board" || update.isError) {
      focusAfterMove.current = null;
      return;
    }
    if (!applications.data?.some((item) => item.id === target.id && item.stage === target.stage)) return;
    focusAfterMove.current = null;
    if (document.activeElement !== document.body && !board.current?.contains(document.activeElement)) return;
    const cards = board.current?.querySelectorAll<HTMLButtonElement>("[data-application-id]");
    if (cards) [...cards].find((card) => card.dataset.applicationId === target.id)?.focus();
  }, [applications.data, update.isError, view]);

  function moveTo(application: Application, stage: Stage, index: number): void {
    const list = (columns.get(stage) ?? []).filter((item) => item.id !== application.id);
    const corresponding = list.filter(matches)[index];
    const positionIndex = corresponding ? list.indexOf(corresponding) : list.length;
    const position = positionBetween(list[positionIndex - 1], list[positionIndex]);
    if (stage === application.stage && Math.abs(position - application.position) < 1e-9) return;
    pendingMove.current = null;
    if (board.current?.animate && window.matchMedia?.("(prefers-reduced-motion: no-preference)").matches) {
      // Read the in-flight pose before cancelling so a rapid reversal starts
      // where the card was actually drawn, rather than at its destination.
      const before = visibleCards(board.current, application.stage, stage);
      const current = before.get(application.id);
      const flight = board.current.parentElement?.querySelector<HTMLElement>(".board-flight");
      if (current && flight?.dataset.flightFor === application.id) current.rect = flight.getBoundingClientRect();
      pendingMove.current = {
        id: application.id,
        from: application.stage,
        to: stage,
        position,
        dropped: dragId !== null,
        before,
      };
    }
    stopMove.current?.();
    stopMove.current = undefined;
    update.mutate({ id: application.id, patch: stage === application.stage ? { position } : { stage, position } });
  }

  function moveByKeyboard(application: Application, direction: -1 | 1): void {
    const index = STAGES.indexOf(application.stage);
    const next = STAGES[index + direction];
    if (next) moveStage(application, next);
  }

  function moveStage(application: Application, next: Stage): void {
    if (view === "board") focusAfterMove.current = { id: application.id, stage: next };
    moveTo(application, next, (columns.get(next) ?? []).length);
  }

  function onDragOver(event: DragEvent<HTMLDivElement>, stage: Stage): void {
    if (!dragId) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "move";
    const cards = [...event.currentTarget.querySelectorAll<HTMLElement>("[data-application-id]")].filter(
      (element) => element.dataset.applicationId !== dragId,
    );
    let index = cards.length;
    for (let position = 0; position < cards.length; position += 1) {
      const rect = cards[position]!.getBoundingClientRect();
      if (event.clientY < rect.top + rect.height / 2) {
        index = position;
        break;
      }
    }
    if (dropTarget?.stage !== stage || dropTarget.index !== index) setDropTarget({ stage, index });
  }

  function onDrop(event: DragEvent<HTMLDivElement>, stage: Stage): void {
    event.preventDefault();
    const application = visible.find((item) => item.id === dragId);
    if (application)
      moveTo(application, stage, dropTarget?.stage === stage ? dropTarget.index : (columns.get(stage) ?? []).length);
    setDragId(null);
    setDropTarget(null);
  }

  const term = filter.trim().toLowerCase();
  const matches = (item: Application) => !term || (item.title + " " + item.company).toLowerCase().includes(term);
  const filtered = visible.filter(matches);
  const total = visible.length;
  const hasBoard = view === "board" && applications.isSuccess && (filtered.length > 0 || (!term && !showArchived));

  return (
    <section aria-label={t("navBoard")} className="screen board-screen relative" data-handoff={switched}>
      <header className="screen-header">
        <KanbanSquare size={18} aria-hidden />
        <h1 className="screen-title">{t("navBoard")}</h1>
        {view !== "stats" && applications.isSuccess && (
          <span className="screen-subtitle" aria-live="polite">
            {term ? tf("matchSkillsSummary", { matched: filtered.length, total }) : tf("applicationsCount", { count: total })}
          </span>
        )}
        <div className="screen-actions">
          {view !== "stats" ? (
            <Segmented
              label={t("boardFilter")}
              onChange={(value) => {
                const archive = value === "archived";
                if (archive !== showArchived) setSwitched(true);
                setShowArchived(archive);
              }}
              options={[
                { value: "active", label: t("boardActive") },
                { value: "archived", label: t("boardArchived") },
              ]}
              value={showArchived ? "archived" : "active"}
            />
          ) : null}
          <Button
            aria-keyshortcuts="N"
            onClick={() => {
              setNewStage("saved");
              setNewOpen(true);
            }}
            variant="primary"
          >
            <Plus aria-hidden="true" />
            {t("newApplication")}
            <span aria-hidden><Kbd>N</Kbd></span>
          </Button>
        </div>
      </header>
      <div className="board-toolbar">
        <Tabs<View>
          label={t("boardViews")}
          onChange={(value) => {
            if (value !== view) setSwitched(true);
            setView(value);
          }}
          options={[
            { value: "board", label: t("boardViewBoard") },
            { value: "table", label: t("boardViewList") },
            { value: "stats", label: t("boardViewStats") },
          ]}
          value={view}
        />
        {view !== "stats" && (
          <label className="input-group board-filter">
            <Search aria-hidden />
            <input
              type="search"
              aria-label={t("boardFilter")}
              title={t("boardFilter")}
              placeholder={t("filterApplications")}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
            />
          </label>
        )}
        {hasBoard && <BoardScrollControls board={board} />}
      </div>
      {view === "stats" ? (
        <Suspense fallback={<div className="skeleton m-6 h-40" />}>
          <StatsView />
        </Suspense>
      ) : applications.isPending ? (
        <div className="board">
          {STAGES.map((stage) => (
            <div className="board-column" key={stage}>
              <div className="board-column-head">
                <span className="skeleton h-3 w-20" />
              </div>
              <div className="board-list">
                <span className="skeleton h-16" />
              </div>
            </div>
          ))}
        </div>
      ) : applications.isError ? (
        <EmptyState
          title={t("boardLoadFailed")}
          actions={<Button onClick={() => void applications.refetch()}>{t("retry")}</Button>}
        >
          {t("retryLater")}
        </EmptyState>
      ) : term && filtered.length === 0 ? (
        <EmptyState
          title={t("boardNoMatch")}
          icon={<Search aria-hidden />}
          actions={<Button onClick={() => setFilter("")}>{t("clear")}</Button>}
        />
      ) : total === 0 && !showArchived && view === "table" ? (
        <EmptyState
          actions={
            <Button onClick={() => setNewOpen(true)} variant="primary">
              <Plus aria-hidden="true" />
              {t("newApplication")}
            </Button>
          }
          icon={<KanbanSquare aria-hidden="true" />}
          title={t("boardEmpty")}
        >
          {t("boardEmptyHint")}
        </EmptyState>
      ) : total === 0 && showArchived ? (
        <EmptyState icon={<Archive aria-hidden="true" />} title={t("boardArchivedEmpty")} />
      ) : view === "table" ? (
        <ApplicationsTable items={filtered} onStage={moveStage} />
      ) : (
        <div className="board" ref={board} role="list" aria-label={t("boardColumns")}>
          {STAGES.map((stage) => {
            const list = columns.get(stage) ?? [];
            const target = dropTarget?.stage === stage ? dropTarget.index : null;
            const shown = list.filter(matches);
            const marker = target === null ? undefined : shown.filter((item) => item.id !== dragId)[target];
            return (
              <div
                aria-label={`${stageLabel(stage)}: ${shown.length}`}
                className="board-column"
                data-stage={stage}
                data-drop={target !== null}
                key={stage}
                onDragLeave={(event) => {
                  if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropTarget(null);
                }}
                onDragOver={(event) => onDragOver(event, stage)}
                onDrop={(event) => onDrop(event, stage)}
                role="listitem"
              >
                <div className="board-column-head">
                  <span className="stage-dot" data-stage={stage} aria-hidden="true" />
                  <span>{stageLabel(stage)}</span>
                  <span className="count">{shown.length}</span>
                  <Button
                    aria-label={`${t("addTo")} ${stageLabel(stage)}`}
                    icon
                    onClick={() => {
                      setNewStage(stage);
                      setNewOpen(true);
                    }}
                    size="sm"
                    variant="ghost"
                  >
                    <Plus aria-hidden="true" />
                  </Button>
                </div>
                <div className="board-list">
                  {shown.map((application) => (
                    <div className="contents" key={application.id}>
                      {marker === application && dragId ? <div className="drop-line" /> : null}
                      <div className="board-entry">
                        <Card
                          application={application}
                          dragging={dragId === application.id}
                          onDragEnd={() => {
                            setDragId(null);
                            setDropTarget(null);
                          }}
                          onDragStart={(event) => {
                            event.dataTransfer.effectAllowed = "move";
                            event.dataTransfer.setData("text/plain", application.id);
                            setDragId(application.id);
                          }}
                          onMove={(direction) => moveByKeyboard(application, direction)}
                          onOpen={() => openApplication(application.id)}
                        />
                        {application.jobId && providerSite(application.source) && (
                          <SourceCredit className="board-card-source text-[length:var(--type-meta)]" source={application.source} />
                        )}
                        <StagePicker item={application} onChange={moveStage} compact />
                      </div>
                    </div>
                  ))}
                  {target !== null && !marker && dragId ? <div className="drop-line" /> : null}
                  {list.length === 0 && target === null && !showArchived && !term ? (
                    <button
                      className="empty-column"
                      type="button"
                      onClick={() => {
                        setNewStage(stage);
                        setNewOpen(true);
                      }}
                    >
                      <Plus aria-hidden size={14} /> {t("newApplication")}
                    </button>
                  ) : null}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {applicationId ? <ApplicationDrawer applicationId={applicationId} onClose={() => openApplication(null)} /> : null}
      <NewApplicationDialog
        initialStage={newStage}
        key={newStage + String(newOpen)}
        onCreated={() => {
          // The new card is always active, even when created from an archived or filtered list.
          setShowArchived(false);
          setFilter("");
        }}
        onClose={() => setNewOpen(false)}
        open={newOpen}
      />
    </section>
  );
}
