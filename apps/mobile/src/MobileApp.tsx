import { NativeError, nativeErrorDetail } from '../../desktop/src/features/remote/nativeError';
import { useOverlayPalette } from './useOverlayPalette';
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { convertFileSrc, invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { LoadingMark } from '../../desktop/src/components/ui/StartupSplash';
import { ArrowRight, Check, ChevronDown, FolderOpen, Loader2, Monitor, Plus, Radio, ScanLine, Settings, Smartphone } from 'lucide-react';
import { Logo } from '../../desktop/src/components/Logo';
import { ThemeBackdrop } from '../../desktop/src/components/ThemeBackdrop';
import type { AppearanceRegistry } from '../../desktop/src/lib/api';
import { useRemoteAppearance } from '../../desktop/src/features/remote/useRemoteAppearance';
import { useTranslation } from '../../desktop/src/i18n';
import { MobileChatHeader, MobileDialog, type MobileChatPresentation } from '../../desktop/src/features/remote/MobileChatShell';
import type { RemoteConnection } from '../../desktop/src/features/remote/remoteClient';
import { hostLabel, NativeClient, type NativeHost } from './nativeClient';
import type { PhoneSettings } from './localClient';
import { phoneChatProjects } from './phoneChatProjects';
import { PhoneFiles } from './PhoneFiles';
import { WorkspaceSheet, desktopProjects, sharesWorkspace } from './WorkspaceSheet';

const LocalChat = lazy(() => import('./LocalChat').then(module => ({ default: module.LocalChat })));
const ComputerChat = lazy(() => import('./ComputerChat'));
const PhoneSettingsSheet = lazy(() => import('./PhoneSettingsSheet'));
export interface PhoneConnection { id: string; name: string; provider: string; model: string; defaultSelection?: { model: string }; baseUrl: string | null; supportsDeepseekSearch?: boolean; supportsBailianSearch?: boolean; syncedWith?: string[] }
export interface ConnectionSyncSummary { supported: boolean; checkedAt: string; connections: number; received: number; sent: number; conflicts: number; deviceOnly: number }
export interface PhoneCapabilities { accessibility: boolean; accessibilityEnabled?: boolean; accessibilityStatus?: 'connected' | 'disconnected' | 'disabled'; notifications: boolean; taskNotifications?: boolean; restrictedSettingsMayApply?: boolean; batteryOptimized?: boolean; backgroundRestricted?: boolean; manufacturer?: string; androidVersion?: number; screenCapture?: boolean; screenLocked?: boolean; screenInteractive?: boolean; assistantOverlay?: boolean; remoteControlHost?: string }
export type PhoneSettingsGroup = 'duplex' | 'computer' | 'permissions';
export interface MobileState { computerUseMode?: 'standard' | 'fast'; experimentalCodeMode?: boolean; appearance?: AppearanceRegistry; version: string; settings: PhoneSettings | null; activeConnectionId?: string | null; connections?: PhoneConnection[]; connectionSync?: Record<string, ConnectionSyncSummary>; hosts: NativeHost[]; capabilities: PhoneCapabilities }

async function resolvePhoneThemeMedia(assetId: string) {
  const asset = await invoke<{ path: string; mediaType: string }>('mobile_local', { action: 'appearanceBackground', input: { assetId } });
  return { url: convertFileSrc(asset.path), mediaType: asset.mediaType };
}

export function MobileApp() {
  const { t } = useTranslation();
  const [state, setState] = useState<MobileState | null>(null);
  const [target, setTarget] = useState(() => localStorage.getItem('nexa.mobile.target') || 'phone');
  const [setupSkipped, setSetupSkipped] = useState(() => localStorage.getItem('nexa.mobile.setupSkipped') === 'true');
  const [workspaceOpen, setWorkspaceOpen] = useState(false);
  const [shareWorkspace,setShareWorkspace] = useState(false);
  const [settingsGroup, setSettingsGroup] = useState<PhoneSettingsGroup>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [controlTarget, setControlTarget] = useState<string>();
  const [pendingControl,setPendingControl]=useState(false);
  useEffect(()=>{ setControlTarget(value=>value===target?value:undefined); },[target]);
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  const [targetsOpen, setTargetsOpen] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [notificationTarget, setNotificationTarget] = useState<MobileChatPresentation['notificationTarget']>(null);
  const [openMeeting, setOpenMeeting] = useState(false);
  const [quickAction, setQuickAction] = useState<'notes' | 'voice' | 'schedule' | null>(null);
  const scanShortcut = useRef(false);
  const [sharePending, setSharePending] = useState(false);
  const [overlayDraft, setOverlayDraft] = useState('');
  const consumeOverlayDraft = useCallback(() => setOverlayDraft(''), []);
  const notificationRequest = useRef<Promise<(NonNullable<MobileChatPresentation['notificationTarget']> & {meeting?: boolean; draft?: string; shared?: boolean; shortcut?: 'notes' | 'voice' | 'pair' | 'schedule' | 'fast'}) | null> | null>(null);
  const onNotificationHandled = useCallback(() => setNotificationTarget(null), []);
  useEffect(() => {
    let active = true;
    const consume = async () => {
      if (document.visibilityState === 'hidden') return;
      // StrictMode can replace this effect while the native, consuming call is in flight.
      const request = notificationRequest.current ??= invoke<NonNullable<MobileChatPresentation['notificationTarget']> & {meeting?: boolean; draft?: string; shared?: boolean; shortcut?: 'notes' | 'voice' | 'pair' | 'schedule' | 'fast'}>('mobile_notification_target').catch(() => null);
      const destination = await request;
      if (!active || notificationRequest.current !== request) return;
      notificationRequest.current = null;
      if (destination?.meeting) {
        setTarget('phone'); setSetupSkipped(true); setOpenMeeting(true);
        setSettingsOpen(false); setTargetsOpen(false); setDrawerOpen(false); setFilesOpen(false);
        return;
      }
      if (destination?.shortcut) {
        if (destination.shortcut === 'pair') { setTarget('pair'); scanShortcut.current = true; }
        else if(destination.shortcut==='fast'){setSetupSkipped(true);setPendingControl(true);}
        else { setTarget('phone'); setSetupSkipped(true); setQuickAction(destination.shortcut); }
        setSettingsOpen(false); setTargetsOpen(false); setDrawerOpen(false); setFilesOpen(false);
        return;
      }
      if (destination?.shared) { setSharePending(true); return; }
      if (!destination?.conversationId && !destination?.draft) return;
      if (destination.conversationId) setNotificationTarget(destination);
      if (destination.draft) setOverlayDraft(destination.draft);
      setTarget('phone');
      setSettingsOpen(false); setTargetsOpen(false); setDrawerOpen(false); setFilesOpen(false);
      setSetupSkipped(true);
    };
    void consume();
    window.addEventListener('nexa:notificationOpen', consume);
    document.addEventListener('visibilitychange', consume);
    return () => {
      active = false;
      window.removeEventListener('nexa:notificationOpen', consume);
      document.removeEventListener('visibilitychange', consume);
    };
  }, []);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [pairUrl, setPairUrl] = useState('');
  const pairRequest = useRef(crypto.randomUUID());
  const [connection, setConnection] = useState<RemoteConnection>({ phase: 'connecting', endpoint: null });
  const [filesOpen, setFilesOpen] = useState(false);
  useEffect(() => {
    const update = () => { void invoke('mobile_remote', {hostId: '', action: 'visibility', params: {hidden: document.hidden}}).catch(() => {}); };
    update();
    document.addEventListener('visibilitychange', update);
    return () => document.removeEventListener('visibilitychange', update);
  }, []);
  // One foreground check polls durable schedules for all phone conversations.
  useEffect(() => {
    let checking = false;
    const tick = async () => {
      if (checking || document.visibilityState !== 'visible') return;
      checking = true;
      try { await invoke('mobile_local', { action: 'scheduleTick', input: {} }); }
      catch (error) { console.warn('Phone schedule check failed', error); }
      finally { checking = false; }
    };
    void tick();
    const timer = setInterval(tick, 30_000);
    document.addEventListener('visibilitychange', tick);
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', tick); };
  }, []);
  const reads = useRef(0);
  const clients = useRef(new Map<string, { client: NativeClient; stop: () => void }>());
  const [, setClientVersion] = useState(0);
  const syncRequests = useRef(new Map<string, { again: boolean; promise: Promise<ConnectionSyncSummary> }>());
  const [syncBusy, setSyncBusy] = useState<Record<string, boolean>>({});
  const [syncErrors, setSyncErrors] = useState<Record<string, string>>({});
  const [syncResults, setSyncResults] = useState<Record<string, ConnectionSyncSummary>>({});
  const host = state?.hosts.find(item => item.id === target);
  const client = clients.current.get(target)?.client ?? null;
  useOverlayPalette();
  const appearance = useRemoteAppearance(client, false, target === 'phone' ? state?.appearance : undefined);
  const refresh = useCallback(async () => {
    const generation = ++reads.current;
    try { const next = await invoke<MobileState>('mobile_state'); if (generation === reads.current) setState(next); }
    catch (error) { if (generation === reads.current) setError(nativeErrorDetail(error)); }
  }, []);
  useEffect(() => {
    let disposed = false;
    const listener = listen('appearance://changed', () => { if (!disposed) void refresh(); });
    return () => { disposed = true; void listener.then(off => off()); };
  }, [refresh]);
  const syncConnections = useCallback((id: string, followup = false): Promise<ConnectionSyncSummary> => {
    const pending = syncRequests.current.get(id);
    if (pending) { pending.again ||= followup; return pending.promise; }
    const entry = { again: false, promise: undefined as unknown as Promise<ConnectionSyncSummary> };
    setSyncBusy(current => ({ ...current, [id]: true }));
    setSyncErrors(current => ({ ...current, [id]: '' }));
    entry.promise = (async () => {
      for (;;) {
        entry.again = false;
        try {
          const result = await invoke<ConnectionSyncSummary>('mobile_sync_connections', { hostId: id });
          setSyncResults(current => ({ ...current, [id]: result }));
          await refresh();
          if (!entry.again || !clients.current.has(id)) return result;
        } catch (error) {
          if (!entry.again || !clients.current.has(id)) throw error;
        }
      }
    })().catch(error => { setSyncErrors(current => ({ ...current, [id]: nativeErrorDetail(error) })); throw error; })
      .finally(() => { syncRequests.current.delete(id); setSyncBusy(current => ({ ...current, [id]: false })); });
    syncRequests.current.set(id, entry);
    return entry.promise;
  }, [refresh]);
  const pairingIds = JSON.stringify(state?.hosts.map(item => [item.id, item.device.id, item.manifest.serverId]) ?? []);
  useEffect(() => {
    const hosts = state?.hosts ?? [];
    for (const [id, entry] of clients.current) if (!hosts.some(host => host.id === id && host.device.id === entry.client.paired.device.id && host.manifest.serverId === entry.client.paired.manifest.serverId)) { entry.stop(); clients.current.delete(id); }
    for (const host of hosts) if (!clients.current.has(host.id)) {
      const client = new NativeClient(host);
      const changed = () => { void syncConnections(host.id, true).catch(() => {}); };
      const off = client.subscribe(event => { if (event.event === 'connections:changed' || event.event === 'connection:resync') changed(); });
      const offStatus = client.subscribeConnection(() => setClientVersion(version => version + 1));
      clients.current.set(host.id, { client, stop: () => { offStatus(); off(); client.close(); } });
      void client.start().catch(error => setSyncErrors(current => ({ ...current, [host.id]: nativeErrorDetail(error) })));
    }
    setClientVersion(value => value + 1);
  }, [pairingIds, syncConnections]);
  useEffect(() => () => { clients.current.forEach(entry => entry.stop()); clients.current.clear(); }, []);
  useEffect(() => {
    let active = true;
    let stop: (() => void) | undefined;
    void listen<{ changed: boolean }>('mobile:connections', ({ payload }) => {
      if (!active) return;
      void refresh();
      if (payload.changed) for (const id of clients.current.keys()) void syncConnections(id, true).catch(() => {});
    }).then(off => { if (active) stop = off; else off(); });
    return () => { active = false; stop?.(); };
  }, [refresh, syncConnections]);
  useEffect(() => {
    void refresh();
    const foreground = () => { if (document.visibilityState !== 'hidden') { void refresh(); for (const id of clients.current.keys()) void syncConnections(id).catch(() => {}); } };
    document.addEventListener('visibilitychange', foreground);
    window.addEventListener('focus', foreground);
    return () => { document.removeEventListener('visibilitychange', foreground); window.removeEventListener('focus', foreground); };
  }, [refresh, syncConnections]);
  useEffect(() => { localStorage.setItem('nexa.mobile.target', target); }, [target]);
  useEffect(() => {
    if (!client) return;
    return client.subscribeConnection(setConnection);
  }, [client]);
  const action = async (run: () => Promise<unknown>) => {
    setBusy(true); setError('');
    try { await run(); await refresh(); } catch (error) { setError(nativeErrorDetail(error)); } finally { setBusy(false); }
  };
  const showSettings = useCallback((group?: PhoneSettingsGroup) => {
    if (group === 'computer' || group === 'permissions') void refresh();
    setSettingsGroup(group); setSettingsLoaded(true); setSettingsOpen(true);
  }, [refresh]);
  useEffect(()=>{
    if (!pendingControl || !state) return;
    setPendingControl(false);
    if (host) setControlTarget(host.id);
    else if (target !== 'phone') setTargetsOpen(true);
    else if (state.computerUseMode === 'fast') setControlTarget('phone');
    else showSettings('computer');
  },[pendingControl,state,target,host,showSettings]);
  const openSettings = useCallback(() => showSettings(), [showSettings]);
  const openFiles = useCallback(() => setFilesOpen(true), []);
  const targetLabel = target === 'phone' ? t('remote.mobilePhone') : t('remote.mobileComputer');
  const connectionLabel = connection.phase === 'connected'
    ? (connection.endpoint?.kind === 'lan' ? t('remote.lan') : connection.endpoint?.kind === 'ssh' ? 'SSH' : t('remote.online'))
    : t(connection.phase === 'revoked' ? 'remote.revoked' : 'remote.reconnecting');
  const heading = <button className="mobile-target-button" onClick={() => setTargetsOpen(true)}
    aria-label={t('remote.mobileTarget')} aria-haspopup="dialog" aria-expanded={targetsOpen}>
    <Logo size={26} decorative/>
    <span className="min-w-0"><strong>Nexa</strong>
      <small><span className="truncate">{host ? hostLabel(host) : targetLabel}</span>
        {host && <span className="shrink-0">· {connectionLabel}</span>}
        <ChevronDown size={13}/>
      </small>
    </span>
  </button>;
  const openControl = (afterEnable=false) => {
    if (!afterEnable && target === 'phone' && state?.computerUseMode !== 'fast') { showSettings('computer'); return; }
    setSettingsOpen(false);
    if (target === 'phone') setSetupSkipped(true);
    setControlTarget(target);
  };
  const drawerFooter = <>{(state?.computerUseMode==='fast' || host) && <button onClick={()=>openControl()}><Radio size={18}/>{t('settings.computerUseFast')}</button>}<button onClick={() => setWorkspaceOpen(true)}><FolderOpen size={18}/>{t('remote.workingSets')}</button><button onClick={() => setTargetsOpen(true)}><Smartphone size={18}/>{t('remote.mobileTarget')}</button><button onClick={openFiles}><FolderOpen size={18}/>{t('remote.mobileFiles')}</button><button onClick={openSettings}><Settings size={18}/>{t('remote.mobileSettings')}</button></>;
  const projectStore = useMemo(() => client && sharesWorkspace(client.paired) ? desktopProjects(client) : phoneChatProjects(target === 'phone' ? null : target), [target,client]);
  // A menu item identifies a pairing, not just a display name. A new
  // pairing for the same server must not receive an earlier queued command.
  const pairingKey = (item: NativeHost) => JSON.stringify([item.id, item.manifest.serverId, item.device.id]);
  const destinations = {
    selected: host ? pairingKey(host) : 'phone',
    choices: [
      {key:'phone', label:t('remote.mobilePhone'), disabled:state?.computerUseMode !== 'fast'},
      ...(state?.hosts ?? []).map(item => {
        const entry = clients.current.get(item.id)?.client;
        const phase = entry?.state.phase;
        const ready = phase === 'connected' && entry && pairingKey(entry.paired) === pairingKey(item);
        const status = t(ready ? 'remote.online' : phase === 'revoked' ? 'remote.revoked' : 'remote.reconnecting');
        return {key:pairingKey(item), label:hostLabel(item) + ' · ' + status, disabled:!ready};
      }),
    ],
    select: (key: string) => {
      let id: string;
      if (key === 'phone') {
        if (state?.computerUseMode !== 'fast') return false;
        id = 'phone';
        setSetupSkipped(true);
      } else {
        const item = state?.hosts.find(candidate => pairingKey(candidate) === key);
        const entry = item && clients.current.get(item.id)?.client;
        if (!item || !entry || pairingKey(entry.paired) !== key || entry.state.phase !== 'connected') return false;
        id = item.id;
      }
      setTarget(id);
      setControlTarget(id);
      return true;
    },
  };
  const presentation: MobileChatPresentation = { heading, drawerFooter, projectStore, saveCapture: (relativePath,content,photo) => invoke('mobile_files', {action:photo?'savePhoto':'saveNote',relativePath,content}),
    readCapturePhoto: target === 'phone' ? undefined : (relativePath,expectedHash) => invoke('mobile_files',{action:'data',relativePath,expectedHash}),
    quickAction, onQuickActionHandled: () => setQuickAction(null), notificationTarget:target==='phone'?notificationTarget:null, onNotificationHandled, caption: target === 'phone' ? t('remote.mobileLocalBoundary') : t('remote.mobileRemoteBoundary'), onConfigure: openSettings,
    onConfigureDuplex: () => showSettings('duplex'), onComputerUse: () => showSettings('computer'), onFiles: openFiles,
    fastControl: {enabled: !!host || state?.computerUseMode==='fast', open: controlTarget===target, local:target==='phone',
      label:host ? hostLabel(host) : targetLabel, accessible: !!state?.capabilities.accessibility,
      accessibilityEnabled: state?.capabilities.accessibilityEnabled,
      screenLocked: state?.capabilities.screenLocked || state?.capabilities.screenInteractive === false,
      remoteControlActive: !!state?.capabilities.remoteControlHost,
      screenCapture: state?.capabilities.screenCapture,
      destinations,
      taskNotifications: !!state?.capabilities.notifications && state.capabilities.taskNotifications !== false,
      permissions: () => showSettings(state?.capabilities.remoteControlHost ? 'computer' : 'permissions'),
      launch:()=>openControl(), close:()=>setControlTarget(undefined)} };
  const revoked = !!client && connection.phase === 'revoked';
  const activeChat = !!state && (target === 'phone' ? !!state.settings || setupSkipped : !!client && !revoked);
  const skipSetup = () => { localStorage.setItem('nexa.mobile.setupSkipped', 'true'); setSetupSkipped(true); setTarget('phone'); };
  const scanPairing = () => action(async () => {
    const result = await invoke<{ url: string | null }>('mobile_scan_pairing');
    if (!result.url) return;
    let url: URL;
    try { url = new URL(result.url); } catch { throw new Error('Invalid pairing link.'); }
    const fragment = new URLSearchParams(url.hash.slice(1));
    if (url.protocol !== 'https:' || url.username || url.password || !fragment.get('pair') || !fragment.get('server')) throw new Error('Invalid pairing link.');
    setPairUrl(result.url); pairRequest.current = crypto.randomUUID();
  });
  useEffect(() => {
    if (target === 'pair' && scanShortcut.current) {
      scanShortcut.current = false;
      void scanPairing();
    }
  });
  const loading = <div className="mobile-loading" role="status" aria-label={t('common.loading')}><LoadingMark /></div>;

  return <main className="mobile-app" data-testid="native-mobile-app" data-themed={appearance.themed || undefined}>
    {appearance.themed && <ThemeBackdrop theme={appearance.activeTheme} resolve={client ? appearance.resolveMedia : resolvePhoneThemeMedia} />}
    {error && <div className="mobile-error" role="alert"><NativeError detail={error}/><button onClick={() => setError('')} aria-label={t('common.close')}>×</button></div>}
    {!activeChat && <MobileChatHeader center={heading} onMenu={() => setDrawerOpen(true)}/>}
    {!state ? loading : target === 'phone' ? state.settings || setupSkipped ? <Suspense fallback={loading}><LocalChat openMeeting={openMeeting} onMeetingOpened={() => setOpenMeeting(false)} settings={state.settings} presentation={presentation} overlayDraft={overlayDraft} onOverlayDraftConsumed={consumeOverlayDraft}/></Suspense>
      : <section className="mobile-onboarding"><Logo size={56}/><h1>{t('remote.mobilePhoneTitle')}</h1><p>{t('remote.mobilePhoneHint')}</p><div className="mobile-setup-choices"><button className="mobile-primary" onClick={() => setTarget('pair')}><Monitor size={17}/>{t('remote.mobileConnectComputer')}<ArrowRight size={17}/></button>{state.hosts.map(computer => <button key={computer.id} onClick={() => setTarget(computer.id)}><Monitor size={17}/>{hostLabel(computer)}<ArrowRight size={17}/></button>)}<button onClick={openSettings}><Smartphone size={17}/>{t('remote.mobileConfigure')}<ArrowRight size={17}/></button><button onClick={() => { setSetupSkipped(true); setOpenMeeting(true); }}><Radio size={17}/>{t('live.meeting')}<ArrowRight size={17}/></button><button onClick={skipSetup}>{t('remote.mobileSkipSetup')}</button></div></section>
      : revoked ? <section className="mobile-pair"><h1>{t('remote.revoked')}</h1><p>{t('remote.revokedHint')}</p><button className="mobile-primary" onClick={() => setTarget('pair')}><Plus size={17}/>{t('remote.addDevice')}</button></section>
      : client ? <Suspense fallback={loading}><ComputerChat key={client.connectionId} client={client} presentation={presentation}/></Suspense> : host ? loading
      : <section className="mobile-pair"><Logo size={40}/><h1>{t('remote.mobilePairTitle')}</h1><p>{t('remote.mobilePairHint')}</p><button className="mobile-scan-button mobile-primary" disabled={busy} onClick={() => void scanPairing()}><ScanLine size={20}/>{t('remote.mobileScanPairing')}</button><form onSubmit={event => { event.preventDefault(); void action(async () => {
        const paired = await invoke<NativeHost>('mobile_pair', { url: pairUrl.trim(), name: 'Nexa Mobile', requestId: pairRequest.current, shareWorkspace });
        setPairUrl(''); pairRequest.current = crypto.randomUUID(); setTarget(paired.id);
      }); }}><label>{t('remote.mobilePairLink')}<textarea aria-label={t('remote.mobilePairLink')} rows={3} value={pairUrl} onChange={event => { setPairUrl(event.target.value); pairRequest.current = crypto.randomUUID(); }} placeholder="https://…/phone#pair=…" autoCapitalize="none" autoCorrect="off" spellCheck={false}/></label><label><input type="checkbox" checked={shareWorkspace} onChange={e=>setShareWorkspace(e.target.checked)}/>{t('remote.workspaceGrant')}</label><p className="mobile-section-hint">{t('remote.mobileSyncTrustedHint')}</p><button className="mobile-primary" disabled={busy || !pairUrl.trim()}>{busy ? <Loader2 size={17} className="animate-spin"/> : <ArrowRight size={17}/>} {t('remote.pair')}</button></form><p className="mobile-footnote">{t('remote.pairAuthority')}</p><button className="mobile-skip" onClick={skipSetup}>{t('remote.mobileSkipSetup')}</button></section>}
    {!activeChat && <p className="mobile-version">Nexa Mobile {state?.version}</p>}
    <MobileDialog open={drawerOpen} side title="Nexa" onClose={() => setDrawerOpen(false)}><div className="mobile-drawer-footer" onClick={() => setDrawerOpen(false)}>{drawerFooter}</div></MobileDialog>
    <MobileDialog open={targetsOpen} title={t('remote.mobileTarget')} onClose={() => setTargetsOpen(false)}><div className="mobile-target-list">
      <button className={target === 'phone' ? 'selected' : ''} onClick={() => { setTarget('phone'); setTargetsOpen(false); }}><Smartphone size={21}/><span><strong>{t('remote.mobilePhone')}</strong><small>{t('remote.mobileLocalBoundary')}</small></span>{target === 'phone' && <Check size={18}/>}</button>
      {state?.hosts.map(item => <button key={item.id} className={target === item.id ? 'selected' : ''} onClick={() => { setTarget(item.id); setTargetsOpen(false); }}><Monitor size={21}/><span><strong>{t('remote.mobileComputer')}</strong><small>{hostLabel(item)}</small></span>{target === item.id && <Check size={18}/>}</button>)}
      <button onClick={() => { setTarget('pair'); setTargetsOpen(false); }}><Plus size={21}/><span>{t('remote.addDevice')}</span><ArrowRight size={17}/></button>
    </div></MobileDialog>
    {workspaceOpen && <WorkspaceSheet hosts={state?.hosts ?? []} initialHost={target} onClose={()=>setWorkspaceOpen(false)}/>}
    {settingsLoaded && state && <Suspense fallback={null}><PhoneSettingsSheet open={settingsOpen} initialGroup={settingsGroup} onOpenControl={openControl} state={{ ...state, connectionSync: { ...state.connectionSync, ...syncResults } }} host={host} syncBusy={syncBusy} syncErrors={syncErrors} onSync={id => syncConnections(id)} onClose={() => setSettingsOpen(false)} onChanged={refresh} onForgot={() => { setControlTarget(undefined); setTarget('pair'); setTargetsOpen(true); void refresh(); }}/></Suspense>}
    <MobileDialog open={sharePending} title={t('remote.mobileFiles')} onClose={() => setSharePending(false)}>
      <button className="mobile-primary" disabled={busy} onClick={() => void action(async () => {
        await invoke('mobile_files', {action:'receive'}); setSharePending(false); setFilesOpen(true);
      })}>{t('remote.importDocuments')} → Inbox</button>
    </MobileDialog>
    <MobileDialog open={filesOpen} title={t('remote.mobileFiles')} onClose={() => setFilesOpen(false)}><PhoneFiles/></MobileDialog>
  </main>;
}
