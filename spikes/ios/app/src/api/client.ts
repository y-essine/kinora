import { useEffect, useState } from 'react';
import * as Kinora from '../../modules/kinora';
import { record, routeName, serverTime } from '../dev/perf';

/**
 * Kinora's own account and backend (spikes/backend, https://kinora-api.yessine.xyz). Separate from the
 * YouTube sign-in: this one is an email and a 6-digit code, and it carries sessions and sync.
 *
 * Tokens: a 15-minute access JWT, refreshed ahead of expiry with a one-use refresh token (the server
 * rotates it; a refresh token used twice revokes the device, so refreshes are single-flight here).
 */

export const DEFAULT_BASE = 'https://kinora-api.yessine.xyz';

export type User = { id: string; email: string | null; name: string | null };
type Account = { base: string; access: string; accessExp: number; refresh: string; user: User };
type Tokens = { access: string; refresh: string; expires_in: number; user: User };

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    /** The server's current document on a 409. */
    readonly current?: unknown,
  ) {
    super(message);
  }
}

let account: Account | null = Kinora.kept<Account>('account');
const listeners = new Set<(a: Account | null) => void>();

function save(next: Account | null) {
  account = next;
  Kinora.keep('account', next);
  listeners.forEach((l) => l(next));
}

/** The server in use: the account's, or a dev override (`Kinora.keep('api-base', url)`), or the default. */
export function apiBase(): string {
  return account?.base ?? Kinora.kept<string>('api-base') ?? DEFAULT_BASE;
}

export function currentUser(): User | null {
  return account?.user ?? null;
}

export function useAccount(): User | null {
  const [a, setA] = useState(account);
  useEffect(() => {
    listeners.add(setA);
    return () => {
      listeners.delete(setA);
    };
  }, []);
  return a?.user ?? null;
}

/** Times one request (dev only, see src/dev/perf.ts): name is METHOD path without ids, plus the server's own time. */
async function raw(base: string, method: string, path: string, body?: unknown, token?: string): Promise<unknown> {
  const t0 = Date.now();
  const note: { server?: number } = {};
  let ok = false;
  try {
    const out = await send(base, method, path, body, token, note);
    ok = true;
    return out;
  } finally {
    record(routeName(method, path), Date.now() - t0, ok, note.server);
  }
}

async function send(base: string, method: string, path: string, body: unknown, token: string | undefined, note: { server?: number }): Promise<unknown> {
  let res: Response;
  try {
    res = await fetch(base + path, {
      method,
      headers: {
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
        ...(token ? { authorization: `Bearer ${token}` } : {}),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ApiError(0, 'offline', 'Kinora’s server can’t be reached');
  }
  note.server = serverTime(res.headers?.get?.('server-timing'));
  if (res.status === 204) return null;
  const text = await res.text();
  const json = text ? safeJson(text) : null;
  if (!res.ok) {
    const j = (json ?? {}) as { error?: string; message?: string; current?: unknown };
    throw new ApiError(res.status, j.error ?? `http_${res.status}`, j.message ?? `HTTP ${res.status}`, j.current);
  }
  return json;
}

function safeJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

function adopt(base: string, t: Tokens) {
  save({ base, access: t.access, accessExp: Date.now() + t.expires_in * 1000, refresh: t.refresh, user: t.user });
}

/** A new account with just a name (unique; 409 `taken` when someone has it). */
export async function register(name: string): Promise<User> {
  const base = apiBase();
  const t = (await raw(base, 'POST', '/v1/auth/register', { name: name.trim(), device: 'iPhone' })) as Tokens;
  adopt(base, t);
  return t.user;
}

/** On a signed-in device: a 6-character code that signs another device in (5 minutes, once). */
export const pairCode = () => api<{ code: string; expires_in: number }>('POST', '/v1/auth/pair');

/** On the new device: the code shown on the signed-in one. */
export async function claimPair(code: string): Promise<User> {
  const base = apiBase();
  const t = (await raw(base, 'POST', '/v1/auth/pair/claim', { code: code.trim().toUpperCase(), device: 'iPhone' })) as Tokens;
  adopt(base, t);
  return t.user;
}

/** Step 1 of signing in with an email (no mailer yet: unused by the app): mails (for now: logs, `bin/kinora codes`) a 6-digit code. */
export async function requestCode(email: string): Promise<void> {
  await raw(apiBase(), 'POST', '/v1/auth/code', { email: email.trim() });
}

/** Step 2: the code gets this device its tokens (and creates the account the first time). */
export async function verifyCode(email: string, code: string): Promise<User> {
  const base = apiBase();
  const t = (await raw(base, 'POST', '/v1/auth/verify', {
    email: email.trim(),
    code: code.trim(),
    device: 'iPhone',
  })) as Tokens;
  adopt(base, t);
  return t.user;
}

let refreshing: Promise<string | null> | null = null;

/** A fresh access token, refreshing once for everyone waiting; null when signed out. */
async function accessToken(force = false): Promise<string | null> {
  const a = account;
  if (!a) return null;
  if (!force && a.accessExp - Date.now() > 60_000) return a.access;
  refreshing ??= (async () => {
    try {
      const t = (await raw(a.base, 'POST', '/v1/auth/refresh', { refresh: a.refresh })) as Tokens;
      adopt(a.base, t);
      return t.access;
    } catch (e) {
      // Revoked or expired: this device is signed out. Offline: keep the account, try again later.
      if (e instanceof ApiError && (e.status === 401 || e.status === 403)) save(null);
      if (e instanceof ApiError && e.status === 0) return null;
      throw e;
    } finally {
      refreshing = null;
    }
  })();
  return refreshing;
}

/** For the live channel's URL (`?token=`). */
export const freshAccessToken = () => accessToken();

/** An authenticated call; retries once with a new token on 401. */
export async function api<T>(method: string, path: string, body?: unknown): Promise<T> {
  const token = await accessToken();
  if (!token) throw new ApiError(401, 'signed_out', 'Sign in to Kinora first');
  try {
    return (await raw(apiBase(), method, path, body, token)) as T;
  } catch (e) {
    if (!(e instanceof ApiError) || e.status !== 401) throw e;
    const again = await accessToken(true);
    if (!again) throw e;
    return (await raw(apiBase(), method, path, body, again)) as T;
  }
}

export async function signOut(): Promise<void> {
  const a = account;
  save(null);
  if (a) await raw(a.base, 'POST', '/v1/auth/logout', { refresh: a.refresh }).catch(() => {});
}
