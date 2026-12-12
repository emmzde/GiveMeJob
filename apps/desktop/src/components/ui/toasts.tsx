import { CircleAlert, CircleCheck, Info, Sparkles, X } from "lucide-react";

import { useToastStore } from "@/app/store/toastStore";
import { t } from "@/lib/i18n";

export function Toasts() {
  const toasts = useToastStore((state) => state.toasts);
  const dismiss = useToastStore((state) => state.dismiss);
  return (
    <div aria-live="polite" className="toasts" role="status">
      {toasts.map((item) => (
        <div className="toast" data-tone={item.tone} key={item.id}>
          {item.tone === "good" ? (
            <CircleCheck aria-hidden="true" />
          ) : item.tone === "bad" ? (
            <CircleAlert aria-hidden="true" />
          ) : item.tone === "emmy" ? (
            <Sparkles aria-hidden="true" />
          ) : (
            <Info aria-hidden="true" />
          )}
          <div className="toast-body">
            <span>{item.title}</span>
            {item.detail ? <span className="toast-detail">{item.detail}</span> : null}
          </div>
          {item.action ? (
            <button
              className="link-button text-[12.5px]"
              onClick={() => {
                item.action?.run();
                dismiss(item.id);
              }}
              type="button"
            >
              {item.action.label}
            </button>
          ) : null}
          <button aria-label={t("close")} className="text-[var(--text-tertiary)] hover:text-[var(--text)]" onClick={() => dismiss(item.id)} type="button">
            <X aria-hidden="true" className="size-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
