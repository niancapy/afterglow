import { useCallback, useEffect, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isAndroid } from './platform';

type Release = {
  currentVersion: string;
  version: string;
  notes: string;
  publishedAt: string;
  releaseUrl: string;
  assetName: string;
  assetSize: number;
  sha256: string;
};

export type UpdateCheckResult =
  | {status: 'up-to-date'; currentVersion: string}
  | ({status: 'available'} & Release);

type Progress = {version: string; downloaded: number; total: number | null};
type DownloadedUpdate = {version: string; assetName: string; filePath: string; sha256: string; size: number};

type UpdateState =
  | {status: 'idle' | 'checking'}
  | {status: 'up-to-date'; currentVersion: string}
  | {status: 'check-error'; error: string}
  | {status: 'available'; release: Release}
  | {status: 'downloading'; release: Release; progress: Progress | null; cancelling?: boolean; cancelError?: string}
  | {status: 'download-error'; release: Release; error: string}
  | {status: 'downloaded' | 'installing'; release: Release; downloaded: DownloadedUpdate}
  | {status: 'install-error'; release: Release; downloaded: DownloadedUpdate; error: string};

export type AppUpdate = ReturnType<typeof useAppUpdate>;

export function useAppUpdate() {
  const [state, setState] = useState<UpdateState>({status: 'idle'});

  const check = useCallback(async () => {
    if (isAndroid || !isTauri()) return;
    setState({status: 'checking'});
    try {
      const result = await invoke<UpdateCheckResult>('check_app_update');
      setState(result.status === 'available' ? {status: 'available', release: result} : result);
    } catch (error) {
      setState({status: 'check-error', error: String(error)});
    }
  }, []);

  useEffect(() => { void check(); }, [check]);

  async function download() {
    if (state.status !== 'available' && state.status !== 'download-error' && state.status !== 'install-error') return;
    const {release} = state;
    const {version} = release;
    setState({status: 'downloading', release, progress: null});
    let unlisten: UnlistenFn | undefined;
    try {
      unlisten = await listen<Progress>('afterglow-update-progress', ({payload}) => {
        if (payload.version !== version) return;
        setState(current => current.status === 'downloading' ? {...current, progress: payload} : current);
      });
      setState({status: 'downloading', release, progress: {version, downloaded: 0, total: release.assetSize}});
      const downloaded = await invoke<DownloadedUpdate>('download_app_update', {version});
      setState(current => current.status === 'downloading' && current.cancelling
        ? {status: 'available', release} : {status: 'downloaded', release, downloaded});
    } catch (error) {
      const message = String(error);
      setState(message === 'cancelled' ? {status: 'available', release}
        : {status: 'download-error', release, error: message});
    } finally {
      unlisten?.();
    }
  }

  async function cancel() {
    if (state.status !== 'downloading' || !state.progress || state.cancelling) return;
    setState({...state, cancelling: true, cancelError: undefined});
    try {
      await invoke<void>('cancel_app_update_download');
    } catch (error) {
      setState(current => current.status === 'downloading' && current.cancelling
        ? {...current, cancelling: false, cancelError: String(error)} : current);
    }
  }

  async function install() {
    if (state.status !== 'downloaded' && state.status !== 'install-error') return;
    const {release, downloaded} = state;
    setState({status: 'installing', release, downloaded});
    try {
      await invoke<void>('install_app_update', {version: downloaded.version});
    } catch (error) {
      setState({status: 'install-error', release, downloaded, error: String(error)});
    }
  }

  return {state, check, download, cancel, install};
}
