import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { toast } from "@/app/store/toastStore";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { stageLabel } from "@/features/board/stages";
import { t } from "@/lib/i18n";
import { STAGES, workspaceApi } from "@/lib/workspace";
import type { Stage } from "@/lib/workspace";

export function NewApplicationDialog({ open, onClose, onCreated, initialStage = "saved" }: {
  open: boolean;
  onClose(): void;
  onCreated(): void;
  initialStage?: Stage;
}) {
  const queryClient = useQueryClient();
  const [title, setTitle] = useState("");
  const [company, setCompany] = useState("");
  const [location, setLocation] = useState("");
  const [url, setUrl] = useState("");
  const [stage, setStage] = useState<Stage>(initialStage);
  const urlValid = url.trim() === "" || /^https?:\/\/\S+$/iu.test(url.trim());
  const create = useMutation({
    mutationFn: () =>
      workspaceApi.createApplication({
        title: title.trim(),
        company: company.trim(),
        location: location.trim(),
        ...(url.trim() ? { sourceUrl: url.trim() } : {}),
        stage,
      }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["workspace"] });
      toast(t("applicationCreated"), { tone: "good" });
      setTitle("");
      setCompany("");
      setLocation("");
      setUrl("");
      onCreated();
      onClose();
    },
    onError: () => toast(t("applicationCreateFailed"), { tone: "bad" }),
  });
  const valid = title.trim().length > 0 && company.trim().length > 0 && urlValid;

  return (
    <Dialog
      description={t("newApplicationHint")}
      footer={
        <>
          <Button onClick={onClose} variant="ghost">
            {t("cancel")}
          </Button>
          <Button disabled={!valid || create.isPending} form="new-application" type="submit" variant="primary">
            {t("addApplication")}
          </Button>
        </>
      }
      onClose={onClose}
      open={open}
      title={t("newApplication")}
    >
      <form
        className="grid gap-3"
        id="new-application"
        onSubmit={(event) => {
          event.preventDefault();
          if (valid && !create.isPending) create.mutate();
        }}
      >
        <label className="field">
          <span className="field-label">{t("jobTitle")}</span>
          <input className="input" data-autofocus maxLength={300} onChange={(event) => setTitle(event.target.value)} required value={title} />
        </label>
        <label className="field">
          <span className="field-label">{t("company")}</span>
          <input className="input" maxLength={300} onChange={(event) => setCompany(event.target.value)} required value={company} />
        </label>
        <div className="grid grid-cols-2 gap-3">
          <label className="field">
            <span className="field-label">{t("location")}</span>
            <input className="input" maxLength={300} onChange={(event) => setLocation(event.target.value)} value={location} />
          </label>
          <label className="field">
            <span className="field-label">{t("applicationStage")}</span>
            <select className="select" onChange={(event) => setStage(event.target.value as Stage)} value={stage}>
              {STAGES.map((value) => (
                <option key={value} value={value}>
                  {stageLabel(value)}
                </option>
              ))}
            </select>
          </label>
        </div>
        <label className="field">
          <span className="field-label">{t("postingUrl")}</span>
          <input
            aria-invalid={!urlValid}
            className="input"
            inputMode="url"
            maxLength={2000}
            onChange={(event) => setUrl(event.target.value)}
            placeholder="https://"
            value={url}
          />
          {!urlValid ? <span className="field-error">{t("urlInvalid")}</span> : null}
        </label>
      </form>
    </Dialog>
  );
}
