import { useEffect, useState } from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Icon } from './components/ui/icon';

function supportsTauriEvents() {
  return typeof (window as { __TAURI_INTERNALS__?: { transformCallback?: unknown } })
    .__TAURI_INTERNALS__?.transformCallback === 'function';
}

export function TitleBar({ collapsed, toggle }: { collapsed: boolean; toggle: () => void }) {
  const [maximized, setMaximized] = useState(false);
  const [focused, setFocused] = useState(() =>
    typeof document === 'undefined' ? true : document.hasFocus()
  );

  useEffect(() => {
    const onFocus = () => setFocused(true);
    const onBlur = () => setFocused(false);
    window.addEventListener('focus', onFocus);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('blur', onBlur);
    };
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlistenResize: (() => void) | undefined;
    let unlistenFocus: (() => void) | undefined;
    const win = getCurrentWindow();

    const syncMaximized = async () => {
      try {
        const next = await win.isMaximized();
        if (!disposed && typeof next === 'boolean') setMaximized(next);
      } catch {
        // 忽略窗口状态读取失败（例如非桌面测试环境）
      }
    };

    void syncMaximized();
    window.addEventListener('resize', syncMaximized);

    if (supportsTauriEvents()) {
      void win
        .onResized(() => {
          void syncMaximized();
        })
        .then(fn => {
          if (disposed) fn();
          else unlistenResize = fn;
        })
        .catch(() => {});

      void win
        .onFocusChanged(({ payload }) => {
          if (!disposed) setFocused(payload);
        })
        .then(fn => {
          if (disposed) fn();
          else unlistenFocus = fn;
        })
        .catch(() => {});
    }

    return () => {
      disposed = true;
      window.removeEventListener('resize', syncMaximized);
      unlistenResize?.();
      unlistenFocus?.();
    };
  }, []);

  const sidebarLabel = collapsed ? '展开侧边栏' : '折叠侧边栏';
  const sizeLabel = maximized ? '恢复' : '最大化';

  return (
    <header
      className="title-bar"
      data-focused={focused ? 'true' : 'false'}
      data-maximized={maximized ? 'true' : 'false'}
    >
      <div className="title-sidebar-head" data-tauri-drag-region>
        <strong className="brand" data-tauri-drag-region>
          Afterglow
        </strong>
        <button
          type="button"
          className="sidebar-toggle"
          aria-label={sidebarLabel}
          title={sidebarLabel}
          aria-expanded={!collapsed}
          aria-controls="app-sidebar"
          onClick={toggle}
        >
          <Icon name="sidebar" size={16} strokeWidth={1.6} />
        </button>
      </div>
      <div className="title-drag" data-tauri-drag-region />
      <div className="window-controls" role="group" aria-label="窗口控制">
        <button
          type="button"
          className="window-control"
          title="最小化"
          aria-label="最小化"
          onClick={() => void getCurrentWindow().minimize()}
        >
          <Icon name="minimize" size={15} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className="window-control"
          title={sizeLabel}
          aria-label={sizeLabel}
          onClick={() => void getCurrentWindow().toggleMaximize()}
        >
          <Icon name={maximized ? 'restore' : 'maximize'} size={15} strokeWidth={1.5} />
        </button>
        <button
          type="button"
          className="window-control window-close"
          title="关闭窗口"
          aria-label="关闭窗口"
          onClick={() => void getCurrentWindow().close()}
        >
          <Icon name="close" size={14} strokeWidth={1.55} />
        </button>
      </div>
    </header>
  );
}
