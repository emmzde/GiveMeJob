import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { emmyConfigurationQueryKey, useEmmyConfiguration, useEmmyCustomModels } from "@/features/emmy/hooks";
import { t } from "@/lib/i18n";
import { emmyApi } from "@/lib/emmy";

/** Model switcher for a custom OpenAI-compatible connection. The stored key is kept. */
export function EmmyModelPicker({ disabled }: { disabled: boolean }) {
  const configuration = useEmmyConfiguration();
  const custom = configuration.data?.customApi;
  const baseUrl = custom?.baseUrl ? custom.baseUrl : null;
  const models = useEmmyCustomModels(baseUrl);
  const cache = useQueryClient();
  const [saving, setSaving] = useState(false);
  if (!custom || !baseUrl) return null;

  const current = custom.model;
  const options = models.data?.includes(current) ? models.data : [current, ...(models.data ?? [])];

  async function choose(model: string) {
    if (!custom || model === current) return;
    setSaving(true);
    try {
      const next = await emmyApi.setCustomApi({ baseUrl: custom.baseUrl, model, key: "", replaceKey: false });
      cache.setQueryData(emmyConfigurationQueryKey, next);
    } finally {
      setSaving(false);
    }
  }

  return (
    <label className="emmy-model-picker" title={models.isError ? t("emmyModelsUnavailable") : t("emmyModel")}>
      <span className="sr-only">{t("emmyModel")}</span>
      <select
        aria-label={t("emmyModel")}
        disabled={disabled || saving}
        onChange={(event) => void choose(event.currentTarget.value)}
        value={current}
      >
        {options.map((model) => (
          <option key={model} value={model}>
            {model}
          </option>
        ))}
      </select>
    </label>
  );
}
