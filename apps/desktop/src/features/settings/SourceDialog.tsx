import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { t } from "@/lib/i18n";
import { errorCode } from "@/lib/ipc";
import { systemApi as api, systemKeys, type JobSource } from "@/lib/system";
import { boardLink, sourceText as s } from "./sourcePresentation";

export type SourcePrompt = { type: "add" } | { type: "remove" | "enable"; source: JobSource };

export function SourceDialog({ prompt, sources, busy, onClose }: {
  prompt: SourcePrompt;
  sources: JobSource[];
  busy: boolean;
  onClose(added?: boolean): void;
}) {
  const client = useQueryClient();
  const [input, setInput] = useState("");
  const [accepted, setAccepted] = useState(false);
  const link = boardLink(input);
  const duplicate = link && sources.some((item) => item.id.toLowerCase() === link.id);
  const adding = prompt.type === "add";
  const removing = prompt.type === "remove";
  const change = useMutation({
    mutationFn: async () => {
      if (prompt.type === "add") {
        if (!link || !accepted || duplicate) throw { code: "invalid_query" };
        return api.addSource(link.url);
      }
      if (prompt.type === "remove") await api.removeSource(prompt.source.id);
      else await api.setSourcesEnabled([prompt.source.id], true);
      return null;
    },
    onSuccess: async (board) => {
      if (board) toast(s("added"), { tone: "good", detail: board.label });
      if (removing) {
        void client.invalidateQueries({ queryKey: ["catalog"] });
        void client.invalidateQueries({ queryKey: ["career"] });
      }
      await Promise.all([
        client.invalidateQueries({ queryKey: systemKeys.sources }),
        client.invalidateQueries({ queryKey: systemKeys.syncStatus }),
      ]);
      onClose(!!board);
    },
  });
  const blocked = busy || change.isPending || (!removing && !accepted) || (adding && (!link || !!duplicate));
  const error = !change.isError ? null
    : !adding ? t("actionFailed")
    : errorCode(change.error) === "invalid_query" ? s("invalid") : s("unavailable");

  return (
    <Dialog
      open
      title={adding ? t("sourceAdd") : removing ? s("remove") : s("enable")}
      onClose={() => { if (!change.isPending) onClose(); }}
      footer={<>
        <Button variant="ghost" onClick={() => onClose()} disabled={change.isPending}>{t("cancel")}</Button>
        <Button type="submit" form="source-confirm" variant={removing ? "danger" : "primary"} disabled={blocked}>
          {adding ? s("verify") : removing ? t("delete") : s("enable")}
        </Button>
      </>}
    >
      <form id="source-confirm" className="source-confirm" onSubmit={(event) => {
        event.preventDefault();
        if (!blocked) change.mutate();
      }}>
        {prompt.type === "add" ? (
          <>
            <label className="field">
              {t("sourceUrl")}
              <input
                data-autofocus className="input" type="url" required maxLength={500}
                autoComplete="off" spellCheck={false} value={input} disabled={change.isPending}
                placeholder="https://jobs.lever.co/…"
                aria-invalid={!!input && (!link || !!duplicate)}
                aria-describedby="source-url-help"
                onChange={(event) => {
                  setInput(event.target.value);
                  setAccepted(false);
                  change.reset();
                }}
              />
            </label>
            <div id="source-url-help">
              {!!input && (!link || !!duplicate)
                ? <p className="source-error" role="alert">{duplicate ? s("duplicate") : s("invalid")}</p>
                : <p className="setting-description">{s("probe")}</p>}
              <div className="source-patterns">
                <code>job-boards.greenhouse.io/…</code>
                <code>jobs.lever.co/…</code>
                <code>jobs.ashbyhq.com/…</code>
              </div>
            </div>
          </>
        ) : <strong>{prompt.source.label} · {prompt.source.board ?? prompt.source.kind}</strong>}
        <p>{removing ? s("removeHint") : s("rights")}</p>
        {!removing && (
          <label className="check">
            <input type="checkbox" required checked={accepted} disabled={change.isPending || (adding && (!link || !!duplicate))}
              onChange={(event) => setAccepted(event.target.checked)} />
            {s("consent")}
          </label>
        )}
        {error && <p role="alert" className="source-error">{error}</p>}
      </form>
    </Dialog>
  );
}
