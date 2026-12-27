import { cachedModelChoices, type ModelChoices } from '../models/modelChoices';
export interface RemoteEndpoint {
  url: string;
  kind: "lan" | "tunnel" | "ssh";
}
export interface RemoteManifest {
  serverId: string;
  hostName?: string;
  endpoints: RemoteEndpoint[];
  reconnectGraceSeconds: number;
  capabilities?: string[];
}
export interface PairedRemote {
  token: string;
  device: { id: string; name: string; capabilities?: string[] };
  manifest: RemoteManifest;
  preferredEndpoint?: string;
}
export interface RemoteEnvelope {
  event: string;
  payload: any;
}
export interface RemoteConnection {
  phase: "connecting" | "connected" | "reconnecting" | "revoked" | "closed";
  endpoint: RemoteEndpoint | null;
  latencyMs?: number;
  routePolicyBlocked?: boolean;
}
/** Chat depends on the transport contract, shared by browser and native hosts. */
export interface NativeSpeechProgress { level?: number; text?: string; captured?: boolean }
export interface NativeVoiceCall {
  start: (id: string, sessionId: string | undefined, ended: (error?: string) => void) => Promise<void>;
  active: (id: string) => Promise<boolean>;
  mute: (id: string, muted: boolean) => Promise<void>;
  stop: (id: string) => Promise<void>;
}
export interface NativeSpeech {
  voiceCall?: NativeVoiceCall;
  exactControlAnswer?: (text: string) => Promise<string | null>;
  previewControl?: (text: string) => Promise<import('../computerUse/voicePreview').VoicePreview>;
  requestMicrophone?: () => Promise<boolean>;
  openMicrophoneSettings?: () => Promise<unknown>;
  prepare?: (requestId: string, voiceCallId?: string) => Promise<unknown>;
  listen: (language: string, requestId?: string, onProgress?: (event: NativeSpeechProgress) => void, purpose?: 'control', voiceCallId?: string) => Promise<string>;
  cancel: (requestId?: string) => Promise<unknown>;
  finish?: (requestId?: string) => Promise<unknown>;
  speak: (text: string, language: string, voiceCallId?: string) => Promise<unknown>;
  stop: () => Promise<unknown>;
}
export type RemoteChatClient = Pick<RemoteClient, 'models' | 'paired' | 'state' | 'rpc' | 'subscribe' | 'subscribeConnection' | 'audio' | 'recoverAudio'> & { approvalsFor?: <T>(conversationId: string) => Promise<T>; conversationManagementAvailable?: boolean; archivedDeletionAvailable?: boolean; voiceAvailable?: boolean; composerOptionsAvailable?: boolean; resumeAvailable?: boolean; modelPickerAvailable?: boolean; extendedModesAvailable?: boolean; imagesOnly?: boolean; approvalModeAvailable?: boolean; nativeSpeech?: NativeSpeech; exportFile?: (path: string) => Promise<unknown>; createHtmlPreview?: (html: string) => Promise<import('../preview/filePreviewContext').HtmlPreviewLease> };
export function remoteRouteHeaders(origin: string): Record<string, string> {
  const host = new URL(origin).hostname;
  return ['.free.pinggy.net', '.pinggy.link', '.pinggy.online', '.run.pinggy-free.link'].some(suffix => host.endsWith(suffix))
    ? { 'X-Pinggy-No-Screen':'1' } : {};
}
export class RemoteNetworkError extends Error {}
const timeoutSignal = (ms: number) => AbortSignal.timeout(ms);
const routeSignature = (manifest: RemoteManifest) => JSON.stringify(manifest.endpoints.map(endpoint => endpoint.url).sort());

