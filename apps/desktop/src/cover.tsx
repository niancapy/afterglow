import { useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { EntryData } from './entry-layout';

export type CoverRef = { workId: number } | { sourceRef: string };
export function Cover({ entry, asset, lazy }: {entry: EntryData; asset?: CoverRef | null; lazy?: boolean}) {
  const { category, title } = entry;
  const tone = (entry.work_id ?? title.charCodeAt(0) + title.charCodeAt(title.length - 1)) % 9;
  const cover = useRef<HTMLSpanElement>(null);
  const local = asset && 'workId' in asset ? asset.workId : undefined;
  const remote = asset && 'sourceRef' in asset ? asset.sourceRef : undefined;
  const [image, setImage] = useState<{key: number | string; url: string} | null>(null);
  useEffect(() => {
    if (local === undefined && remote === undefined) return;
    let live = true, url = '';
    const element = cover.current!;
    async function load() {
      try {
        const data = local !== undefined ? await invoke<number[]>('read_local_cover', { workId: local }) : await invoke<number[]>('read_source_cover', { sourceRef: remote });
        if (!live || !data.length) return;
        url = URL.createObjectURL(new Blob([Uint8Array.from(data)]));
        setImage({key: (local ?? remote)!, url});
      } catch (reason) {
        if (live) element.title = `封面读取失败：${reason}`;
      }
    }
    let observer: IntersectionObserver | undefined;
    if (lazy) {
      observer = new IntersectionObserver((entries, current) => {
        if (!live || !entries.some(entry => entry.isIntersecting)) return;
        current.disconnect();
        void load();
      }, {root: element.closest('main'), rootMargin: '200px 0px'});
      observer.observe(element);
    } else void load();
    return () => {
      live = false;
      observer?.disconnect();
      element.removeAttribute('title');
      if (url) URL.revokeObjectURL(url);
    };
  }, [local, remote, lazy]);
  return <span ref={cover} className={`work-cover cover-${category}`} data-tone={tone} aria-hidden="true">
    {image && image.key === (local ?? remote) ? <img alt="" src={image.url} onError={() => setImage(null)} /> : <span>{title}</span>}
  </span>;
}
