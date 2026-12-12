import { useQueryClient } from "@tanstack/react-query";
import { Check, KeyRound, Lock, Unplug } from "lucide-react";
import { useState } from "react";

import { ResourceState } from "@/components/ui/resource";
import { Button } from "@/components/ui/button";
import { EmmyAvatar } from "@/features/emmy/EmmyAvatar";
import { emmyConfigurationQueryKey, useEmmyConfiguration } from "@/features/emmy/hooks";
import { emmyApi, isEmmyEndpoint } from "@/lib/emmy";
import { getActiveLocale, t } from "@/lib/i18n";
import { cn } from "@/lib/utils";

interface Preset {
  id: string;
  label: string;
  baseUrl: string;
  modelExample: string;
  local?: boolean;
}

// Well-known OpenAI-compatible endpoints. Picking one only fills the address;
// the person still chooses the model and supplies their own key.
const presets: readonly Preset[] = [
  {
    id: "openrouter",
    label: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1",
    modelExample: "openai/gpt-oss-20b:free",
  },
  { id: "groq", label: "Groq", baseUrl: "https://api.groq.com/openai/v1", modelExample: "openai/gpt-oss-20b" },
  {
    id: "gemini",
    label: "Gemini",
    baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai",
    modelExample: "gemini-3.5-flash-lite",
  },
  { id: "ollama", label: "Ollama", baseUrl: "http://localhost:11434/v1", modelExample: "llama3.2", local: true },
  { id: "lmstudio", label: "LM Studio", baseUrl: "http://localhost:1234/v1", modelExample: "local-model", local: true },
];

function normalizeUrl(value: string): string {
  return value.trim().replace(/\/+$/u, "").toLowerCase().replace("://127.0.0.1", "://localhost");
}

function hostOf(value: string): string {
  try {
    return new URL(value).host;
  } catch {
    return value;
  }
}

export function EmmyProviderSettings() {
  const configuration = useEmmyConfiguration();
  const customApi = configuration.data?.customApi;

  if (configuration.isPending) {
    return (
      <div
        aria-label={t("emmyCredentials")}
        className="h-72 animate-pulse rounded-[18px] bg-[var(--surface-2)]"
        role="status"
      />
    );
  }

  if (configuration.isError) return <ResourceState queries={[configuration]} />;
  return (
    <>
      <section className="section">
        <h2 className="section-title">{t("emmyCredentials")}</h2>
        <p className="muted">{t("providerHint")}</p>
        {configuration.data.providers.map((item) => (
          <ProviderRow key={item.provider} {...item} />
        ))}
      </section>
      <EmmyConnectionForm
        builtInAvailable={configuration.data?.available === true}
        customApi={customApi ?? null}
        key={customApi ? `${customApi.baseUrl}|${customApi.model}` : "empty"}
      />
    </>
  );
}

