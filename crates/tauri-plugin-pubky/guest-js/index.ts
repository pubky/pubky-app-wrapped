import { Channel, invoke } from '@tauri-apps/api/core';

const cmd = (name: string) => `plugin:pubky|${name}`;
/** Raw-body commands carry their JSON arguments in this header. */
const ARGS_HEADER = 'pubky-args';

export interface PluginError {
  kind:
    | 'not-implemented'
    | 'no-session'
    | 'session-expired'
    | 'auth'
    | 'out-of-scope'
    | 'unknown-app'
    | 'invalid-input'
    | 'unreachable'
    | 'rate-limited'
    | 'http'
    | 'too-large'
    | 'canceled'
    /** Sign-in and owned storage are refused in "everything" mode until the Rust SDK can use Tor. */
    | 'tor-unsupported'
    | 'internal'
    | 'sdk';
  message: string;
  retryAfterMs: number | null;
  /** The homeserver's status, for `http`. */
  status: number | null;
}

export interface SessionView {
  pubky: string;
  homeserver: string;
  capabilities: string;
  clientId: string;
  grantId: string | null;
  /** Unix seconds. */
  expiresAt: number | null;
  /** False when no OS credential store took the credential: the session ends with the app. */
  persisted: boolean;
}

/** The capabilities are not the page's to choose: the plugin asks for every hosted app's scopes. */
export interface AuthRequest {
  purpose: 'signin' | 'signup' | 'upgrade';
  /** The homeserver public key a signup creates the account on. */
  homeserver?: string;
  /** HTTP relay inbox base; the Rust SDK's default when absent. */
  relay?: string;
  inviteCode?: string;
  expectedSigner?: string;
  xCallback?: { source: string; success: string; error: string; cancel: string };
  fresh?: boolean;
}

export type AuthEvent =
  | { type: 'approved'; session: SessionView }
  | { type: 'failed'; code: string; message: string }
  | { type: 'canceled' };

export type Priority = 'auto' | 'low';

export interface GetRequest {
  url: string;
  fresh?: boolean;
  maxBytes?: number;
  timeoutMs?: number;
  priority?: Priority;
  requestId?: string;
}

export interface LockHandle {
  url: string;
  id: string;
}

export interface EventPageRequest {
  homeserver: string;
  users: Array<{ user: string; cursor: string | null }>;
  paths: string[];
  limit: number;
  reverse?: boolean;
  requestId?: string;
}

export type TorMode = 'onion-only' | 'everything' | 'off';

export interface TorStatus {
  mode: TorMode;
  bootstrap: number;
  ready: boolean;
  error: string | null;
  /** Sign-in and owned storage go direct whatever the mode, and are refused in "everything". */
  sessionTraffic: 'direct' | 'refused';
}

export interface FetchResult {
  status: number;
  body: Uint8Array;
}

export type ManyResult =
  | { kind: 'ok'; status: number; body: Uint8Array }
  | { kind: 'too-large'; status: number }
  | { kind: 'unreachable'; message: string }
  | { kind: 'rate-limited'; retryAfterMs: number | null }
  | { kind: 'invalid'; message: string }
  | { kind: 'canceled' };

const MANY_KINDS = ['ok', 'too-large', 'unreachable', 'rate-limited', 'invalid', 'canceled'] as const;
const text = new TextDecoder();

/** `u16 status` then the body. */
function readStatusBody(buffer: ArrayBuffer): FetchResult {
  const view = new DataView(buffer);
  return { status: view.getUint16(0), body: new Uint8Array(buffer, 2) };
}

/**
 * Per request `u8 kind, u16 status, u32 len, bytes`, in request order. A rate-limited item's bytes are its
 * `Retry-After` as a `u32` of milliseconds, when the homeserver sent one; failures carry their message.
 */
function readFrame(buffer: ArrayBuffer): ManyResult[] {
  const view = new DataView(buffer);
  const out: ManyResult[] = [];
  for (let at = 0; at < buffer.byteLength; ) {
    const kind = MANY_KINDS[view.getUint8(at)];
    const status = view.getUint16(at + 1);
    const len = view.getUint32(at + 3);
    const body = new Uint8Array(buffer, at + 7, len);
    at += 7 + len;
    switch (kind) {
      case 'ok':
        out.push({ kind, status, body });
        break;
      case 'too-large':
        out.push({ kind, status });
        break;
      case 'rate-limited':
        out.push({ kind, retryAfterMs: len === 4 ? new DataView(buffer, body.byteOffset, 4).getUint32(0) : null });
        break;
      case 'unreachable':
      case 'invalid':
        out.push({ kind, message: text.decode(body) });
        break;
      case 'canceled':
        out.push({ kind });
        break;
      default:
        throw new Error(`unknown frame kind ${view.getUint8(at - 7 - len)}`);
    }
  }
  return out;
}

const rawArgs = (args: unknown) => ({ headers: { [ARGS_HEADER]: JSON.stringify(args) } });

export interface AuthStarted {
  flowId: string;
  authorizationUrl: string;
}

