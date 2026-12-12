import { create } from "zustand";

export type ToastTone = "neutral" | "good" | "bad" | "emmy";

export interface Toast {
  id: number;
  tone: ToastTone;
  title: string;
  detail?: string;
  action?: { label: string; run(): void };
}

interface ToastState {
  toasts: Toast[];
  push(toast: Omit<Toast, "id">): number;
  dismiss(id: number): void;
}

let nextToastId = 1;
const TOAST_LIFETIME_MS = 5_000;

export const useToastStore = create<ToastState>((set, get) => ({
  toasts: [],
  push(toast) {
    const id = nextToastId++;
    set({ toasts: [...get().toasts.slice(-3), { ...toast, id }] });
    if (typeof window !== "undefined") {
      window.setTimeout(() => get().dismiss(id), toast.action ? TOAST_LIFETIME_MS * 1.6 : TOAST_LIFETIME_MS);
    }
    return id;
  },
  dismiss(id) {
    set({ toasts: get().toasts.filter((toast) => toast.id !== id) });
  },
}));

export function toast(title: string, options: Omit<Toast, "id" | "title" | "tone"> & { tone?: ToastTone } = {}): void {
  useToastStore.getState().push({ tone: options.tone ?? "neutral", title, ...options });
}
