import { QueryClientProvider } from "@tanstack/react-query";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "@/app/App";
import { AppErrorBoundary } from "@/app/AppErrorBoundary";
import { appQueryClient } from "@/app/queryClient";
import { useAppUiStore } from "@/app/store/appUiStore";
import { applyDocumentTheme, resolveTheme } from "@/app/theme";
// Bundle both weight and optical-size axes for the Latin and Cyrillic UI.
import "@fontsource-variable/inter/standard.css";
import "@fontsource-variable/jetbrains-mono";
import "@/styles/index.css";
import "@/styles/workspace.css";
import "@/styles/shell.css";
import "@/styles/commands.css";
import "@/styles/jobs.css";
import "@/styles/assistant.css";
import "@/styles/emmy-mascot.css";
import "@/styles/oled.css";
import "@/styles/motion.css";
import "@/styles/navigation-motion.css";

applyDocumentTheme(
  document.documentElement,
  resolveTheme(useAppUiStore.getState().theme, window.matchMedia("(prefers-color-scheme: dark)").matches),
);

const appRoot = document.getElementById("root");

if (!appRoot) {
  throw new Error("Root element was not found");
}

createRoot(appRoot).render(
  <StrictMode>
    <QueryClientProvider client={appQueryClient}>
      <AppErrorBoundary>
        <App />
      </AppErrorBoundary>
    </QueryClientProvider>
  </StrictMode>,
);
