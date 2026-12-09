import { useEffect, useState } from 'react';
import { AppState } from 'react-native';
import * as Kinora from '../../modules/kinora';
import { api, apiBase, currentUser } from '../api/client';

/**
 * App updates over the air: new JS for a release build, from Kinora's server, without a cable.
 * The checks that matter are native (modules/kinora/ios/Ota.swift: the publisher's signature, every
 * file's hash, the native build it was made for, the trial and the way back); this file only asks the
 * server now and then and hands over what it answers. An update is used from the next cold launch.
 * Kinora Dev and the web preview have none of it (`otaStatus()` is null or not enabled).
 */

/** How often the server is asked while the app is in use. */
const EVERY = 60 * 60 * 1000;
/** After a check that failed (no network): sooner than that. */
const RETRY = 5 * 60 * 1000;
/** The first screen has been up this long: the running update is kept (else two bad launches drop it). */
const SETTLED = 3000;

export type CheckResult = 'off' | 'current' | 'installed' | 'failed';

let nextCheck = 0;
let checking: Promise<CheckResult> | null = null;
const listeners = new Set<() => void>();

/**
 * Asks the server for a newer update for this native build and installs it for the next launch.
 * Throttled (hourly) unless `force`. Never throws.
 */
export function checkForUpdate(force = false): Promise<CheckResult> {
  const status = Kinora.otaStatus();
  if (!status?.enabled) return Promise.resolve('off');
  if (checking) return checking;
  if (!force && Date.now() < nextCheck) return Promise.resolve('current');
  nextCheck = Date.now() + EVERY;
  checking = (async (): Promise<CheckResult> => {
    try {
      const base = apiBase();
      const query = [`runtime=${encodeURIComponent(status.runtime)}`, `channel=${encodeURIComponent(status.channel)}`];
      if (status.applied) query.push(`current=${encodeURIComponent(status.applied)}`);
      const res = await fetch(`${base}/v1/app/update?${query.join('&')}`);
      if (res.status === 204) return 'current';
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const { manifest, signature } = (await res.json()) as { manifest: string; signature: string };
      const before = Kinora.otaStatus();
      const after = await Kinora.otaInstall(manifest, signature, base);
      listeners.forEach((l) => l());
      return after.pending?.id !== before?.pending?.id || after.reverting !== before?.reverting ? 'installed' : 'current';
    } catch (e) {
      console.warn('Kinora update:', e instanceof Error ? e.message : String(e));
      nextCheck = Date.now() + RETRY;
      return 'failed';
    } finally {
      checking = null;
      report();
    }
  })();
  return checking;
}

/** Signed in: tells the server which update this phone runs and has waiting (`select … from ota_seen`). */
function report() {
  const status = Kinora.otaStatus();
  if (!status?.enabled || !currentUser()) return;
  api('POST', '/v1/app/seen', { runtime: status.runtime, running: status.running?.id ?? null, pending: status.pending?.id ?? null }).catch(() => {});
}

/** Once, at the root: confirms the running update once the app is up, then checks now and on every return to the app. */
export function useAppUpdates() {
  useEffect(() => {
    if (!Kinora.otaStatus()?.enabled) return;
    const settled = setTimeout(() => {
      Kinora.otaMarkGood();
      void checkForUpdate();
    }, SETTLED);
    const sub = AppState.addEventListener('change', (s) => {
      // Not before the running update is confirmed (nextCheck is still 0 then, and the timer above checks).
      if (s === 'active' && nextCheck > 0) void checkForUpdate();
    });
    return () => {
      clearTimeout(settled);
      sub.remove();
    };
  }, []);
}

/** For Settings > About; follows an update being installed while the page is open. */
export function useOtaStatus(): Kinora.OtaStatus | null {
  const [status, setStatus] = useState(() => Kinora.otaStatus());
  useEffect(() => {
    const refresh = () => setStatus(Kinora.otaStatus());
    listeners.add(refresh);
    return () => {
      listeners.delete(refresh);
    };
  }, []);
  return status;
}

/** "2026-12-09 14:32", local time. */
function stamp(ms: number): string {
  const d = new Date(ms);
  const two = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`;
}

/** One line for About: which JS this is, and whether a newer one waits for the next launch. */
export function describeUpdate(status: Kinora.OtaStatus | null): string | null {
  if (!status?.runtime) return null;
  const running = status.running ? `Update ${stamp(status.running.created)}` : 'Built in';
  // A waiting update takes the place of the build id: the line stays one row.
  if (status.pending) return `${running} · newer one on next launch`;
  if (status.reverting) return `${running} · built in on next launch`;
  return `${running} · ${status.runtime.slice(0, 8)}`;
}