const names = {
  groq: "Groq",
  gemini: "Gemini",
  anthropic: "Anthropic",
  openrouter: "OpenRouter",
  cerebras: "Cerebras",
};
function ProviderRow({
  provider,
  byokConfigured,
  demoAvailable,
}: {
  provider: keyof typeof names;
  byokConfigured: boolean;
  demoAvailable: boolean;
}) {
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  async function update(form?: HTMLFormElement) {
    setBusy(true);
    setError(false);
    try {
      const result = form
        ? await emmyApi.setProviderKey(provider, String(new FormData(form).get("key")))
        : await emmyApi.clearProviderKey(provider);
      cache.setQueryData(emmyConfigurationQueryKey, result);
      form?.reset();
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }
  return (
    <form
      className="setting-row flex-wrap"
      onSubmit={(e) => {
        e.preventDefault();
        void update(e.currentTarget);
      }}
    >
      <div className="setting-text">
        <div className="setting-title">{names[provider]}</div>
        <p className="setting-description">
          {t(byokConfigured ? "emmyByokConfigured" : demoAvailable ? "emmyDemoAvailable" : "emmyProviderNotConfigured")}
        </p>
      </div>
      <input
        name="key"
        type="password"
        autoComplete="new-password"
        required
        minLength={8}
        maxLength={512}
        className="input"
        aria-label={names[provider] + " " + t("emmyApiKey")}
        placeholder={t("emmyApiKey")}
      />
      <Button disabled={busy} size="sm" type="submit">
        {t("emmySaveKey")}
      </Button>
      {byokConfigured && (
        <Button size="sm" disabled={busy} onClick={() => void update()}>
          {t("emmyClearKey")}
        </Button>
      )}
      {error && (
        <span className="field-error" role="alert">
          {t("emmyCredentialError")}
        </span>
      )}
    </form>
  );
}

function EmmyConnectionForm({
  builtInAvailable,
  customApi,
}: {
  builtInAvailable: boolean;
  customApi: { baseUrl: string; model: string; keyConfigured: boolean } | null;
}) {
  const blocked = !!customApi && !customApi.baseUrl;
  const mode = blocked ? "off" : customApi ? "custom" : builtInAvailable ? "builtin" : "off";
  const isRu = getActiveLocale() === "ru";
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [baseUrl, setBaseUrl] = useState(customApi?.baseUrl ?? "");
  const [model, setModel] = useState(customApi?.model ?? "");
  const activePreset = presets.find((preset) => normalizeUrl(preset.baseUrl) === normalizeUrl(baseUrl)) ?? null;

  const sameEndpoint = !!customApi?.keyConfigured &&
    customApi.baseUrl.replace(/\/+$/u, "") === baseUrl.trim().replace(/\/+$/u, "");
  const invalidEndpoint = baseUrl.trim() !== "" && !isEmmyEndpoint(baseUrl);

  function applyPreset(preset: Preset): void {
    setBaseUrl(preset.baseUrl);
    if (activePreset?.id !== preset.id) setModel("");
    setError(false);
  }

  async function save(event: React.FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const key = new FormData(form).get("key");
    if (typeof key !== "string") return;
    setBusy(true);
    setError(false);
    try {
      if (!isEmmyEndpoint(baseUrl)) {
        setError(true);
        return;
      }
      const next = await emmyApi.setCustomApi({
        baseUrl,
        model,
        key,
        replaceKey: !sameEndpoint || key.trim().length > 0,
      });
      queryClient.setQueryData(emmyConfigurationQueryKey, next);
      const keyInput = form.elements.namedItem("key");
      if (keyInput instanceof HTMLInputElement) keyInput.value = "";
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  async function clear() {
    setBusy(true);
    setError(false);
    try {
      const next = await emmyApi.clearCustomApi();
      queryClient.setQueryData(emmyConfigurationQueryKey, next);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="emmy-connection"
      data-configured={customApi ? "true" : "false"}
      onSubmit={(event) => void save(event)}
    >
      <div className="setting-row emmy-connection-status">
        <EmmyAvatar className="size-12" state={mode === "off" ? "offline" : "idle"} />
        <div className="setting-text">
          <p className="setting-title">Emmy</p>
          <p className="setting-description">
            {blocked ? (
              isRu ? "Старый адрес отключён. Введите новый или удалите подключение." :
                "The previous address is blocked. Replace or remove this connection."
            ) : customApi ? (
              <>
                {t("settingsEmmyOnHint")} <span className="emmy-connection-model">{customApi.model}</span> ·{" "}
                {hostOf(customApi.baseUrl)}
              </>
            ) : mode === "builtin" ? (
              t("settingsEmmyBuiltInHint")
            ) : (
              t("settingsEmmyOffHint")
            )}
          </p>
        </div>
        <span className="status-pill" data-on={mode === "custom" ? "true" : mode === "builtin" ? "builtin" : "false"}>
          {mode !== "off" ? <Check aria-hidden="true" className="size-3.5" /> : null}
          {mode === "custom"
            ? t("emmyConfigured")
            : mode === "builtin"
              ? t("settingsEmmyBuiltIn")
              : t("emmyCustomApiNotConfigured")}
        </span>
      </div>

      <div className="section">
        <div className="setting-text">
          <p className="setting-title">{t("settingsPresets")}</p>
          <p className="setting-description">{t("settingsPresetsHint")}</p>
        </div>
        <div className="flex flex-wrap gap-2" role="group" aria-label={t("settingsPresets")}>
          {presets.map((preset) => (
            <button
              aria-pressed={activePreset?.id === preset.id}
              className={cn("btn btn-sm", activePreset?.id === preset.id && "btn-primary")}
              key={preset.id}
              onClick={() => applyPreset(preset)}
              type="button"
            >
              {preset.label}
              {preset.local ? <span className="preset-chip-tag">local</span> : null}
            </button>
          ))}
        </div>
      </div>

      <div className="section">
        <div className="setting-text">
          <p className="setting-title">{t("emmyCustomApiTitle")}</p>
          <p className="setting-description">{t("emmyCustomApiDescription")}</p>
        </div>
        <div className="emmy-connection-fields">
          <label className="field field-wide">
            <span>{t("emmyBaseUrl")}</span>
            <input
              className="input"
              maxLength={2_048}
              name="baseUrl"
              aria-label={t("emmyBaseUrl")}
              aria-invalid={invalidEndpoint}
              aria-describedby="emmy-endpoint-hint"
              onChange={(event) => setBaseUrl(event.target.value)}
              placeholder="https://api.example.com/v1"
              required
              spellCheck={false}
              type="url"
              value={baseUrl}
            />
            <span id="emmy-endpoint-hint" className={invalidEndpoint ? "field-error" : "field-hint"}>
              {isRu
                ? "HTTPS без параметров и ключей в адресе. HTTP доступен только для локальных моделей на этом компьютере."
                : "Use HTTPS without parameters or keys in the URL. HTTP is only available for local models on this computer."}
            </span>
          </label>
          <label className="field">
            <span>{t("emmyModel")}</span>
            <input
              className="input"
              maxLength={200}
              name="model"
              onChange={(event) => setModel(event.target.value)}
              placeholder={activePreset?.modelExample ?? "model-name"}
              required
              spellCheck={false}
              value={model}
            />
          </label>
          <label className="field">
            <span>
              {t("emmyApiKey")}
              {sameEndpoint ? <KeyRound aria-hidden="true" className="field-badge size-3.5" /> : null}
            </span>
            <input
              key={baseUrl.trim()}
              autoComplete="new-password"
              className="input"
              maxLength={512}
              name="key"
              placeholder={sameEndpoint ? t("emmyKeepCurrentKey") : t("emmyOptionalKey")}
              spellCheck={false}
              type="password"
            />
          </label>
        </div>
      </div>

      {error ? (
        <p className="field-error" role="alert">
          {t("emmyCredentialError")}
        </p>
      ) : null}

      <div className="emmy-connection-footer">
        <p className="setting-description emmy-connection-security">
          <Lock aria-hidden="true" className="size-3.5 shrink-0" />
          <span>{t("emmyCustomApiSecurity")}</span>
        </p>
        <div className="flex shrink-0 items-center gap-2">
          {customApi ? (
            <Button
              aria-label={t("emmyRemoveApi")}
              disabled={busy}
              onClick={() => void clear()}
              type="button"
              variant="ghost"
            >
              <Unplug aria-hidden="true" className="size-4" />
              <span className="hidden sm:inline">{t("emmyRemoveApi")}</span>
            </Button>
          ) : null}
          <button className="btn btn-primary" disabled={busy || invalidEndpoint} type="submit">
            {busy ? t("emmySavingKey") : customApi ? t("emmyUpdateApi") : t("emmyConnectApi")}
          </button>
        </div>
      </div>
    </form>
  );
}
