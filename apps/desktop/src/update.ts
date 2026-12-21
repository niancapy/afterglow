import { useCallback, useEffect, useRef, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import type { Update } from '@tauri-apps/plugin-updater';
import { isAndroid } from './platform';

export type AppUpdate = {
  status: 'idle' | 'checking' | 'up-to-date' | 'available' | 'installing' | 'error';
  version?: string;
  date?: string;
  notes?: string;
  progress?: number;
  error?: string;
  check: () => Promise<void>;
  install: () => Promise<void>;
};

export function useAppUpdate(): AppUpdate {
  const updateRef = useRef<Update | null>(null);
  const [state, setState] = useState<Omit<AppUpdate, 'check' | 'install'>>({status: 'idle'});

  const check = useCallback(async () => {
    if (isAndroid || !isTauri()) return;
    setState({status: 'checking'});
    try {
      const {check: checkUpdate} = await import('@tauri-apps/plugin-updater');
      const update = await checkUpdate();
      await updateRef.current?.close();
      updateRef.current = update;
      setState(update ? {status: 'available', version: update.version, date: update.date, notes: update.body} : {status: 'up-to-date'});
    } catch (error) {
      setState({status: 'error', error: String(error)});
    }
  }, []);

  const install = useCallback(async () => {
    const update = updateRef.current;
    if (!update) return;
    setState(current => ({...current, status: 'installing', progress: 0, error: undefined}));
    let downloaded = 0;
    let contentLength: number | undefined;
    try {
      await update.downloadAndInstall(event => {
        if (event.event === 'Started') contentLength = event.data.contentLength;
        if (event.event === 'Progress') {
          downloaded += event.data.chunkLength;
          setState(current => ({...current, progress: contentLength ? downloaded / contentLength * 100 : undefined}));
        }
      }, {restartAfterInstall: true});
    } catch (error) {
      setState(current => ({...current, status: 'error', error: String(error)}));
    }
  }, []);

  useEffect(() => {
    void check();
    return () => { void updateRef.current?.close(); };
  }, [check]);

  return {...state, check, install};
}
