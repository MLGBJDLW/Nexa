import { useState, useEffect, type ComponentType, type ReactNode } from "react";
import {
  createBrowserRouter,
  createRoutesFromElements,
  Link,
  Navigate,
  Outlet,
  Route,
  useLocation,
  useNavigate,
  useRouteError,
} from "react-router";
import { RouterProvider } from "react-router/dom";
import { listen } from "@tauri-apps/api/event";
import { motion, MotionConfig, useReducedMotion } from "framer-motion";
import { I18nProvider, useTranslation } from "./i18n";
import { ErrorBoundary, ErrorScreen } from "./components/ErrorBoundary";
import { Layout } from "./components/Layout";
import { AppWindowFrame } from "./components/AppWindowFrame";

import { CommandPalette } from "./components/CommandPalette";
import { StreamProvider, useStreamConnection } from "./lib/StreamProvider";
import { useExternalAgentRegistry } from './lib/externalAgentRegistry';
import { connectEventSubscriptions } from './lib/eventSubscriptions';
import { packageSettingsSurface } from './features/settings/packageSettingsSurfaces';
import type { TranslationKey } from './i18n';
import { StartupSplash } from './components/ui/StartupSplash';
import { Button } from './components/ui/Button';
import { FilePreviewProvider } from "./features/preview";
import { BrowserDock } from "./features/browser";
import * as api from "./lib/api";
import { useAutoCompile } from "./lib/useAutoCompile";
import { useAutoHealthCheck } from "./lib/useAutoHealthCheck";
import { useKnowledgeInsights } from "./lib/useKnowledgeInsights";
import { InteractionSync } from './lib/InteractionSync';

/* ── Page transition wrapper ─────────────────────────────────────── */
function PageTransition({ children }: { children: ReactNode }) {
  const shouldReduceMotion = useReducedMotion();

  if (shouldReduceMotion) {
    return <div className="h-full min-h-0">{children}</div>;
  }

  return (
    <motion.div
      initial={{ opacity: 0, y: 6 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.2, ease: [0.16, 1, 0.3, 1] }}
      className="h-full min-h-0"
    >
      {children}
    </motion.div>
  );
}

function NotFoundPage() {
  const { t } = useTranslation();

  return (
    <div className="flex-1 flex flex-col items-center justify-center gap-4">
      <p className="text-4xl font-bold text-text-primary">404</p>
      <p className="text-sm text-text-tertiary">{t('app.pageNotFound')}</p>
      <Link to="/" className="px-4 py-2 rounded-lg bg-accent text-white text-sm hover:bg-accent/90 transition-colors">
        {t('app.goHome')}
      </Link>
    </div>
  );
}

function PageLoader({ errorKey, onRetry }: { errorKey?: TranslationKey; onRetry?: () => void } = {}) {
  const { t } = useTranslation();
  return (
    <StartupSplash label={t('common.loading')}>
      {errorKey ? (
        <div className="max-w-sm space-y-4 px-6 text-center">
          <p role="alert" className="text-sm leading-6">{t(errorKey)}</p>
          <Button variant="primary" onClick={onRetry}>{t('common.retry')}</Button>
        </div>
      ) : <span className="startup-splash__tagline">{t('app.startupPreparing')}</span>}
    </StartupSplash>
  );
}

function withPageTransition(Component: ComponentType) {
  return function Page() {
    return <PageTransition><Component /></PageTransition>;
  };
}

function InitialRouteLoader() {
  const location = useLocation();
  return (
      <AppWindowFrame area={location.pathname === '/' ? 'home' : 'task'}><PageLoader /></AppWindowFrame>
  );
}

function RouteErrorScreen() {
  const error = useRouteError();
  return <ErrorScreen error={error instanceof Error ? error : new Error(String(error))} />;
}

