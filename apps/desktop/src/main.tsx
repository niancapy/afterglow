import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Tooltip } from 'radix-ui';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { categories, categoryTerms, CollectForm, type Category } from './collect';
import { Button } from './components/ui/button';
import { Icon, type IconName } from './components/ui/icon';
import { Input } from './components/ui/input';
import { PageHeader } from './components/ui/page-header';
import { DesktopMenu, type MenuAction } from './context-menu';
import { Dialog } from './dialog';
import { isAndroid } from './platform';
import { Search } from './search';
import {
  Settings,
  UpdatePanel,
  applyTheme,
  defaultPreferences,
  layouts,
  normalizePreferences,
  readSettings,
  saveSettings,
  sections,
  type Layout,
  type Preferences,
  type SettingsOperation,
  type SettingsSection,
} from './settings';
import { Shelf, type ShelfView } from './shelf';
import { SearchSourceDialog } from './source-settings';
import { Statistics } from './statistics';
import { phases, useSync } from './sync-settings';
import { TitleBar } from './title-bar';
import { useAppUpdate } from './update';
import { WorkDialog, type CandidatePanel, type OpenWork, type Row, type WorkTarget } from './work-dialog';
import './style.css';

const LAST_CATEGORY_KEY = 'afterglow:last-category';
const SIDEBAR_COLLAPSED_KEY = 'afterglow:sidebar-collapsed';

const pages = { ...categories, search: '搜索', statistics: '个人统计' };
const layoutIcons: Record<Layout, IconName> = {
  grid4: 'layout-grid-lg',
  grid5: 'layout-grid-sm',
  detail: 'layout-detail',
  compact: 'layout-compact',
};
const updateLabels = {
  available: '发现新版本',
  downloading: '正在下载',
  downloaded: '等待安装',
  installing: '正在安装',
  'download-error': '下载失败',
  'install-error': '安装失败',
};
const initialView: ShelfView = { filter: 'all', keyword: '' };
const narrowWindow = matchMedia('(max-width:650px)');
const availableSections = sections.filter(name => !isAndroid || name !== '云同步设置');

function watchWidth(notify: () => void) {
  narrowWindow.addEventListener('change', notify);
  return () => narrowWindow.removeEventListener('change', notify);
}

function readStoredCategory(): Category {
  try {
    const stored = localStorage.getItem(LAST_CATEGORY_KEY);
    if (stored && stored in categories) return stored as Category;
  } catch {
    // 忽略本地存储不可用场景
  }
  return 'book';
}

function writeStoredCategory(next: Category) {
  try {
    localStorage.setItem(LAST_CATEGORY_KEY, next);
  } catch {
    // 忽略本地存储不可用场景
  }
}

function readStoredSidebarCollapsed(): boolean | undefined {
  try {
    const stored = localStorage.getItem(SIDEBAR_COLLAPSED_KEY);
    if (stored === 'true') return true;
    if (stored === 'false') return false;
  } catch {
    // 忽略本地存储不可用场景
  }
  return undefined;
}

function writeStoredSidebarCollapsed(collapsed: boolean) {
  try {
    localStorage.setItem(SIDEBAR_COLLAPSED_KEY, String(collapsed));
  } catch {
    // 忽略本地存储不可用场景
  }
}

function clearStoredSidebarCollapsed() {
  try {
    localStorage.removeItem(SIDEBAR_COLLAPSED_KEY);
  } catch {
    // 忽略本地存储不可用场景
  }
}

type Page = keyof typeof pages;
type Overlay = { manual: Category; initialTitle?: string } | 'sources' | WorkTarget | CandidatePanel;
type SyncBanner = { kind: 'success' | 'error' | 'preview'; message: string };

