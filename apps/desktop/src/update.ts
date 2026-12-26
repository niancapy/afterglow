import { useCallback, useEffect, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import {
  checkAppUpdate,
  openAndroidUpdate,
  type AndroidUpdateAvailable,
  type AndroidUpdateUnavailable,
  type AppUpdateCheckResult,
  type WindowsUpdateAvailable,
} from './import-export-contract';
import { isAndroid } from './platform';

export type WindowsRelease = Omit<WindowsUpdateAvailable, 'status'>;
export type AndroidRelease = Omit<AndroidUpdateAvailable, 'status'>;
export type AvailableRelease = WindowsRelease | AndroidRelease;

export type UpdateCheckResult = AppUpdateCheckResult;
export type UpdateCheckOutcome = 'up-to-date' | 'available' | 'unavailable' | 'check-error' | null;

type Progress = { version: string; downloaded: number; total: number | null };
type DownloadedUpdate = { version: string; assetName: string; filePath: string; sha256: string; size: number };

export type UpdateState =
  | { status: 'idle' | 'checking' }
  | { status: 'up-to-date'; currentVersion: string }
  | { status: 'check-error'; error: string }
  | { status: 'available'; release: AvailableRelease; opening?: boolean; openError?: string }
  | { status: 'unavailable'; info: AndroidUpdateUnavailable }
  | { status: 'downloading'; release: WindowsRelease; progress: Progress | null; cancelling?: boolean; cancelError?: string }
  | { status: 'download-error'; release: WindowsRelease; error: string }
  | { status: 'downloaded' | 'installing'; release: WindowsRelease; downloaded: DownloadedUpdate }
  | { status: 'install-error'; release: WindowsRelease; downloaded: DownloadedUpdate; error: string };

export type AppUpdate = ReturnType<typeof useAppUpdate>;

function normalizeAvailable(result: WindowsUpdateAvailable | AndroidUpdateAvailable): AvailableRelease {
  if ('platform' in result && result.platform === 'android') {
    const { status: _, ...androidRelease } = result;
    return androidRelease;
  }
  const { status: _, ...winRelease } = result as WindowsUpdateAvailable;
  return {
    ...winRelease,
    platform: 'windows',
  };
}

export function useAppUpdate() {
  const [state, setState] = useState<UpdateState>({ status: 'idle' });

  const check = useCallback(async (options?: { manual?: boolean }): Promise<UpdateCheckOutcome> => {
    const manual = options && typeof options === 'object' && 'manual' in options
      ? Boolean(options.manual)
      : true;
    if (!isTauri()) return null;
    if (isAndroid && !manual) return null;

    setState({ status: 'checking' });
    try {
      const result = await checkAppUpdate();
      if (result.status === 'available') {
        setState({ status: 'available', release: normalizeAvailable(result) });
        return 'available';
      }
      if (result.status === 'unavailable') {
        setState({ status: 'unavailable', info: result });
        return 'unavailable';
      }
      setState({ status: 'up-to-date', currentVersion: result.currentVersion });
      return 'up-to-date';
    } catch (error) {
      setState({ status: 'check-error', error: String(error) });
      return 'check-error';
    }
  }, []);

  // Windows 启动静默检查一次；Android 启动零外联，仅在设置手动点击检查更新时触发。
  useEffect(() => {
    if (!isAndroid) void check({ manual: false });
  }, [check]);

  async function download() {
    if (state.status !== 'available' && state.status !== 'download-error' && state.status !== 'install-error') return;
    if (state.release.platform !== 'windows') return;
    const release = state.release;
    const { version } = release;
    setState({ status: 'downloading', release, progress: null });
    let unlisten: UnlistenFn | undefined;
    try {
      unlisten = await listen<Progress>('afterglow-update-progress', ({ payload }) => {
        if (payload.version !== version) return;
        setState(current => current.status === 'downloading' ? { ...current, progress: payload } : current);
      });
      setState({ status: 'downloading', release, progress: { version, downloaded: 0, total: release.assetSize } });
      const downloaded = await invoke<DownloadedUpdate>('download_app_update', { version });
      setState(current => current.status === 'downloading' && current.cancelling
        ? { status: 'available', release } : { status: 'downloaded', release, downloaded });
    } catch (error) {
      const message = String(error);
      setState(message === 'cancelled'
        ? { status: 'available', release }
        : { status: 'download-error', release, error: message });
    } finally {
      unlisten?.();
    }
  }

  async function cancel() {
    if (state.status !== 'downloading' || !state.progress || state.cancelling) return;
    setState({ ...state, cancelling: true, cancelError: undefined });
    try {
      await invoke<void>('cancel_app_update_download');
    } catch (error) {
      setState(current => current.status === 'downloading' && current.cancelling
        ? { ...current, cancelling: false, cancelError: String(error) } : current);
    }
  }

  async function install() {
    if (state.status !== 'downloaded' && state.status !== 'install-error') return;
    const { release, downloaded } = state;
    setState({ status: 'installing', release, downloaded });
    try {
      await invoke<void>('install_app_update', { version: downloaded.version });
    } catch (error) {
      setState({ status: 'install-error', release, downloaded, error: String(error) });
    }
  }

  async function openAndroid() {
    if (state.status !== 'available' || state.release.platform !== 'android' || state.opening) return;
    const release = state.release;
    setState({ status: 'available', release, opening: true, openError: undefined });
    try {
      await openAndroidUpdate(release.version);
      setState({ status: 'available', release, opening: false });
    } catch (error) {
      setState({ status: 'available', release, opening: false, openError: String(error) });
    }
  }

  return { state, check, download, cancel, install, openAndroid };
}