function AppShell() {
  useExternalAgentRegistry();
  // `null` = still loading; `true`/`false` = known state.
  const [wizardCompleted, setWizardCompleted] = useState<boolean | null>(null);
  const [startupError, setStartupError] = useState(false);
  const [startupAttempt, setStartupAttempt] = useState(0);
  const streamConnection = useStreamConnection();
  const startupReady = wizardCompleted !== null && streamConnection.state.status === 'ready';
  const location = useLocation();
  const navigate = useNavigate();

  useAutoCompile(startupReady);
  useAutoHealthCheck(startupReady && wizardCompleted === true);
  useKnowledgeInsights(startupReady && wizardCompleted === true);

  useEffect(() => {
    let active = true;
    const timeout = setTimeout(() => {
      if (active) setStartupError(true);
    }, 10_000);
    void api.getWizardState().then(state => {
      if (active) {
        setStartupError(false);
        setWizardCompleted(state == null ? true : Boolean(state.completed));
      }
    }).catch(() => {
      if (active) setStartupError(true);
    }).finally(() => clearTimeout(timeout));
    return () => { active = false; clearTimeout(timeout); };
  }, [startupAttempt]);

  const retryStartup = () => {
    if (streamConnection.state.status !== 'ready') streamConnection.retry();
    if (startupError) {
      setStartupError(false);
      setStartupAttempt(attempt => attempt + 1);
    }
  };

  // Re-check whenever we think the wizard is incomplete.  This is a
  // belt-and-braces backstop: in practice WizardPage pushes the new state via
  // outlet context on success, so this refetch is a no-op.  Idempotent —
  // once `wizardCompleted === true`, the guard in the effect short-circuits
  // and no loop is possible.
  useEffect(() => {
    let active = true;
    if (wizardCompleted === false) {
      api.getWizardState()
        .then(state => { if (active) setWizardCompleted(state == null ? true : Boolean(state.completed)); })
        .catch(() => {});
    }
    return () => { active = false; };
  }, [location.pathname, wizardCompleted]);

  useEffect(() => {
    return connectEventSubscriptions([
      active => listen('companion://open-settings', () => {
        if (active()) navigate(packageSettingsSurface('companion', false)!.href);
      }),
      active => listen<string>('companion://open-task', ({ payload }) => {
        if (active() && payload) navigate(`/chat/${encodeURIComponent(payload)}`);
      }),
    ], () => {}).stop;
  }, [navigate]);

  return (
      <MotionConfig reducedMotion="user">
        <FilePreviewProvider>
          <AppWindowFrame area={location.pathname === '/' ? 'home' : 'task'}>
            {startupReady && <CommandPalette />}
            {startupReady && <InteractionSync />}
            {startupReady && wizardCompleted === false && location.pathname !== '/wizard' && (
              <Navigate to="/wizard" replace />
            )}
            <div
              data-testid="app-workspace"
              className="flex h-full min-h-0 min-w-0 overflow-hidden"
            >
              <div className="h-full min-h-0 min-w-0 flex-1">
                {!startupReady ? (
                  <PageLoader errorKey={startupError ? 'app.startupWaiting' : streamConnection.state.status === 'error' ? 'app.startupConnectionFailed' : undefined} onRetry={retryStartup} />
                ) : (
                  <Outlet context={{ setWizardCompleted } satisfies AppShellOutletContext} />
                )}
              </div>
              {startupReady && <GlobalBrowserDock />}
            </div>
          </AppWindowFrame>
        </FilePreviewProvider>
      </MotionConfig>
  );
}

function GlobalBrowserDock() {
  const location = useLocation();
  const [open, setOpen] = useState(false);
  if (location.pathname.startsWith('/chat')) return null;
  return (
    <BrowserDock
      open={open}
      conversationId="nexa-global-browser-workspace"
      onOpenChange={setOpen}
    />
  );
}

/** Outlet context exposed by {@link AppShell} to nested routes (e.g. WizardPage). */
export type AppShellOutletContext = {
  setWizardCompleted: (completed: boolean) => void;
};

const router = createBrowserRouter(
  createRoutesFromElements(
    <>
      <Route path="/fast-drawing" hydrateFallbackElement={null} lazy={async () => {
        return { Component: (await import('./features/computerUse/DesktopDrawing')).DesktopDrawing };
      }} />
      <Route path="/fast-pointer-reply" hydrateFallbackElement={null} lazy={async () => {
        const { FastPointerReplyPage } = await import('./features/computerUse/FastPointerReply');
        return { Component: FastPointerReplyPage };
      }} />
      <Route path="/desktop-control-status" ErrorBoundary={RouteErrorScreen} hydrateFallbackElement={null} lazy={async () => {
        const { DesktopControlStatusPage } = await import('./pages/DesktopControlStatusPage');
        return { Component: DesktopControlStatusPage };
      }} />
      <Route
        path="/companion"
        ErrorBoundary={RouteErrorScreen}
        hydrateFallbackElement={null}
        lazy={async () => {
          const { CompanionWindowPage } = await import("./pages/CompanionWindowPage");
          return { Component: () => (
            <MotionConfig reducedMotion="user"><CompanionWindowPage /></MotionConfig>
          ) };
        }}
      />
      <Route element={<AppShell />} HydrateFallback={InitialRouteLoader} ErrorBoundary={RouteErrorScreen}>
        <Route path="/wizard" lazy={async () => ({ Component: (await import("./pages/WizardPage")).WizardPage })} />
        <Route element={<Layout />}>
          <Route path="/" lazy={async () => ({ Component: withPageTransition((await import("./pages/SearchPage")).SearchPage) })} />
          <Route path="/sources" lazy={async () => ({ Component: withPageTransition((await import("./pages/SourcesPage")).SourcesPage) })} />
          <Route path="/playbooks" element={<Navigate to="/knowledge?tab=collections" replace />} />
          <Route path="/collections" element={<Navigate to="/knowledge?tab=collections" replace />} />
          <Route path="/knowledge" lazy={async () => ({ Component: withPageTransition((await import("./pages/KnowledgePage")).KnowledgePage) })} />
          <Route path="/live" element={null} />
          <Route path="/remote" lazy={async () => ({ Component: withPageTransition((await import("./pages/RemotePage")).RemotePage) })} />
          <Route path="/chat/:conversationId?" lazy={async () => ({ Component: withPageTransition((await import("./pages/ChatPage")).ChatPage) })} />
          <Route path="/tasks" lazy={async () => ({ Component: withPageTransition((await import("./pages/TaskCenterPage")).TaskCenterPage) })} />
          <Route path="/workflows" lazy={async () => ({ Component: withPageTransition((await import("./pages/WorkflowsPage")).WorkflowsPage) })} />
          <Route path="/settings" lazy={async () => ({ Component: withPageTransition((await import("./pages/SettingsPage")).SettingsPage) })} />
          <Route path="*" element={<PageTransition><NotFoundPage /></PageTransition>} />
        </Route>
      </Route>
    </>
  ),
);

function App() {
  return (
    <ErrorBoundary>
      <I18nProvider>
        <StreamProvider>
          <RouterProvider router={router} />
        </StreamProvider>
      </I18nProvider>
    </ErrorBoundary>
  );
}

export default App;
