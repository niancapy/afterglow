import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Icon } from './components/ui/icon';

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
    <div className="title-sidebar-head" data-tauri-drag-region>
      <strong className="brand" data-tauri-drag-region>Afterglow</strong>
      <button type="button" className="sidebar-toggle" aria-label={sidebarLabel} title={sidebarLabel}
        aria-expanded={!collapsed} aria-controls="app-sidebar" onClick={toggle}>
        <Icon name="sidebar" size={16} strokeWidth={1.6}/>
      </button>
    </div>
    <div className="title-drag" data-tauri-drag-region/>
    <div className="window-controls">
      <button type="button" title="最小化" aria-label="最小化" onClick={() => void getCurrentWindow().minimize()}>
        <Icon name="minimize" size={14} strokeWidth={1.5}/>
      </button>
      <button type="button" title={sizeLabel} aria-label={sizeLabel} onClick={() => void getCurrentWindow().toggleMaximize()}>
        <Icon name={maximized ? 'restore' : 'maximize'} size={14} strokeWidth={1.5}/>
      </button>
      <button type="button" className="window-close" title="关闭窗口" aria-label="关闭窗口" onClick={() => void getCurrentWindow().close()}>
        <Icon name="close" size={14} strokeWidth={1.5}/>
      </button>
    </div>
  </header>;
}
