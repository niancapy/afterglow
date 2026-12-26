import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { EntryData } from './entry-layout';

export type CoverRef = { workId: number } | { sourceRef: string };

export function Cover({ entry, asset, lazy }: { entry: EntryData; asset?: CoverRef | null; lazy?: boolean }) {
  const { category, title } = entry;
  const tone = (entry.work_id ?? title.charCodeAt(0) + title.charCodeAt(title.length - 1)) % 9;
  const cover = useRef<HTMLSpanElement>(null);
  const local = asset && 'workId' in asset ? asset.workId : undefined;
  const remote = asset && 'sourceRef' in asset ? asset.sourceRef : undefined;
  const key = local ?? remote;
  const [result, setResult] = useState<{ key: number | string; url: string | null } | null>(null);

  useEffect(() => {
    if (local === undefined && remote === undefined) return;
    let live = true;
    let url = '';
    const element = cover.current!;
    const activeKey = (local ?? remote)!;
    async function load() {
      try {
        const data = local !== undefined
          ? await invoke<number[]>('read_local_cover', { workId: local })
          : await invoke<number[]>('read_source_cover', { sourceRef: remote });
        if (!live) return;
        if (!data.length) {
          setResult({ key: activeKey, url: null });
          return;
        }
        url = URL.createObjectURL(new Blob([Uint8Array.from(data)]));
        setResult({ key: activeKey, url });
      } catch (reason) {
        if (live) {
          element.title = `封面读取失败：${reason}`;
          setResult({ key: activeKey, url: null });
        }
      }
    }
    let observer: IntersectionObserver | undefined;
    if (lazy) {
      observer = new IntersectionObserver((entries, current) => {
        if (!live || !entries.some(item => item.isIntersecting)) return;
        current.disconnect();
        void load();
      }, { root: element.closest('main'), rootMargin: '200px 0px' });
      observer.observe(element);
    } else {
      void load();
    }
    return () => {
      live = false;
      observer?.disconnect();
      element.removeAttribute('title');
      if (url) URL.revokeObjectURL(url);
    };
  }, [local, remote, lazy]);

  const loading = key !== undefined && result?.key !== key;
  const imageUrl = key !== undefined && result?.key === key ? result.url : null;

  return (
    <span
      ref={cover}
      className={`work-cover cover-${category}`}
      data-tone={tone}
      data-loading={loading ? 'true' : undefined}
      aria-hidden="true"
    >
      {imageUrl ? (
        <img alt="" src={imageUrl} onError={() => setResult({ key: key!, url: null })} />
      ) : loading ? null : (
        <span>{title}</span>
      )}
    </span>
  );
}
