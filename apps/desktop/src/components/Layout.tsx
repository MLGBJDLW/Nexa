import { FastWorkspaceProvider } from '../features/computerUse/FastWorkspace';
import { lazy, Suspense, useState, useEffect, useMemo, useRef, type CSSProperties } from 'react';
import { Link, NavLink, Outlet, useLocation, useNavigate } from 'react-router';
import { Search, FolderOpen, MessageCircle, Settings, Brain, BotMessageSquare, ClipboardList, Workflow, Download, AlertCircle, RefreshCw, Radio, Command } from 'lucide-react';
import {
  DndContext,
  PointerSensor,
  KeyboardSensor,
  useSensor,
  useSensors,
  closestCenter,
  type DragEndEvent,
} from '@dnd-kit/core';
import {
  SortableContext,
  useSortable,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
  arrayMove,
} from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import { restrictToVerticalAxis, restrictToParentElement } from '@dnd-kit/modifiers';
import { Logo } from './Logo';
import { railIconMotion, type RailGesture } from './railIconMotion';
import { Tooltip } from './ui';
import { Notifications } from './ui/Notifications';
import { getVersion } from '@tauri-apps/api/app';
import { useTranslation } from '../i18n';
import { useUpdater } from '../lib/useUpdater';
import { RemoteSidebarLink } from '../features/remote/RemoteSidebarLink';
import type { TranslationKey } from '../i18n';
import { UpdateSettingsPanel } from './settings/UpdateSettingsPanel';
import { UpdateActivity } from './ui/UpdateActivity';
import { openCommandPalette } from '../lib/appCommands';
import { NexaPopover, NexaPopoverTrigger, NexaPopoverContent } from './ui/overlay/Popover';
import { AttentionInboxButton } from './chat/AttentionInboxButton';
import { WorkspaceRadialMenu } from './WorkspaceRadialMenu';
import { RemoteScreenStatus } from '../features/remote/RemoteScreenStatus';
import { ComputerUseLauncher } from '../features/computerUse/ComputerUseLauncher';

const PersistentLivePage = lazy(() => import('../pages/LivePage').then(module => ({ default: module.LivePage })));
function LiveSessionHost() {
  const location = useLocation();
  const [visited, setVisited] = useState(location.pathname === '/live');
  const [inline, setInline] = useState(false);
  useEffect(() => {
    if (location.pathname === '/live') setVisited(true);
    setInline(false);
  }, [location.pathname]);
  useEffect(() => {
    const open = () => { setVisited(true); setInline(true); };
    window.addEventListener('nexa:open-live-observation', open);
    return () => window.removeEventListener('nexa:open-live-observation', open);
  }, []);
  return visited ? <Suspense fallback={null}><PersistentLivePage inline={inline} onClose={() => setInline(false)}/></Suspense> : null;
}

function useAppVersion() {
  const [version, setVersion] = useState('');
  useEffect(() => { getVersion().then(setVersion).catch(() => {}); }, []);
  return version;
}

const NAV_ORDER_KEY = 'sidebar-nav-order';
const LAST_ROUTE_KEY = 'last-route';
const WALLPAPER_ADAPTED_PAGE_ROUTES = ['/settings', '/tasks', '/workflows'] as const;
const UNIFIED_READING_CANVAS_ROUTES = ['/', '/sources', '/knowledge'] as const;

type NavItem = { to: string; labelKey: TranslationKey; icon: typeof Search; gesture: RailGesture };

const CANONICAL_NAV_ITEMS: NavItem[] = [
  { to: '/', labelKey: 'nav.search', icon: Search, gesture: 'search' },
  { to: '/sources', labelKey: 'nav.sources', icon: FolderOpen, gesture: 'sources' },
  { to: '/knowledge', labelKey: 'nav.knowledge', icon: Brain, gesture: 'knowledge' },
  { to: '/live', labelKey: 'live.title', icon: Radio, gesture: 'live' },
  { to: '/chat', labelKey: 'nav.chat', icon: MessageCircle, gesture: 'chat' },
  { to: '/tasks', labelKey: 'nav.tasks', icon: ClipboardList, gesture: 'tasks' },
  { to: '/workflows', labelKey: 'nav.workflows', icon: Workflow, gesture: 'workflows' },
];