/** A page stays on its trusted origin while the transport chooses a reachable route. */
export class RemoteClient {
  get resumeAvailable() { return this.paired.manifest.capabilities?.includes('chat-continue-v1') ?? false; }
  get archivedDeletionAvailable() { return this.paired.manifest.capabilities?.includes("chat-delete-archived-v1") ?? false; }
  get conversationManagementAvailable() { return this.paired.manifest.capabilities?.includes("chat-management-v1") ?? false; }
  readonly models = cachedModelChoices((connectionId, probe) => this.rpc<ModelChoices>('models.list', { connectionId, ...probe }));
  private socket: WebSocket | null = null;
  private disposed = false;
  private connecting: Promise<void> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private monitor: ReturnType<typeof setInterval> | null = null;
  private lastMessage = Date.now();
  private lastProbe = 0;
  private failures = 0;
  private sequence = 0;
  private probeLatencies = new Map<string, number>();
  private lastSwitch = 0;
  private blockedRoute: string | null = null;
  private checkingPolicy = false;
  private listeners = new Set<(event: RemoteEnvelope) => void>();
  private connectionListeners = new Set<(state: RemoteConnection) => void>();
  private audioPending = new Map<
    number,
    {
      resolve: () => void;
      reject: (error: Error) => void;
      timer: ReturnType<typeof setTimeout>;
    }
  >();
  state: RemoteConnection = { phase: "connecting", endpoint: null };
  constructor(
    readonly paired: PairedRemote,
    private readonly changed: (paired: PairedRemote) => void = () => {},
  ) {}
  subscribe(listener: (event: RemoteEnvelope) => void) {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }
  subscribeConnection(listener: (state: RemoteConnection) => void) {
    this.connectionListeners.add(listener);
    listener(this.state);
    return () => {
      this.connectionListeners.delete(listener);
    };
  }
  private setState(
    phase: RemoteConnection["phase"],
    endpoint = this.state.endpoint,
  ) {
    this.state = { phase, endpoint, latencyMs:endpoint ? this.probeLatencies.get(endpoint.url) : undefined, routePolicyBlocked: Boolean(this.blockedRoute) };
    for (const listener of this.connectionListeners) listener(this.state);
  }
  async start() {
    if (!this.monitor) {
      this.monitor = setInterval(() => {
        if (this.socket?.readyState === WebSocket.OPEN) {
          if (Date.now() - this.lastMessage > 15_000) {
            this.socket.close();
            this.lost();
            return;
          }
          this.socket.send("ping");
          if (
            Date.now() - this.lastProbe > 30_000 &&
            this.state.endpoint?.kind !== "lan"
          ) {
            this.lastProbe = Date.now();
            void this.connect(true).catch(() => {});
          }
        }
      }, 5_000);
      window.addEventListener("online", this.online);
      window.addEventListener('offline', this.offline);
      window.addEventListener('pageshow', this.foreground);
      document.addEventListener('visibilitychange', this.foreground);
      document.addEventListener('securitypolicyviolation', this.policyViolation);
    }
    return this.connect();
  }
  private online = () => {
    this.failures = 0;
    void this.refreshRoutePolicy();
    void this.connect(true).catch(() => {});
  };
  private hasRoute(origin: string) {
    return this.paired.manifest.endpoints.some(endpoint => endpoint.url === origin);
  }
  private updateManifest(manifest: RemoteManifest) {
    this.paired.manifest = manifest;
    this.changed(this.paired);
    if (this.blockedRoute && !this.hasRoute(this.blockedRoute)) this.blockedRoute = null;
    if (this.socket && this.state.endpoint && !this.hasRoute(this.state.endpoint.url)) {
      const retired = this.socket;
      this.socket = null;
      retired.close();
      this.lost(null);
    }
  }
  private policyViolation = (event: SecurityPolicyViolationEvent) => {
    if (!event.isTrusted || event.disposition !== 'enforce' || event.effectiveDirective !== 'connect-src') return;
    let origin: string;
    try { origin = new URL(event.blockedURI.replace(/^ws(s?):/, 'http$1:')).origin; }
    catch { return; }
    if (!this.hasRoute(origin) || this.disposed || this.state.phase === 'revoked') return;
    // A background probe must not interrupt a healthy call on a different route.
    if (this.socket?.readyState === WebSocket.OPEN && this.state.endpoint && this.hasRoute(this.state.endpoint.url)
      && this.paired.preferredEndpoint !== origin) return;
    this.blockedRoute = origin;
    this.setState(this.state.phase);
    void this.refreshRoutePolicy();
  };
  private async refreshRoutePolicy() {
    const origin = this.blockedRoute;
    if (!origin || this.checkingPolicy || !navigator.onLine || !this.hasRoute(location.origin) || !this.hasRoute(origin)) return;
    this.checkingPolicy = true;
    try {
      const manifest = this.paired.manifest;
      const key = `nexa.remote.policy.${manifest.serverId}`;
      const signature = routeSignature(manifest);
      if (sessionStorage.getItem(key) === signature) return;
      const response = await fetch('/api/health', {
        signal:timeoutSignal(3_000), cache:'no-store', credentials:'omit', redirect:'error', headers:remoteRouteHeaders(location.origin),
      });
      if (!response.ok || (await response.json()).serverId !== manifest.serverId) return;
      // The server attaches the same no-store policy to its health and HTML responses.
      const connect = response.headers.get('content-security-policy')?.split(';')
        .map(directive => directive.trim().split(/\s+/)).find(([name]) => name === 'connect-src');
      if (!connect?.includes(origin) || !connect.includes(origin.replace(/^http/, 'ws'))) return;
      if (this.disposed || this.state.phase === 'revoked' || this.blockedRoute !== origin || routeSignature(this.paired.manifest) !== signature) return;
      sessionStorage.setItem(key, signature);
      location.reload();
    } catch {
      // Keep pairing and the current page available for an online retry or a new QR code.
    } finally { this.checkingPolicy = false; }
  }
  private offline = () => {
    this.socket?.close();
    this.socket = null;
    this.lost();
  };
  private foreground = () => {
    if (document.visibilityState === 'hidden' || this.disposed || this.state.phase === 'revoked') return;
    if (Date.now() - this.lastMessage > 15_000) this.offline();
    this.failures = 0;
    void this.connect().then(() => {
      for (const listener of this.listeners) listener({ event:'connection:resync', payload:{} });
    }).catch(() => {});
  };
  async preferEndpoint(url: string | null) {
    if (url && !this.paired.manifest.endpoints.some(endpoint => endpoint.url === url)) throw new Error('The selected connection is unavailable.');
    this.paired.preferredEndpoint = url || undefined;
    this.changed(this.paired);
    this.lastSwitch = 0;
    await this.connect(true);
  }
  private async *candidates(): AsyncGenerator<RemoteEndpoint> {
    const allowed = this.paired.manifest.endpoints.filter((endpoint) => {
      try {
        const url = new URL(endpoint.url);
        if (
          url.username ||
          url.password ||
          url.search ||
          url.hash ||
          url.pathname !== "/"
        )
          return false;
        return (
          url.protocol === "https:" ||
          (endpoint.kind === "ssh" &&
            endpoint.url === location.origin &&
            ["127.0.0.1", "localhost", "[::1]"].includes(url.hostname))
        );
      } catch {
        return false;
      }
    });
    const pending = allowed.map((endpoint) => ({
      endpoint,
      result: (async () => {
        const started = performance.now();
        try {
          const response = await fetch(`${endpoint.url}/api/health`, {
            signal: timeoutSignal(endpoint.kind === "tunnel" ? 6000 : 1800),
            cache: "no-store",
            credentials: "omit",
            headers: remoteRouteHeaders(endpoint.url),
          });
          const health = await response.json();
          if (!response.ok || health.serverId !== this.paired.manifest.serverId) return null;
          this.probeLatencies.set(endpoint.url, Math.round(performance.now() - started));
          return endpoint;
        } catch {
          return null;
        }
      })(),
    }));
    // Probe concurrently without making a ready LAN route wait for the public Internet.
    const preferred = pending.find(probe => probe.endpoint.url === this.paired.preferredEndpoint);
    if (preferred) { const endpoint = await preferred.result; if (endpoint) yield endpoint; }
    for (const kind of ["lan", "tunnel", "ssh"] as const) {
      const probes = pending.filter(probe => probe.endpoint.kind === kind && probe !== preferred);
      const remaining = new Map(probes.map((probe, index) => [index, probe.result.then(endpoint => ({ index, endpoint }))]));
      while (remaining.size) {
        const { index, endpoint } = await Promise.race(remaining.values());
        remaining.delete(index);
        if (endpoint) yield endpoint;
      }
    }
  }
  private connect(probe = false): Promise<void> {
    if (this.disposed || this.state.phase === "revoked")
      return Promise.reject(
        new RemoteNetworkError("This remote connection is closed."),
      );
    if (this.connecting) return this.connecting;
    if (
      !probe &&
      this.socket?.readyState === WebSocket.OPEN &&
      this.state.phase === "connected"
    )
      return Promise.resolve();
    this.connecting = (async () => {
      for await (const endpoint of this.candidates()) {
        if (!this.hasRoute(endpoint.url)) continue;
        if (
          probe &&
          endpoint.url === this.state.endpoint?.url &&
          this.socket?.readyState === WebSocket.OPEN
        )
          return;
        if (probe && this.socket?.readyState === WebSocket.OPEN && endpoint.kind !== 'lan'
          && this.paired.preferredEndpoint !== endpoint.url
          && this.paired.manifest.endpoints.some(candidate => candidate.url === this.state.endpoint?.url)) {
          const current = this.probeLatencies.get(this.state.endpoint!.url) ?? Infinity;
          const candidate = this.probeLatencies.get(endpoint.url) ?? Infinity;
          // Hysteresis avoids disturbing a healthy Live session for small timing fluctuations.
          if (Date.now() - this.lastSwitch < 60_000 || candidate + 200 >= current * 0.65) continue;
        }
        try {
          await this.openSocket(endpoint);
          this.failures = 0;
          return;
        } catch {
          if (this.state.phase === "revoked" || this.disposed || !this.hasRoute(endpoint.url)) break;
        }
      }
      if (this.socket?.readyState !== WebSocket.OPEN) {
        this.lost();
        throw new RemoteNetworkError(
          "Nexa is temporarily unreachable. Keep this page open to reconnect.",
        );
      }
    })().finally(() => {
      this.connecting = null;
    });
    return this.connecting;
  }
  private async openSocket(endpoint: RemoteEndpoint): Promise<void> {
    let protocols: string[] | undefined;
    if (this.paired.manifest.capabilities?.includes('socket-ticket-v1')) {
      const response = await fetch(`${endpoint.url}/api/socket-ticket`, {
        method: 'POST', signal: timeoutSignal(5_000), credentials:'omit', redirect:'error',
        headers: { ...remoteRouteHeaders(endpoint.url), Authorization: `Bearer ${this.paired.token}` },
      });
      if (!response.ok) throw new RemoteNetworkError('Unable to open the paired event channel.');
      const { ticket } = await response.json();
      if (typeof ticket !== 'string' || !/^[a-f0-9]{32}$/.test(ticket)) throw new RemoteNetworkError('Invalid socket ticket.');
      protocols = ['nexa.remote.v1', `nexa-ticket.${ticket}`];
    }
    if (this.disposed || !this.hasRoute(endpoint.url)) throw new RemoteNetworkError('The remote route changed.');
    return new Promise((resolve, reject) => {
      const socket = new WebSocket(
        `${endpoint.url.replace(/^http/, "ws")}/api/events`,
        protocols,
      );
      let accepted = false;
      let expired = false;
      const timer = setTimeout(() => {
        expired = true;
        socket.close();
        reject(new RemoteNetworkError("Connection timed out."));
      }, 5_000);
      socket.onopen = () => {
        if (this.disposed || !this.hasRoute(endpoint.url)) { socket.close(); return; }
        socket.send(JSON.stringify({ token: this.paired.token }));
      };
      socket.onmessage = (message) => {
        let event: RemoteEnvelope;
        try {
          event = JSON.parse(String(message.data));
        } catch {
          return;
        }
        if (event.event === "connection:ready") {
          if (
            expired || this.disposed || socket.readyState !== WebSocket.OPEN || !this.hasRoute(endpoint.url) ||
            event.payload?.manifest?.serverId !== this.paired.manifest.serverId || !Array.isArray(event.payload.manifest.endpoints)
          ) {
            socket.close();
            reject(new RemoteNetworkError("The remote identity changed."));
            return;
          }
          this.updateManifest(event.payload.manifest);
          if (!this.hasRoute(endpoint.url)) {
            clearTimeout(timer);
            socket.close();
            reject(new RemoteNetworkError("The remote route changed during connection."));
            return;
          }
          accepted = true;
          clearTimeout(timer);
          const previous = this.socket;
          if (previous && previous !== socket) {
            this.setState("reconnecting");
            this.clearAudio();
          }
          this.socket = socket;
          this.lastSwitch = Date.now();
          this.lastMessage = Date.now();
          if (this.blockedRoute === endpoint.url) this.blockedRoute = null;
          this.setState("connected", endpoint);
          previous?.close();
          resolve();
          for (const listener of this.listeners)
            listener({ event: "connection:resync", payload: {} });
          return;
        }
        if (socket !== this.socket) return;
        this.lastMessage = Date.now();
        if (event.event === "connection:manifest") {
          if (event.payload?.serverId !== this.paired.manifest.serverId || !Array.isArray(event.payload.endpoints)) return;
          this.updateManifest(event.payload);
          if (!this.socket) void this.connect(true).catch(() => {});
          else this.setState(this.state.phase);
        }
        if (
          event.event === "connection:ack" ||
          event.event === "connection:input-error"
        ) {
          const pending = this.audioPending.get(event.payload.id);
          if (pending) {
            this.audioPending.delete(event.payload.id);
            clearTimeout(pending.timer);
            if (event.event === "connection:ack") pending.resolve();
            else pending.reject(new Error(event.payload.message));
          }
        }
        if (event.event === 'connections:changed') this.models.invalidate();
        for (const listener of this.listeners) listener(event);
      };
      socket.onerror = () => {
        expired = true;
        socket.close();
        clearTimeout(timer);
        reject(new RemoteNetworkError("Connection failed."));
      };
      socket.onclose = (event) => {
        clearTimeout(timer);
        if (event.code === 1008 && this.hasRoute(endpoint.url) && (!accepted || this.socket === socket)) this.revoked();
        if (!accepted)
          reject(new RemoteNetworkError("Device authentication failed."));
        if (this.socket === socket) {
          this.socket = null;
          this.lost();
        }
      };
    });
  }
  private clearAudio() {
    for (const pending of this.audioPending.values()) {
      clearTimeout(pending.timer);
      pending.resolve();
    }
    this.audioPending.clear();
  }
  private lost(endpoint = this.state.endpoint) {
    if (this.disposed || this.state.phase === "revoked") return;
    this.setState("reconnecting", endpoint);
    this.clearAudio();
    if (this.reconnectTimer) return;
    this.reconnectTimer = setTimeout(
      () => {
        this.reconnectTimer = null;
        void this.connect().catch(() => {});
      },
      Math.min(15_000, 800 * 2 ** Math.min(this.failures++, 4)),
    );
  }
  private revoked() {
    this.setState("revoked");
    this.socket?.close();
    this.clearAudio();
  }
  async rpc<T>(method: string, params?: unknown): Promise<T> {
    const retryable =
      /^(connections\.list|models\.list|chat\.(list|read|message|attachment|resume|start|retry|stop)|live\.(connections|duplexPreference|snapshot|list|load|stop)|voice\.snapshot|interactions\.list|approvals\.list|connection\.certificate)$/.test(
        method,
      );
    for (let attempt = 0; attempt < (retryable ? 2 : 1); attempt++) {
      await this.connect();
      const endpoint = this.state.endpoint;
      if (!endpoint || !this.hasRoute(endpoint.url) || this.socket?.readyState !== WebSocket.OPEN) {
        if (retryable && attempt === 0) continue;
        throw new RemoteNetworkError("The remote route is reconnecting.");
      }
      const requestSocket = this.socket;
      const agentDiscovery = method === 'models.list' && (params as {externalAgent?: boolean})?.externalAgent === true;
      // A final speech drain or report may require several bounded host steps.
      // Abort promptly if this authenticated connection closes.
      const lifetime = agentDiscovery || method === 'live.summarize' || method === 'live.stop' ? new AbortController() : null;
      const disconnected = () => lifetime?.abort();
      if (lifetime) requestSocket.addEventListener('close', disconnected, { once: true });
      try {
        const response = await fetch(`${endpoint.url}/api/rpc`, {
          method: "POST",
          headers: {
            ...remoteRouteHeaders(endpoint.url),
            Authorization: `Bearer ${this.paired.token}`,
            "Content-Type": "application/json",
          },
          body: JSON.stringify({
            id: ++this.sequence,
            method,
            ...(params === undefined ? {} : { params }),
          }),
          signal: lifetime?.signal ?? timeoutSignal(method === 'chat.start' && (params as { attachments?: unknown[] })?.attachments?.length ? 145_000 : 35_000),
          credentials: "omit",
        });
        if (response.status === 401) this.revoked();
        if ([502, 503, 504].includes(response.status))
          throw new RemoteNetworkError("The remote route is reconnecting.");
        const result = await response.json();
        if (!response.ok)
          throw new Error(
            result.error || `Request failed (${response.status})`,
          );
        return result.result as T;
      } catch (error) {
        if (
          error instanceof RemoteNetworkError ||
          error instanceof TypeError ||
          (error instanceof DOMException &&
            ["TimeoutError", "AbortError"].includes(error.name))
        ) {
          // A timed-out request from a retired route must not tear down the
          // healthy replacement socket and interrupt its microphone again.
          if (this.socket === requestSocket) {
            this.socket?.close();
            this.socket = null;
            this.lost();
          }
          if (retryable && attempt === 0) continue;
          if (method === 'screen.input') throw new RemoteNetworkError('Screen input delivery is uncertain. Inspect the screen after reconnecting before acting again.');
          throw new RemoteNetworkError(
            "The connection changed. Reconnect and retry this operation.",
          );
        }
        throw error;
      } finally {
        if (lifetime) requestSocket.removeEventListener('close', disconnected);
      }
    }
    throw new RemoteNetworkError("Nexa is unreachable.");
  }
  recoverAudio() {
    this.socket?.close();
    this.lost();
  }
  audio(sessionId: string, data: string, method: 'live.audio' | 'voice.audio' = 'live.audio'): Promise<void> {
    if (
      this.state.phase !== "connected" ||
      this.socket?.readyState !== WebSocket.OPEN
    )
      return Promise.resolve();
    if (this.audioPending.size >= 16 || this.socket.bufferedAmount > 128 * 1024) {
      // A stalled route pauses capture through the existing reconnect protocol.
      // Never replay stale microphone data on the replacement connection.
      this.socket.close();
      this.lost();
      return Promise.resolve();
    }
    const id = ++this.sequence;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.socket?.close();
        this.lost();
      }, 3_000);
      this.audioPending.set(id, { resolve, reject, timer });
      this.socket!.send(
        JSON.stringify({
          id,
          method,
          params: { sessionId, data },
        }),
      );
    });
  }
  close() {
    this.disposed = true;
    if (this.monitor) clearInterval(this.monitor);
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    window.removeEventListener("online", this.online);
    window.removeEventListener('offline', this.offline);
    window.removeEventListener('pageshow', this.foreground);
    document.removeEventListener('visibilitychange', this.foreground);
    document.removeEventListener('securitypolicyviolation', this.policyViolation);
    this.socket?.close();
    this.socket = null;
    this.clearAudio();
    this.setState("closed");
  }
}
