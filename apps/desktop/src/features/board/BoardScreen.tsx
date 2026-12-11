import { Archive, BellRing, CalendarClock, KanbanSquare, Plus, StickyNote } from "lucide-react";
import { lazy, Suspense, useEffect, useMemo, useState } from "react";
import type { DragEvent, KeyboardEvent } from "react";

import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { CompanyAvatar } from "@/components/ui/company-avatar";
import { EmptyState, Segmented, Tabs } from "@/components/ui/controls";
import { ApplicationDrawer } from "@/features/board/ApplicationDrawer";
import { useApplications, useUpdateApplication } from "@/features/board/hooks";
import { NewApplicationDialog } from "@/features/board/NewApplicationDialog";
import { stageLabel } from "@/features/board/stages";
import { normalizeJobTitle } from "@/features/feed/jobPresentation";
import { formatRelative, formatShortDate } from "@/lib/format";
import { t, tf } from "@/lib/i18n";
import { isEditableTarget } from "@/lib/keyboard";
import { STAGES } from "@/lib/workspace";
import type { Application, Stage } from "@/lib/workspace";

const StatsView = lazy(() => import("@/features/board/StatsView").then((module) => ({ default: module.StatsView })));

type View = "board" | "stats";

function positionBetween(before: Application | undefined, after: Application | undefined): number {
  if (before && after) return (before.position + after.position) / 2;
  if (before) return before.position + 1;
  if (after) return after.position - 1;
  return 1;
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
      data-dragging={dragging}
      draggable
      onClick={onOpen}
      onDragEnd={onDragEnd}
      onDragStart={onDragStart}
      onKeyDown={onKeyDown}
      type="button"
    >
      <span className="board-card-title">
        <CompanyAvatar name={application.company} />
        {normalizeJobTitle(application.title)}
      </span>
      <span className="board-card-company">
        {application.company}
        {application.location ? <span className="faint"> · {application.location}</span> : null}
      </span>
      <span className="board-card-meta">
        {application.salaryText ? <span>{application.salaryText}</span> : null}
        {upcoming ? (
          <span className="text-[var(--accent-text)]">
            <CalendarClock aria-hidden="true" />
            {formatShortDate(upcoming)}
          </span>
        ) : null}
        {application.nextReminderAt ? (
          <span>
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
        <span className="ml-auto">{formatRelative(application.updatedAt)}</span>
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
      if (event.ctrlKey || event.altKey || event.metaKey || isEditableTarget(event.target)) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      if (event.key.toLocaleLowerCase("en-US") === "n") {
        event.preventDefault();
        setNewStage("saved");
        setNewOpen(true);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  function moveTo(application: Application, stage: Stage, index: number): void {
    const list = (columns.get(stage) ?? []).filter((item) => item.id !== application.id);
    const position = positionBetween(list[index - 1], list[index]);
    if (stage === application.stage && Math.abs(position - application.position) < 1e-9) return;
    update.mutate({ id: application.id, patch: stage === application.stage ? { position } : { stage, position } });
  }

  function moveByKeyboard(application: Application, direction: -1 | 1): void {
    const index = STAGES.indexOf(application.stage);
    const next = STAGES[index + direction];
    if (!next) return;
    moveTo(application, next, (columns.get(next) ?? []).length);
    requestAnimationFrame(() =>
      document.querySelector<HTMLButtonElement>(`[data-application-id="${application.id}"]`)?.focus(),
    );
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

  const total = visible.length;

  return (
    <section aria-label={t("navBoard")} className="screen relative">
      <header className="screen-header">
        <h1 className="screen-title">{t("navBoard")}</h1>
        <span className="screen-subtitle">{tf("applicationsCount", { count: total })}</span>
        <div className="screen-actions">
          {view === "board" ? (
            <>
              <input
                className="input board-filter"
                type="search"
                aria-label={t("boardFilter")}
                placeholder={t("boardFilter")}
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
              />
              <Segmented
                label={t("boardFilter")}
                onChange={(value) => setShowArchived(value === "archived")}
                options={[
                  { value: "active", label: t("boardActive") },
                  { value: "archived", label: t("boardArchived") },
                ]}
                value={showArchived ? "archived" : "active"}
              />
            </>
          ) : null}
          <Button
            aria-keyshortcuts="N"
            onClick={() => {
              setNewStage("saved");
              setNewOpen(true);
            }}
            size="sm"
            variant="primary"
          >
            <Plus aria-hidden="true" />
            {t("newApplication")}
          </Button>
        </div>
      </header>
      <Tabs<View>
        label={t("boardViews")}
        onChange={setView}
        options={[
          { value: "board", label: t("boardViewBoard") },
          { value: "stats", label: t("boardViewStats") },
        ]}
        value={view}
      />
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
        <EmptyState title={t("boardLoadFailed")}>{t("retryLater")}</EmptyState>
      ) : total === 0 && !showArchived ? (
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
      ) : total === 0 ? (
        <EmptyState icon={<Archive aria-hidden="true" />} title={t("boardArchivedEmpty")} />
      ) : (
        <div className="board" role="list" aria-label={t("boardColumns")}>
          {STAGES.map((stage) => {
            const list = columns.get(stage) ?? [];
            const target = dropTarget?.stage === stage ? dropTarget.index : null;
            const shown = list.filter(
              (item) =>
                (item.id !== dragId || target === null) &&
                (item.title + " " + item.company).toLowerCase().includes(filter.trim().toLowerCase()),
            );
            return (
              <div
                aria-label={`${stageLabel(stage)}: ${list.length}`}
                className="board-column"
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
                  <span className="count">{filter ? shown.length : list.length}</span>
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
                  {shown.map((application, index) => (
                    <div className="contents" key={application.id}>
                      {target === index && dragId ? <div className="drop-line" /> : null}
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
                    </div>
                  ))}
                  {target !== null && target >= shown.length && dragId ? <div className="drop-line" /> : null}
                  {list.length === 0 && target === null ? (
                    <p className="m-0 px-2 py-3 text-center text-[12px] text-[var(--text-tertiary)]">
                      {t("boardColumnEmpty")}
                    </p>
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
        onClose={() => setNewOpen(false)}
        open={newOpen}
      />
    </section>
  );
}
