import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

const paths = {
  sidebar: 'M2 3h16v14H2z M7 3v14', minimize: 'M4 10h12', maximize: 'M4 4h12v12H4z',
  restore: 'M7 6V3h10v10h-3 M3 7h10v10H3z', close: 'M4 4l12 12 M16 4L4 16',
};

function Glyph({name}: {name: keyof typeof paths}) {
  return <svg aria-hidden="true" viewBox="0 0 20 20" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.5"><path d={paths[name]}/></svg>;
}

export function TitleBar({collapsed, toggle}: {collapsed: boolean; toggle: () => void}) {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    if (!isTauri()) return;
    const sync = async () => setMaximized(await getCurrentWindow().isMaximized());
    void sync();
    window.addEventListener('resize', sync);
    return () => window.removeEventListener('resize', sync);
  }, []);
  const sidebarLabel = collapsed ? '展开侧边栏' : '折叠侧边栏';
  const sizeLabel = maximized ? '恢复' : '最大化';
  return <header className="title-bar">
    <strong className="brand" data-tauri-drag-region>Afterglow</strong>
    <button aria-label={sidebarLabel} title={sidebarLabel} aria-expanded={!collapsed} aria-controls="app-sidebar" onClick={toggle}><Glyph name="sidebar"/></button>
    <div className="title-drag" data-tauri-drag-region/>
    <button title="最小化" aria-label="最小化" onClick={() => void getCurrentWindow().minimize()}><Glyph name="minimize"/></button>
    <button title={sizeLabel} aria-label={sizeLabel} onClick={() => void getCurrentWindow().toggleMaximize()}><Glyph name={maximized ? 'restore' : 'maximize'}/></button>
    <button className="window-close" title="关闭窗口" aria-label="关闭窗口" onClick={() => void getCurrentWindow().close()}><Glyph name="close"/></button>
  </header>;
}
