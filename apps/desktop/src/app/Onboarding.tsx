import { useState } from "react";
import { ArrowRight, LockKeyhole, Minus, Moon, Sun, X } from "lucide-react";
import { useAppUiStore } from "@/app/store/appUiStore";
import { Button } from "@/components/ui/button";
import { Switch, Segmented } from "@/components/ui/controls";
import { ResourceState } from "@/components/ui/resource";
import { EmmyMascot } from "@/features/emmy/EmmyMascot";
import { useAppSettings, useSaveSettings } from "@/features/sync/hooks";
import { onboardingSchedule } from "@/features/sync/presentation";
import { t, type AppLocale } from "@/lib/i18n";
import { isDesktop } from "@/lib/ipc";
import { desktopWindow } from "@/lib/tauri/window";

export function Onboarding({ upgrade }: { upgrade: boolean }) {
  const { language, setLanguage, completeWelcome, theme, setTheme } = useAppUiStore();
  const settings = useAppSettings();
  const save = useSaveSettings();
  const [sync, setSync] = useState(false);
  const [updates, setUpdates] = useState(false);
  const [privacy, setPrivacy] = useState(upgrade);
  function next() {
    if (!privacy) {
      setPrivacy(true);
      return;
    }
    if (!isDesktop()) {
      completeWelcome();
      return;
    }
    if (settings.data)
      save.mutate(
        { ...settings.data, onboardingCompleted: true, syncAuto: sync, checkUpdates: updates },
        { onSuccess: completeWelcome },
      );
  }
  return (
    <main className="onboarding">
      <header className="titlebar" data-tauri-drag-region>
        <div className="titlebar-brand" data-tauri-drag-region>
          <img src="/brand/mark-56.png" alt="" />
          GiveMeJob!
        </div>
        {isDesktop() && (
          <div className="window-controls ml-auto">
            <button
              className="window-button"
              aria-label={t("windowMinimize")}
              onClick={() => void desktopWindow.minimize()}
            >
              <Minus />
            </button>
            <button
              className="window-button window-button-close"
              aria-label={t("windowClose")}
              onClick={() => void desktopWindow.close()}
            >
              <X />
            </button>
          </div>
        )}
      </header>
      <div className="onboarding-stage">
        <div className="welcome-layout" data-step={privacy ? "privacy" : "intro"}>
          <div className="welcome-art">
            <EmmyMascot interactive trackPointer state={privacy ? "listening" : "idle"} className="onboarding-mascot" />
          </div>
          <div className="onboarding-card">
            <div className="flex items-center justify-between gap-2">
              <div className="welcome-progress" aria-hidden>
                {!upgrade && (
                  <>
                    <span />
                    <span data-active={privacy} />
                  </>
                )}
              </div>
              <Button
                aria-label={t(theme === "dark" ? "themeLight" : "themeDark")}
                icon
                variant="ghost"
                onClick={() => setTheme(theme === "dark" ? "light" : "dark")}
              >
                {theme === "dark" ? <Sun /> : <Moon />}
              </Button>
              <Segmented<AppLocale>
                label={t("language")}
                value={language}
                options={[
                  { value: "ru", label: "Русский" },
                  { value: "en", label: "English" },
                ]}
                onChange={setLanguage}
              />
            </div>
            <div className="welcome-step" key={String(privacy)}>
              <h1 className="onboarding-title">
                {upgrade ? t("upgradeTitle") : privacy ? t("privacyTitle") : t("welcomeTitle")}
              </h1>
              {upgrade && <p className="onboarding-lead">{t("upgradeCopy")}</p>}
              {!privacy ? (
                <>
                  <p className="onboarding-lead">{t("welcomeCopy")}</p>
                  <p className="welcome-privacy muted">
                    <LockKeyhole aria-hidden />
                    {t("resumePrivacy")}
                  </p>
                </>
              ) : (
                <>
                  <div className="panel px-4">
                    {(
                      [
                        [t("autoSync"), onboardingSchedule(settings.data), sync, setSync],
                        [t("autoUpdate"), t("consentUpdate"), updates, setUpdates],
                      ] as const
                    ).map(([title, hint, checked, onChange]) => {
                      return (
                        <div key={title} className="setting-row">
                          <div className="setting-text">
                            <p className="setting-title">{title}</p>
                            <p className="setting-description">{hint}</p>
                          </div>
                          <Switch checked={checked} label={title} onChange={onChange} />
                        </div>
                      );
                    })}
                  </div>
                  <p className="muted">{t(upgrade ? "syncExplanation" : "startWithoutSync")}</p>
                </>
              )}
            </div>
            <ResourceState queries={[settings]} />
            {save.isError && (
              <p role="alert" className="field-error">
                {t("settingsSaveFailed")}
              </p>
            )}
            <div className="flex items-center gap-2">
              {privacy && !upgrade && <Button onClick={() => setPrivacy(false)}>{t("back")}</Button>}
              <Button
                className="flex-1"
                size="lg"
                disabled={!settings.data || save.isPending}
                variant="primary"
                onClick={next}
              >
                {privacy ? (sync || updates ? t("welcomeStart") : t("offlineStart")) : t("next")}
                <ArrowRight aria-hidden />
              </Button>
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}