function App() {
  const update = useAppUpdate();
  const [showUpdate, setShowUpdate] = useState(false);
  const updateTrigger = useRef<HTMLButtonElement>(null);
  const releaseState = 'release' in update.state ? update.state : null;
  const updateTitle = releaseState && `${updateLabels[releaseState.status]} v${releaseState.release.version}`;
  const closeUpdate = () => setShowUpdate(false);

  useEffect(() => {
    if (update.state.status !== 'downloaded') return;
    if (document.activeElement === document.body) updateTrigger.current?.focus({ preventScroll: true });
    setShowUpdate(true);
  }, [update.state.status]);

  const [page, setPage] = useState<Page>('book');
  const [category, setCategory] = useState<Category>('book');
  const [views, setViews] = useState<Partial<Record<Category, ShelfView>>>({});
  const [searchTerm, setSearchTerm] = useState('');
  const searchDraft = useRef<{ category: Category; keyword: string }>({ category: 'book', keyword: '' });
  const workspace = useRef<HTMLElement>(null);
  const scrollPositions = useRef<Partial<Record<Page, number>>>({});
  const beforeFind = useRef<Partial<Record<Category, number>>>({});
  const view = views[category] ?? initialView;
  const [rows, setRows] = useState<Row[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [issues, setIssues] = useState<string[]>([]);
  const [overlay, setOverlay] = useState<Overlay | null>(null);
  const [inSettings, setInSettings] = useState(false);
  const [operation, setOperation] = useState<SettingsOperation>(null);
  const [section, setSection] = useState<SettingsSection>(null);
  const [settingsResetSignal, setSettingsResetSignal] = useState(0);
  const [sidebarOverride, setSidebarOverride] = useState<boolean | undefined>(() =>
    isAndroid ? undefined : readStoredSidebarCollapsed()
  );
  const sidebarUserToggled = useRef(false);
  const userNavigated = useRef(false);
  const appliedInitialCategory = useRef(false);
  const narrow = useSyncExternalStore(watchWidth, () => narrowWindow.matches);
  const collapsed = sidebarOverride ?? narrow;
  const settingsTrigger = useRef<HTMLButtonElement>(null);
  const sourceBack = useRef<HTMLButtonElement>(null);
  const [preferences, setPreferences] = useState<Preferences>(defaultPreferences);
  const [settingsError, setSettingsError] = useState('');
  const [settingsReady, setSettingsReady] = useState(false);
  const [savingLayout, setSavingLayout] = useState(false);
  const [layoutError, setLayoutError] = useState('');
  const [findOpen, setFindOpen] = useState(false);
  const findTrigger = useRef<HTMLButtonElement>(null);
  const androidFindInput = useRef<HTMLInputElement>(null);
  const restoreFindFocus = useRef(false);
  const revision = useRef(0);
  const displayedRevision = revision.current;

  async function workSaved(work?: Row) {
    if (!work || loading || error || issues.length || displayedRevision !== revision.current) return refresh();
    revision.current++;
    setRows(current => current.map(row => (row.work_id === work.work_id ? work : row)));
  }

  async function refresh() {
    const turn = ++revision.current;
    setLoading(true);
    try {
      const result = await invoke<{ rows: Row[]; issues: string[] }>('list_library');
      if (turn === revision.current) {
        setRows(result.rows);
        setIssues(result.issues);
        setError('');
      }
    } catch (reason) {
      if (turn === revision.current) setError(`读取收藏失败：${reason}`);
    } finally {
      if (turn === revision.current) setLoading(false);
    }
  }

  useEffect(() => {
    void refresh();
  }, []);

  const sync = useSync(refresh);
  const navLocked = Boolean(operation) || sync.busy;
  const phase = sync.busy ? 'running' : sync.status?.phase ?? 'unconfigured';
  const [syncBanner, setSyncBanner] = useState<SyncBanner | null>(null);
  const prevSyncPhase = useRef(phase);

  useEffect(() => {
    const previous = prevSyncPhase.current;
    prevSyncPhase.current = phase;
    if (isAndroid || !sync.settings?.enabled) return;
    if (previous === 'running' && phase !== 'running') {
      if (phase === 'success') {
        if (preferences.syncNotify) {
          setSyncBanner({ kind: 'success', message: sync.status?.message || '云同步已完成' });
        }
      } else if (phase === 'error' || phase === 'preview') {
        if (preferences.syncNotify) {
          setSyncBanner({
            kind: phase,
            message:
              phase === 'preview'
                ? '云同步有待确认的变更，请在云同步设置中处理。'
                : sync.status?.message || '云同步失败，请在云同步设置中查看。',
          });
        }
      }
    }
  }, [phase, preferences.syncNotify, sync.settings?.enabled, sync.status?.message]);

  useEffect(() => {
    if (!syncBanner || syncBanner.kind !== 'success') return;
    const timer = setTimeout(() => setSyncBanner(null), 4000);
    return () => clearTimeout(timer);
  }, [syncBanner]);

  useEffect(() => {
    if (!preferences.syncNotify) setSyncBanner(null);
  }, [preferences.syncNotify]);

  async function readPreferences() {
    try {
      const prefs = await readSettings();
      setPreferences(prefs);
      setSettingsError('');
      setSettingsReady(true);

      if (!appliedInitialCategory.current) {
        appliedInitialCategory.current = true;
        if (!userNavigated.current) {
          const initialCategory: Category =
            prefs.defaultCategory === 'last' ? readStoredCategory() : prefs.defaultCategory;
          if (initialCategory in categories) {
            setCategory(initialCategory);
            setPage(initialCategory);
            searchDraft.current = { category: initialCategory, keyword: '' };
          }
        }
        if (!isAndroid && !sidebarUserToggled.current && !prefs.rememberSidebar) {
          clearStoredSidebarCollapsed();
          setSidebarOverride(undefined);
        }
      }
    } catch (reason) {
      setSettingsError(`读取设置失败：${reason}`);
    }
  }

  useEffect(() => {
    void readPreferences();
  }, []);

  useEffect(() => {
    applyTheme(preferences.theme);
  }, [preferences.theme]);

  useEffect(() => {
    if (isAndroid || !settingsReady) return;
    if (!preferences.rememberSidebar) {
      clearStoredSidebarCollapsed();
    } else if (sidebarOverride !== undefined) {
      writeStoredSidebarCollapsed(sidebarOverride);
    }
  }, [preferences.rememberSidebar, sidebarOverride, settingsReady]);

  function toggleSidebar() {
    sidebarUserToggled.current = true;
    const next = !collapsed;
    setSidebarOverride(next);
    if (preferences.rememberSidebar) writeStoredSidebarCollapsed(next);
  }

  async function changeLayout(layout: Layout) {
    setSavingLayout(true);
    setLayoutError('');
    try {
      const saved = await saveSettings({ layout });
      setPreferences(current => ({ ...current, layout: saved.layout }));
    } catch (reason) {
      setLayoutError(`布局保存失败：${reason}`);
    } finally {
      setSavingLayout(false);
    }
  }

  const openSettings = useCallback(
    (target?: SettingsSection) => {
      if (navLocked) return;
      userNavigated.current = true;
      if (page in categories && !inSettings) scrollPositions.current[page] = workspace.current!.scrollTop;
      setFindOpen(false);
      if (target !== undefined) {
        setSection(target);
        setInSettings(true);
        return;
      }
      if (inSettings) {
        setSection(null);
        setSettingsResetSignal(count => count + 1);
        return;
      }
      setSection(null);
      setInSettings(true);
    },
    [inSettings, navLocked, page]
  );

  const navigate = useCallback(
    (next: Page, keyword = '') => {
      if (navLocked) return;
      userNavigated.current = true;
      setFindOpen(false);
      if (isAndroid && !inSettings && page === next) {
        workspace.current!.scrollTop = 0;
        return;
      }
      if (page in categories && !inSettings) scrollPositions.current[page] = workspace.current!.scrollTop;
      setInSettings(false);
      if (next in categories) {
        const nextCategory = next as Category;
        setCategory(nextCategory);
        writeStoredCategory(nextCategory);
      }
      if (next === 'search') {
        setSearchTerm(keyword);
        searchDraft.current = { category: next in categories ? (next as Category) : category, keyword };
      }
      setPage(next);
    },
    [category, inSettings, navLocked, page]
  );

  useLayoutEffect(() => {
    workspace.current!.scrollTop = scrollPositions.current[page] ?? 0;
  }, [page, view]);

  const updateView = useCallback(
    (next: ShelfView) => {
      if (next.filter !== view.filter) beforeFind.current[category] = 0;
      else if (!view.keyword && next.keyword) beforeFind.current[category] = workspace.current!.scrollTop;
      scrollPositions.current[category] = view.keyword && !next.keyword ? beforeFind.current[category] : 0;
      setViews(current => ({ ...current, [category]: next }));
    },
    [category, view]
  );

  const searchElsewhere = useCallback((keyword: string) => navigate('search', keyword), [navigate]);

  const back = useCallback(() => {
    if (navLocked) return;
    setInSettings(false);
    setSection(null);
    settingsTrigger.current?.focus({ preventScroll: true });
  }, [navLocked]);

  const close = () => setOverlay(null);
  const openWork = useCallback<OpenWork>((workId, pass, action) => setOverlay({ workId, pass, action }), []);
  const handleSearchDraftChange = useCallback((draft: { category: Category; keyword: string }) => {
    searchDraft.current = draft;
  }, []);

  const shelf = page in categories;
  const emptyShelf = !loading && !error && !rows.some(row => row.category === category);
  const shelfFindActive = isAndroid && shelf && !emptyShelf && (findOpen || Boolean(view.keyword));

  const openFind = useCallback(() => {
    setFindOpen(true);
  }, []);

  const closeFind = useCallback(
    (clearFilter = false) => {
      restoreFindFocus.current = true;
      setFindOpen(false);
      if (clearFilter) updateView({ filter: 'all', keyword: '' });
      else if (view.keyword) updateView({ filter: view.filter, keyword: '' });
    },
    [updateView, view.filter, view.keyword]
  );

  useLayoutEffect(() => {
    if (findOpen && shelfFindActive) {
      androidFindInput.current?.focus({ preventScroll: true });
      androidFindInput.current?.select();
    } else if (!shelfFindActive && restoreFindFocus.current) {
      restoreFindFocus.current = false;
      findTrigger.current?.focus({ preventScroll: true });
    }
  }, [findOpen, shelfFindActive]);

  useEffect(() => {
    if (!isAndroid || !shelf || emptyShelf || inSettings) return;
    function onKeyDown(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'f' || event.isComposing || event.altKey || event.shiftKey) return;
      if (document.querySelector('dialog[open]')) return;
      event.preventDefault();
      openFind();
    }
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [shelf, emptyShelf, inSettings, openFind]);

  useEffect(() => {
    if (!isAndroid) return;
    function onBack(event: Event) {
      if (event.defaultPrevented) return;
      const dialogs = document.querySelectorAll('dialog[open]');
      const top = dialogs[dialogs.length - 1];
      if (top) top.dispatchEvent(new Event('cancel', { cancelable: true }));
      else if (inSettings) {
        if (operation) {
          event.preventDefault();
          return;
        }
        if (section !== null) setSection(null);
        else back();
      } else if (sourceBack.current) sourceBack.current.click();
      else if (shelfFindActive) closeFind();
      else if (!shelf) navigate(category);
      else return;
      event.preventDefault();
    }
    window.addEventListener('afterglow-back', onBack);
    return () => window.removeEventListener('afterglow-back', onBack);
  }, [inSettings, operation, section, back, shelfFindActive, closeFind, shelf, navigate, category]);

  const search = () => navigate('search');
  const manual = () => setOverlay({ manual: category });
  const manualFromSearch = () =>
    setOverlay({
      manual: searchDraft.current.category,
      initialTitle: searchDraft.current.keyword.trim() || undefined,
    });
  const sources = () => setOverlay('sources');

  const menu: MenuAction[] = [];
  if (inSettings) {
    menu.push({ label: '返回之前页面', run: back, disabled: navLocked });
    if (section !== null && settingsReady) {
      menu.push({ label: '设置首页', run: () => setSection(null), disabled: navLocked, separatorBefore: true });
    }
    let firstSection = section === null;
    for (const name of availableSections) {
      if (name !== section && settingsReady) {
        menu.push({ label: name, run: () => setSection(name), disabled: navLocked, separatorBefore: firstSection });
        firstSection = false;
      }
    }
  } else {
    if (!shelf) menu.push({ label: `返回${categoryTerms[category].collection}`, run: () => navigate(category) });
    if (page !== 'search') menu.push({ label: '搜索并加入', run: search });
    if (shelf) menu.push({ label: '手动收藏', run: manual }, { label: '刷新收藏', run: refresh, disabled: loading });
    if (page === 'search') menu.push({ label: '数据源设置', run: sources, disabled: !settingsReady });
    if (page !== 'statistics') menu.push({ label: '个人统计', run: () => navigate('statistics'), separatorBefore: true });
    menu.push({ label: '设置', run: () => openSettings(), disabled: savingLayout, separatorBefore: page === 'statistics' });
  }

  const emptyCollectActions = (
    <div className="collect-actions">
      <Button onClick={search}>
        <Icon name="search" />
        搜索并加入
      </Button>
      <Button variant="outline" aria-label="手动收藏" onClick={manual}>
        <Icon name="plus" />
        <span>手动收藏</span>
      </Button>
    </div>
  );

  const headerCollectActions = (
    <div className="collect-actions">
      {!isAndroid && (
        <Button variant="ghost" size="sm" onClick={search}>
          <Icon name="search" size={15} />
          搜索并加入
        </Button>
      )}
      <Button variant="ghost" size="sm" aria-label="手动收藏" onClick={manual}>
        <Icon name="plus" size={isAndroid ? undefined : 15} strokeWidth={isAndroid ? 2.1 : undefined} />
        <span>手动收藏</span>
      </Button>
    </div>
  );

  const categoryKeys = Object.keys(categories) as Category[];

  function sidebarItem(key: Page | 'settings', title: string) {
    const isSettingsItem = key === 'settings';
    return (
      <Tooltip.Root key={key}>
        <Tooltip.Trigger asChild>
          <button
            type="button"
            ref={isSettingsItem ? settingsTrigger : undefined}
            className={isSettingsItem ? 'settings-trigger' : undefined}
            aria-label={title}
            aria-current={(isSettingsItem ? inSettings : !inSettings && page === key) ? 'page' : undefined}
            disabled={navLocked || (isSettingsItem && savingLayout)}
            onClick={() => (isSettingsItem ? openSettings() : navigate(key))}
          >
            <Icon name={key} />
            {!collapsed && <span>{title}</span>}
          </button>
        </Tooltip.Trigger>
        {collapsed && (
          <Tooltip.Portal>
            <Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6} collisionPadding={4}>
              {title}
            </Tooltip.Content>
          </Tooltip.Portal>
        )}
      </Tooltip.Root>
    );
  }

  return (
    <DesktopMenu actions={menu}>
      <div className={isAndroid ? 'android-shell' : `desktop-shell${collapsed ? ' sidebar-collapsed' : ''}`}>
        {isAndroid ? (
          <nav className="app-nav" aria-label="主导航">
            <button type="button" disabled={navLocked} aria-current={!inSettings && shelf ? 'page' : undefined} onClick={() => navigate(category)}>
              <Icon name="book" />
              收藏
            </button>
            <button type="button" disabled={navLocked} aria-current={!inSettings && page === 'search' ? 'page' : undefined} onClick={() => navigate('search')}>
              <Icon name="search" />
              搜索
            </button>
            <button type="button" disabled={navLocked} aria-current={!inSettings && page === 'statistics' ? 'page' : undefined} onClick={() => navigate('statistics')}>
              <Icon name="statistics" />
              个人统计
            </button>
            <button type="button" ref={settingsTrigger} aria-current={inSettings ? 'page' : undefined} disabled={savingLayout || navLocked} onClick={() => openSettings()}>
              <Icon name="settings" />
              设置
            </button>
          </nav>
        ) : (
          <>
            <TitleBar collapsed={collapsed} toggle={toggleSidebar} />
            <Tooltip.Provider delayDuration={500} skipDelayDuration={0}>
              <aside id="app-sidebar">
                <nav aria-label="主导航">
                  {!collapsed && <span className="nav-label">我的收藏</span>}
                  {categoryKeys.map(key => sidebarItem(key, pages[key]))}
                  <hr />
                  {sidebarItem('search', pages.search)}
                  {sidebarItem('statistics', pages.statistics)}
                </nav>
                <div className="sidebar-footer">
                  {updateTitle && (
                    <Tooltip.Root>
                      <Tooltip.Trigger asChild>
                        <button
                          type="button"
                          ref={updateTrigger}
                          className="update-trigger"
                          disabled={navLocked}
                          aria-label={updateTitle}
                          aria-haspopup="dialog"
                          onClick={() => setShowUpdate(true)}
                        >
                          <span className="update-badge" aria-hidden="true">
                            <Icon name="arrow-up" size={12} strokeWidth={2.2} />
                          </span>
                          {!collapsed && <span>{updateTitle}</span>}
                        </button>
                      </Tooltip.Trigger>
                      {collapsed && (
                        <Tooltip.Portal>
                          <Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6}>
                            {updateTitle}
                          </Tooltip.Content>
                        </Tooltip.Portal>
                      )}
                    </Tooltip.Root>
                  )}
                  {sidebarItem('settings', '设置')}
                  {sync.settings?.enabled && (
                    <Tooltip.Root>
                      <Tooltip.Trigger asChild>
                        <button
                          type="button"
                          className="sync-trigger"
                          disabled={navLocked}
                          aria-label={`云同步设置：${phases[phase]}`}
                          onClick={() => openSettings('云同步设置')}
                        >
                          {phase === 'error' || phase === 'preview' ? (
                            <Icon name="alert-circle" size={15} className="text-destructive" />
                          ) : phase === 'running' ? (
                            <Icon name="refresh" size={15} className="sync-spin" />
                          ) : (
                            <span aria-hidden="true" className="sync-dot" data-phase={phase} />
                          )}
                        </button>
                      </Tooltip.Trigger>
                      <Tooltip.Portal>
                        <Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6}>
                          云同步设置：{phases[phase]}
                        </Tooltip.Content>
                      </Tooltip.Portal>
                    </Tooltip.Root>
                  )}
                </div>
              </aside>
            </Tooltip.Provider>
          </>
        )}

        <main key={page} ref={workspace} hidden={inSettings} className="workspace">
          {page === 'search' ? (
            <PageHeader
              title={pages.search}
              trailing={
                isAndroid ? (
                  <>
                    <button
                      type="button"
                      className="shelf-icon-btn"
                      aria-label="数据源设置"
                      aria-haspopup="dialog"
                      disabled={!settingsReady}
                      onClick={sources}
                    >
                      <Icon name="settings" size={18} strokeWidth={1.8} />
                    </button>
                    <button
                      type="button"
                      className="shelf-icon-btn search-header-manual"
                      aria-label="手动收藏"
                      onClick={manualFromSearch}
                    >
                      <Icon name="plus" size={19} strokeWidth={2.1} />
                    </button>
                  </>
                ) : (
                  <Button
                    variant="ghost"
                    size="sm"
                    className="header-ghost-btn"
                    aria-haspopup="dialog"
                    disabled={!settingsReady}
                    onClick={sources}
                  >
                    <Icon name="settings" size={15} />
                    数据源设置
                  </Button>
                )
              }
            />
          ) : page === 'statistics' ? (
            <PageHeader title={pages.statistics} />
          ) : (
            <header className={shelfFindActive ? 'page-header shelf-searching' : 'page-header'}>
              <h1 className={isAndroid && shelf ? 'sr-only' : undefined}>{pages[page]}</h1>
              {shelfFindActive ? (
                <div className="shelf-search-bar">
                  <div className="shelf-find">
                    <Icon name="search" size={15} strokeWidth={1.8} />
                    <Input
                      ref={androidFindInput}
                      aria-label="筛选本机收藏"
                      aria-keyshortcuts="Control+f Meta+f"
                      enterKeyHint="search"
                      placeholder="筛选标题、版本或感想"
                      value={view.keyword}
                      onChange={event => updateView({ filter: view.filter, keyword: event.target.value })}
                      onKeyDown={event => {
                        if (event.nativeEvent.isComposing) return;
                        if (event.key === 'Escape') {
                          event.preventDefault();
                          closeFind();
                        }
                        if (event.key === 'Enter' && view.keyword.trim()) {
                          event.preventDefault();
                          event.currentTarget.closest('main')?.querySelector<HTMLButtonElement>('.shelf-card')?.click();
                        }
                      }}
                    />
                    {view.keyword && (
                      <button
                        type="button"
                        className="shelf-find-clear"
                        aria-label="清空筛选词"
                        onClick={() => {
                          updateView({ filter: view.filter, keyword: '' });
                          androidFindInput.current?.focus({ preventScroll: true });
                        }}
                      >
                        <Icon name="close" size={13} strokeWidth={2.2} />
                      </button>
                    )}
                  </div>
                  <button type="button" className="shelf-search-cancel" onClick={() => closeFind()}>
                    取消
                  </button>
                </div>
              ) : (
                <>
                  {isAndroid && shelf && (
                    <nav aria-label="收藏类别" className="collection-nav">
                      {categoryKeys.map(key => (
                        <button
                          key={key}
                          type="button"
                          aria-current={category === key ? 'page' : undefined}
                          onClick={() => navigate(key)}
                        >
                          {categories[key]}
                        </button>
                      ))}
                    </nav>
                  )}
                  {shelf && !emptyShelf && (
                    <div className="shelf-actions">
                      {!isAndroid && headerCollectActions}
                      {isAndroid && (
                        <button
                          type="button"
                          ref={findTrigger}
                          className="shelf-icon-btn"
                          aria-label="筛选本机收藏"
                          onClick={openFind}
                        >
                          <Icon name="search" size={18} strokeWidth={1.8} />
                        </button>
                      )}
                      {!inSettings && (
                        <label className="layout-select" title="切换收藏布局">
                          <Icon name={layoutIcons[preferences.layout]} size={isAndroid ? 17 : 16} strokeWidth={1.75} />
                          <span className="layout-name" aria-hidden="true">
                            {layouts[preferences.layout]}
                          </span>
                          <Icon name="chevron-down" size={13} strokeWidth={1.75} className="layout-chevron" />
                          <select
                            aria-label="收藏布局"
                            value={preferences.layout}
                            disabled={!settingsReady || savingLayout}
                            onChange={event => void changeLayout(event.target.value as Layout)}
                          >
                            {Object.entries(layouts).map(([key, label]) => (
                              <option key={key} value={key}>
                                {label}
                              </option>
                            ))}
                          </select>
                        </label>
                      )}
                      {isAndroid && headerCollectActions}
                    </div>
                  )}
                </>
              )}
            </header>
          )}

          {preferences.syncNotify && syncBanner && !inSettings && (
            <div className="sync-banner" data-kind={syncBanner.kind} role={syncBanner.kind === 'error' ? 'alert' : 'status'}>
              <Icon
                name={syncBanner.kind === 'success' ? 'check' : 'alert-circle'}
                size={15}
                className="sync-banner-icon"
              />
              <span className="sync-banner-text">{syncBanner.message}</span>
              {syncBanner.kind !== 'success' && (
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => {
                    setSyncBanner(null);
                    openSettings('云同步设置');
                  }}
                >
                  查看同步
                </Button>
              )}
              <button
                type="button"
                className="sync-banner-close"
                aria-label="关闭同步提醒"
                onClick={() => setSyncBanner(null)}
              >
                <Icon name="close" size={14} />
              </button>
            </div>
          )}

          {error && (
            <p role="alert">
              {error} <Button variant="outline" onClick={refresh}>重试</Button>
            </p>
          )}
          {!error && issues.length > 0 && (
            <div role="alert">
              <p>部分收藏无法读取，以下文件需要检查。</p>
              <ul>
                {issues.map(issue => (
                  <li key={issue}>{issue}</li>
                ))}
              </ul>
              <Button variant="outline" onClick={refresh}>
                重新读取收藏
              </Button>
            </div>
          )}
          {shelf && layoutError && <p role="alert">{layoutError}</p>}
          {shelf && (!error || rows.length > 0) &&
            (loading && !rows.length ? (
              <p role="status">正在读取收藏…</p>
            ) : (
              <Shelf
                rows={rows}
                category={category}
                layout={preferences.layout}
                density={preferences.shelfDensity}
                showVersionHint={preferences.showVersionHint}
                showNotePreview={preferences.showNotePreview}
                sort={preferences.shelfSort}
                openWork={openWork}
                emptyActions={emptyShelf && emptyCollectActions}
                view={view}
                updateView={updateView}
                searchElsewhere={searchElsewhere}
                onClearSearch={isAndroid ? () => closeFind(true) : undefined}
              />
            ))}
          {page === 'search' && settingsError && (
            <p role="alert">
              {settingsError} <Button onClick={readPreferences}>重试</Button>
            </p>
          )}
          {page === 'search' && settingsReady && (
            <Search
              back={sourceBack}
              initialKeyword={searchTerm}
              category={category}
              preferences={preferences}
              rows={rows}
              libraryReady={!loading && !error}
              openCandidate={setOverlay}
              openWork={openWork}
              reloadLibrary={refresh}
              onDraftChange={handleSearchDraftChange}
              manual={(selected, initialTitle) => setOverlay({ manual: selected, initialTitle })}
              collected={async id => {
                setOverlay({ workId: id, joined: true });
                await refresh();
              }}
            />
          )}
          {page === 'statistics' && (
            <Statistics
              timeZone={preferences.timeZone}
              openWork={openWork}
              revision={revision.current}
              weekStart={preferences.weekStart}
              defaultCategory={preferences.statsDefaultCategory}
            />
          )}
        </main>

        {showUpdate && updateTitle && !overlay && !navLocked && (
          <Dialog
            fallbackFocus={updateTrigger}
            title={update.state.status === 'downloaded' ? '安装包已下载完成，是否立即安装？' : updateTitle}
            close={closeUpdate}
          >
            <UpdatePanel update={update} close={closeUpdate} />
          </Dialog>
        )}

        {overlay && typeof overlay === 'object' && 'manual' in overlay && (
          <Dialog title="手动收藏" close={close}>
            <CollectForm
              initial={overlay.manual}
              initialTitle={overlay.initialTitle}
              cancel={close}
              saved={selected => {
                close();
                navigate(selected);
                setViews(current => ({ ...current, [selected]: initialView }));
                scrollPositions.current[selected] = 0;
                workspace.current!.scrollTop = 0;
                void refresh();
              }}
            />
          </Dialog>
        )}

        {overlay === 'sources' && (
          <SearchSourceDialog
            value={preferences}
            saved={next => setPreferences(normalizePreferences(next))}
            close={close}
          />
        )}

        {inSettings && (
          <main className="settings-workspace">
            {settingsError ? (
              <p role="alert">
                {settingsError} <Button onClick={readPreferences}>重试</Button>
                <Button onClick={back}>返回</Button>
              </p>
            ) : settingsReady ? (
              <Settings
                value={preferences}
                onChange={setPreferences}
                back={back}
                refresh={refresh}
                section={section}
                setSection={setSection}
                resetSignal={settingsResetSignal}
                operation={operation}
                setOperation={setOperation}
                sync={sync}
                update={update}
              />
            ) : (
              <p role="status">正在读取设置…</p>
            )}
          </main>
        )}

        {overlay && typeof overlay === 'object' && !('manual' in overlay) && (
          <WorkDialog
            close={close}
            saved={workSaved}
            timeZone={preferences.timeZone}
            defaultProgressMode={preferences.defaultProgressMode}
            workId={'workId' in overlay ? overlay.workId : undefined}
            joined={'joined' in overlay && overlay.joined}
            pass={'pass' in overlay ? overlay.pass : undefined}
            action={'action' in overlay ? overlay.action : undefined}
            candidate={'content' in overlay ? overlay : undefined}
          />
        )}
      </div>
    </DesktopMenu>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