function loadOrderedNavItems(): NavItem[] {
  try {
    const raw = localStorage.getItem(NAV_ORDER_KEY);
    if (!raw) return CANONICAL_NAV_ITEMS;
    const saved = JSON.parse(raw);
    if (!Array.isArray(saved)) return CANONICAL_NAV_ITEMS;
    const byRoute = new Map(CANONICAL_NAV_ITEMS.map((it) => [it.to, it]));
    const seen = new Set<string>();
    const ordered: NavItem[] = [];
    for (const to of saved) {
      if (typeof to !== 'string') continue;
      const item = byRoute.get(to);
      if (item && !seen.has(to)) {
        ordered.push(item);
        seen.add(to);
      }
    }
    // Append any canonical items not in saved order (forward-compat).
    for (const item of CANONICAL_NAV_ITEMS) {
      if (!seen.has(item.to)) ordered.push(item);
    }
    return ordered;
  } catch {
    return CANONICAL_NAV_ITEMS;
  }
}

function isWallpaperAdaptedPageRoute(pathname: string): boolean {
  return WALLPAPER_ADAPTED_PAGE_ROUTES.some((route) => (
    pathname === route || pathname.startsWith(`${route}/`)
  ));
}

function isUnifiedReadingCanvasRoute(pathname: string): boolean {
  return UNIFIED_READING_CANVAS_ROUTES.some((route) => (
    pathname === route || pathname.startsWith(`${route}/`)
  ));
}

/* ── Sortable nav item ────────────────────────────────────────────── */
interface SortableNavItemProps {
  item: NavItem;
  label: string;
  isCurrentPage: boolean;
}

function SortableNavItem({ item, label, isCurrentPage }: SortableNavItemProps) {
  const Icon = item.icon;
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: item.to });

  const style: CSSProperties = {
    transform: CSS.Transform.toString(transform),
    transition,
    opacity: isDragging ? 0.5 : 1,
    zIndex: isDragging ? 10 : undefined,
  };

  return (
    <div ref={setNodeRef} style={style} {...attributes} {...listeners} className="mx-auto grid w-10">
      <Tooltip content={label} side="right" delay={180}>
        <Link
          {...railIconMotion(item.gesture)}
          to={item.to}
          aria-label={label}
          aria-current={isCurrentPage ? 'page' : undefined}
          className={
            `grid size-10 place-items-center rounded-md transition-colors duration-fast ease-out
            ${isCurrentPage
              ? 'bg-accent-subtle text-accent-hover'
              : 'text-text-secondary hover:bg-surface-2 hover:text-text-primary'
            }`
          }
        >
          <Icon className="h-4.5 w-4.5 shrink-0" />
        </Link>
      </Tooltip>
    </div>
  );
}

