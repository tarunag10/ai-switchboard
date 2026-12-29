import React from "react";
import ReactDOM from "react-dom/client";
import * as Sentry from "@sentry/react";
import Clarity from "@microsoft/clarity";
import { preloadPlatformInfo } from "./lib/platformInfo";
import { remoteTelemetryEnabled } from "./lib/localMode";
import { sanitizeSentryEvent } from "./lib/telemetryRedaction";
import "./styles/tokens.css";
import "./styles/repo-map.css";
import "./styles/app-shell.css";
import "./styles/tray-shell.css";
import "./styles/home-panels.css";
import "./styles/savings.css";
import "./styles/optimize.css";
import "./styles/components-a.css";
import "./styles/components-b.css";
import "./styles/workbench.css";
import "./styles.css";
import "./switchboard-theme.css";
import "./styles/design-system.css";

const telemetryEnabled = remoteTelemetryEnabled();
const isEEA = Intl.DateTimeFormat().resolvedOptions().timeZone.startsWith("Europe/");

// Clarity is only enabled outside the EEA/UK to avoid GDPR consent requirements.
// Microsoft's own FAQ confirms explicit consent is required for EEA users.
if (telemetryEnabled && !isEEA && import.meta.env.VITE_CLARITY_PROJECT_ID) {
  Clarity.init(import.meta.env.VITE_CLARITY_PROJECT_ID);
  Clarity.consent(!document.hidden);
  document.addEventListener("visibilitychange", () => {
    Clarity.consent(!document.hidden);
  });
}

if (telemetryEnabled && import.meta.env.VITE_SENTRY_DSN) {
  Sentry.init({
    dsn: import.meta.env.VITE_SENTRY_DSN,
    integrations: [Sentry.browserTracingIntegration()],
    tracesSampleRate: 0.1,
    // ErrorBoundary and browser integrations can observe errors outside the
    // explicit category-only capture helpers. Strip raw messages, stacks,
    // breadcrumbs, request data, and user context before the event leaves the
    // process.
    beforeSend: sanitizeSentryEvent,
  });
}

function hideBootLoading() {
  const bootLoading = document.getElementById("boot-loading");
  if (!bootLoading) {
    return;
  }
  bootLoading.classList.add("boot-loading--done");
  window.setTimeout(() => {
    bootLoading.remove();
  }, 280);
}

window.addEventListener("headroom:boot-complete", () => {
  window.requestAnimationFrame(() => {
    hideBootLoading();
  });
});

// Platform-aware copy (base name vs macOS-suffixed name from backend) is
// resolved from the backend before the app module graph is imported, so
// module-level copy constants (uninstall disclosure, legal text, connector
// alerts) are computed with the right platform value on first paint.
async function bootstrap() {
  await preloadPlatformInfo();
  const { default: App } = await import("./App");
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      {telemetryEnabled ? (
        <Sentry.ErrorBoundary fallback={<p>Something went wrong.</p>}>
          <App />
        </Sentry.ErrorBoundary>
      ) : (
        <App />
      )}
    </React.StrictMode>
  );
}

void bootstrap();