export const session = {
  get: () => invoke<SessionView | null>(cmd('session_get')),
  /** The session once loaded and on every change, `null` when signed out. The contract's `onChange`. */
  async watch(onChange: (session: SessionView | null) => void) {
    const channel = new Channel<SessionView | null>();
    channel.onmessage = onChange;
    await invoke<void>(cmd('session_watch'), { onChange: channel });
  },
  async startAuth(request: AuthRequest, onEvent: (event: AuthEvent) => void) {
    const channel = new Channel<AuthEvent>();
    channel.onmessage = onEvent;
    return invoke<AuthStarted>(cmd('auth_start'), { request, onEvent: channel });
  },
  /** The sign-in a restart interrupted, still waiting for its signer, or `null`; `onEvent` gets its outcome. */
  async resumeAuth(onEvent: (event: AuthEvent) => void) {
    const channel = new Channel<AuthEvent>();
    channel.onmessage = onEvent;
    return invoke<AuthStarted | null>(cmd('auth_resume'), { onEvent: channel });
  },
  cancelAuth: (flowId: string) => invoke<void>(cmd('auth_cancel'), { flowId }),
  signout: () => invoke<void>(cmd('session_signout')),
};

export const storage = {
  get: async (request: GetRequest) => readStatusBody(await invoke<ArrayBuffer>(cmd('storage_get'), { request })),
  getMany: async (requests: GetRequest[]) => readFrame(await invoke<ArrayBuffer>(cmd('storage_get_many'), { requests })),
  put: (url: string, body: Uint8Array, lock?: LockHandle) =>
    invoke<{ status: number }>(cmd('storage_put'), body, rawArgs({ url, lock })),
  delete: (url: string, lock?: LockHandle) => invoke<{ status: number }>(cmd('storage_delete'), { request: { url, lock } }),
  list: (request: { url: string; cursor?: string; limit?: number; reverse?: boolean; shallow?: boolean }) =>
    invoke<string[]>(cmd('storage_list'), { request }),
  lock: (url: string, seconds: number) => invoke<LockHandle | 'locked' | 'unsupported'>(cmd('storage_lock'), { url, seconds }),
  refreshLock: (lock: LockHandle, seconds: number) => invoke<boolean>(cmd('storage_lock_refresh'), { lock, seconds }),
  unlock: (lock: LockHandle) => invoke<void>(cmd('storage_unlock'), { lock }),
  cancel: (requestId: string) => invoke<void>(cmd('request_cancel'), { requestId }),
};

export const events = {
  read: async (request: EventPageRequest) => new Uint8Array(await invoke<ArrayBuffer>(cmd('events_read'), { request })),
  /**
   * A live `/events-stream` of public paths, as raw body chunks for the app's incremental decoder. `onEnd` runs when
   * the stream closes, including when a Tor mode switch closed it; reopen from the last cursor.
   */
  async subscribe(
    request: { user: string; cursor?: string | null; paths: string[] },
    onChunk: (chunk: Uint8Array) => void,
    onEnd: () => void,
  ) {
    const channel = new Channel<number[] | ArrayBuffer>();
    channel.onmessage = (data) => {
      const chunk = data instanceof ArrayBuffer ? new Uint8Array(data) : Uint8Array.from(data);
      // The plugin never sends an empty chunk except to mark the end.
      if (chunk.byteLength === 0) onEnd();
      else onChunk(chunk);
    };
    const id = await invoke<string>(cmd('events_subscribe'), { request, onChunk: channel });
    return () => invoke<void>(cmd('events_unsubscribe'), { subscriptionId: id });
  },
};

export const pkarr = {
  resolve: (user: string) => invoke<{ homeserver: string; signedAt: number } | null>(cmd('pkarr_resolve'), { user }),
};

export const service = {
  fetch: async (url: string, init: { method?: string; headers?: Record<string, string>; body?: Uint8Array } = {}) =>
    readStatusBody(
      await invoke<ArrayBuffer>(cmd('service_fetch'), init.body ?? new Uint8Array(), rawArgs({ url, method: init.method, headers: init.headers })),
    ),
};

export const tor = {
  status: () => invoke<TorStatus>(cmd('tor_status')),
  setMode: (mode: TorMode) => invoke<void>(cmd('tor_set_mode'), { mode }),
  async watch(onStatus: (status: TorStatus) => void) {
    const channel = new Channel<TorStatus>();
    channel.onmessage = onStatus;
    await invoke<void>(cmd('tor_watch'), { onStatus: channel });
  },
};

const respondMedia = (id: string, answer: { bytes: Uint8Array; mime: string } | null) =>
  invoke<void>(cmd('media_respond'), answer?.bytes ?? new Uint8Array(), rawArgs({ id, mime: answer?.mime }));

export const media = {
  /**
   * Answers the `/_pubky/` requests of this window from `handler`, as the service worker does on the web; `null` is a
   * 404. The plugin keeps answers on disk and asks again after sign-out.
   */
  async serve(handler: (path: string) => Promise<{ bytes: Uint8Array; mime: string } | null>) {
    const channel = new Channel<{ id: string; path: string }>();
    channel.onmessage = ({ id, path }) => {
      handler(path)
        .catch(() => null)
        .then((answer) => respondMedia(id, answer));
    };
    await invoke<void>(cmd('media_serve'), { onRequest: channel });
  },
};

export const files = {
  save: (name: string, bytes: Uint8Array, mime: string) => invoke<boolean>(cmd('file_save'), bytes, rawArgs({ name, mime })),
};
