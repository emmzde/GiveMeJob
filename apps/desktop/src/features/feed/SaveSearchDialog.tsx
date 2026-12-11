import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/controls";
import { Dialog } from "@/components/ui/dialog";
import { getActiveFilterChips } from "@/features/feed/activeFilterChips";
import type { SearchDraft } from "@/features/feed/searchDraft";
import { searchDraftToQuery } from "@/features/feed/searchDraft";
import { t } from "@/lib/i18n";
import { workspaceApi, workspaceKeys } from "@/lib/workspace";

function suggestedName(draft: SearchDraft): string {
  const parts = [draft.text.trim(), ...getActiveFilterChips(draft).map((chip) => chip.label)].filter(Boolean);
  return parts.slice(0, 3).join(", ").slice(0, 80) || t("savedSearchDefaultName");
}

export function SaveSearchDialog({
  open,
  draft,
  onClose,
  onSaved,
}: {
  open: boolean;
  draft: SearchDraft;
  onClose(): void;
  onSaved(id: string): void;
}) {
  const queryClient = useQueryClient();
  const [name, setName] = useState("");
  const [notify, setNotify] = useState(true);
  const save = useMutation({
    mutationFn: () =>
      workspaceApi.saveSavedSearch({ name: (name.trim() || suggestedName(draft)).slice(0, 80), query: searchDraftToQuery(draft), notify }),
    onSuccess: (saved) => {
      void queryClient.invalidateQueries({ queryKey: workspaceKeys.savedSearches });
      toast(t("savedSearchCreated"), { tone: "good", detail: notify ? t("savedSearchNotifyOn") : undefined });
      onSaved(saved.id);
      setName("");
      onClose();
    },
    onError: () => toast(t("savedSearchFailed"), { tone: "bad" }),
  });

  return (
    <Dialog
      description={t("saveSearchDescription")}
      footer={
        <>
          <Button onClick={onClose} variant="ghost">
            {t("cancel")}
          </Button>
          <Button disabled={save.isPending} onClick={() => save.mutate()} variant="primary">
            {t("saveSearch")}
          </Button>
        </>
      }
      onClose={onClose}
      open={open}
      title={t("saveSearchTitle")}
    >
      <form
        className="grid gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          save.mutate();
        }}
      >
        <label className="field">
          <span className="field-label">{t("savedSearchName")}</span>
          <input
            className="input"
            data-autofocus
            maxLength={80}
            onChange={(event) => setName(event.target.value)}
            placeholder={suggestedName(draft)}
            value={name}
          />
        </label>
        <div className="flex items-center gap-3">
          <div className="grid flex-1 gap-0.5">
            <span className="text-[13px] font-medium text-[var(--text)]">{t("savedSearchNotify")}</span>
            <span className="text-[12px] text-[var(--text-secondary)]">{t("savedSearchNotifyHint")}</span>
          </div>
          <Switch checked={notify} label={t("savedSearchNotify")} onChange={setNotify} />
        </div>
      </form>
    </Dialog>
  );
}