/* ── Layout ───────────────────────────────────────────────────────── */
export function Layout() {
  const { t } = useTranslation();
  const appVersion = useAppVersion();
  const updater = useUpdater(true);
  const location = useLocation();

  const navigate = useNavigate();
  const [navItems, setNavItems] = useState<NavItem[]>(() => loadOrderedNavItems());

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  const navIds = useMemo(() => navItems.map((it) => it.to), [navItems]);

  const handleDragEnd = (event: DragEndEvent) => {
    const { active, over } = event;
    if (!over || active.id === over.id) return;
    setNavItems((prev) => {
      const oldIndex = prev.findIndex((it) => it.to === active.id);
      const newIndex = prev.findIndex((it) => it.to === over.id);
      if (oldIndex < 0 || newIndex < 0) return prev;
      const next = arrayMove(prev, oldIndex, newIndex);
      try {
        localStorage.setItem(NAV_ORDER_KEY, JSON.stringify(next.map((it) => it.to)));
      } catch { /* noop */ }
      return next;
    });
  };

  // Persist the last visited route on every location change.
  useEffect(() => {
    try {
      localStorage.setItem(LAST_ROUTE_KEY, location.pathname + location.search);
    } catch { /* noop */ }
  }, [location.pathname, location.search]);

  // On initial mount, if we landed on the default '/' route but the user
  // was somewhere else last session, restore that route.
  const didInitialRedirect = useRef(false);
  useEffect(() => {
    if (didInitialRedirect.current) return;
    didInitialRedirect.current = true;
    try {
      const saved = localStorage.getItem(LAST_ROUTE_KEY);
      if (saved && saved !== '/' && location.pathname === '/') {
        navigate(saved, { replace: true });
      }
    } catch { /* noop */ }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const updateLabel = updater.status === 'available'
    ? t('update.version', { version: updater.version ?? '' })
    : updater.status === 'downloading'
      ? updater.progress === 100 ? t('update.installing')
        : `${t('update.downloading')}${updater.progress === undefined ? '' : ` ${updater.progress}%`}`
      : updater.status === 'ready'
        ? t('update.ready')
        : updater.status === 'error'
          ? t('update.error')
          : updater.status === 'up-to-date'
            ? t('update.upToDate')
            : t('update.checkNow');
  const [UpdateIcon, updateGesture] = updater.status === 'available'
    ? [Download, 'download'] as const
    : updater.status === 'error' ? [AlertCircle, 'vibrate'] as const : [RefreshCw, 'refresh'] as const;
  const mainThemeSurface = location.pathname.startsWith('/chat')
    ? 'transparent'
    : isWallpaperAdaptedPageRoute(location.pathname)
      ? 'page'
      : 'content';
  const unifiedReadingCanvas = isUnifiedReadingCanvasRoute(location.pathname);

  return (
    <FastWorkspaceProvider>
      <div
      className="relative flex h-full min-h-0 overflow-hidden bg-surface-0 text-text-primary"
      data-theme-surface="workspace"
      data-workspace-context="true"
    >
      {/* Sidebar */}
      <aside
        className="workspace-rail relative z-10 flex w-14 shrink-0 flex-col overflow-hidden border-r border-border bg-surface-1"
        aria-label={t('nav.mainNav')}
        data-testid="app-navigation-rail"
      >
        {/* Branding */}
        <div className="grid h-14 shrink-0 place-items-center">
          <Tooltip content={t('app.name')} side="right" delay={180}>
            <NavLink {...railIconMotion('logo')} to="/" aria-label={t('app.name')} className="grid h-10 w-10 place-items-center rounded-md hover:bg-surface-2">
              <Logo size={22} decorative />
            </NavLink>
          </Tooltip>
        </div>

        {/* Navigation */}
        <div className="grid shrink-0 place-items-center pb-2">
          <Tooltip content={t('nav.commandPalette')} side="right" delay={180}>
            <button {...railIconMotion('command')} type="button" data-testid="open-command-palette" aria-label={t('nav.commandPalette')} onClick={openCommandPalette} className="grid h-10 w-10 place-items-center rounded-lg text-text-secondary hover:bg-surface-2 hover:text-text-primary"><Command size={18} /></button>
          </Tooltip>
        </div>
        <nav className="min-h-0 flex-1 space-y-0.5 overflow-x-hidden overflow-y-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden" role="navigation">
          <DndContext
            sensors={sensors}
            collisionDetection={closestCenter}
            modifiers={[restrictToVerticalAxis, restrictToParentElement]}
            onDragEnd={handleDragEnd}
          >
            <SortableContext items={navIds} strategy={verticalListSortingStrategy}>
              {navItems.map((item) => {
                const label = t(item.labelKey);
                const isCurrentPage = item.to === '/'
                      ? location.pathname === item.to
                      : location.pathname === item.to || location.pathname.startsWith(`${item.to}/`);
                return (
                  <SortableNavItem
                    key={item.to}
                    item={item}
                    label={label}
                    isCurrentPage={isCurrentPage}
                  />
                );
              })}
            </SortableContext>
          </DndContext>
        </nav>

        {/* Footer tools */}
        <div className="flex shrink-0 flex-col items-center border-t border-border" data-theme-density-part="rail-footer">
          <AttentionInboxButton />
          <ComputerUseLauncher />
          <RemoteSidebarLink />
          <Tooltip content={t('nav.settings')} side="right" delay={180}>
            <NavLink
              {...railIconMotion('settings')}
              to="/settings"
              aria-label={t('nav.settings')}
              className={({ isActive }) => `grid h-10 w-10 place-items-center rounded-md transition-colors ${isActive ? 'bg-accent-subtle text-accent-hover' : 'text-text-tertiary hover:bg-surface-2 hover:text-text-primary'}`}
            >
              <Settings className="h-4.5 w-4.5" />
            </NavLink>
          </Tooltip>
          <NexaPopover>
            <Tooltip content={appVersion ? `${updateLabel} · v${appVersion}` : updateLabel} side="right" delay={180}>
              <NexaPopoverTrigger asChild>
                <button
                  {...railIconMotion(updateGesture)}
                  type="button"
                  data-testid="sidebar-update-toggle"
                  aria-label={updateLabel}
                  data-update-status={updater.status}
                  className={`relative grid h-10 w-10 place-items-center rounded-md transition-colors hover:bg-surface-2 ${updater.status === 'error' ? 'text-danger' : updater.status === 'available' ? 'text-warning' : updater.status === 'ready' ? 'text-success' : 'text-text-tertiary hover:text-text-primary'}`}
                >
                  {updater.status === 'checking' || updater.status === 'downloading' || updater.status === 'ready'
                    ? <UpdateActivity status={updater.status === 'downloading' && updater.progress === 100 ? 'installing' : updater.status} progress={updater.progress} />
                    : <UpdateIcon className="h-4.5 w-4.5" />}
                  {(updater.status === 'available' || updater.status === 'ready') && (
                    <span className="absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full bg-current shadow-[0_0_7px_currentColor]" />
                  )}
                </button>
              </NexaPopoverTrigger>
            </Tooltip>
            <NexaPopoverContent side="right" align="end" aria-label={t('update.appUpdate')} className="max-h-[min(85dvh,760px)] w-[min(560px,calc(100vw-5rem))] overflow-y-auto rounded-xl border border-border bg-surface-1 p-3 text-text-primary shadow-xl" data-testid="sidebar-update-panel">
              <UpdateSettingsPanel appVersion={appVersion} updater={updater} />
            </NexaPopoverContent>
          </NexaPopover>
        </div>
      </aside>

      {/* Main content */}
      <div className="relative z-10 flex min-h-0 min-w-0 flex-1 flex-col">
      <div id="workspace-capture-controls" className="flex shrink-0 flex-wrap items-center justify-end gap-x-4 border-b border-border/60 bg-surface-1 px-2 empty:hidden">
        <RemoteScreenStatus />
      </div>
      <main
        className="relative z-10 flex-1 min-w-0 min-h-0 overflow-y-auto"
        data-theme-surface={mainThemeSurface}
        data-theme-unified-canvas={unifiedReadingCanvas ? 'true' : undefined}
      >
        <Outlet />
        <LiveSessionHost />
      </main>
      </div>

      {/* Floating AI button */}
      {!location.pathname.startsWith('/chat') &&
        !(location.pathname === '/knowledge' && new URLSearchParams(location.search).get('tab') === 'map') && (
        <button
          onClick={() => navigate('/chat')}
          aria-label={t('chat.askAi')}
          className="fixed bottom-4 right-4 z-40 p-2.5 rounded-full sm:bottom-6 sm:right-6 sm:p-3
            bg-accent text-white shadow-lg
            hover:bg-accent-hover transition-colors duration-200 cursor-pointer"
          title={t('chat.askAi')}
        >
          <BotMessageSquare size={22} />
        </button>
      )}
      </div>
      <Notifications />
      <WorkspaceRadialMenu />
    </FastWorkspaceProvider>
  );
}
