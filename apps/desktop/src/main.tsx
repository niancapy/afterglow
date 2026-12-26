import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Tooltip } from 'radix-ui';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { categories, categoryTerms, CollectForm, type Category } from './collect';
import { Button } from './components/ui/button';
import { Icon, type IconName } from './components/ui/icon';
import { DesktopMenu, type MenuAction } from './context-menu';
import { Dialog } from './dialog';
import { Input } from './components/ui/input';
import { WorkDialog, type Row, type CandidatePanel, type OpenWork, type WorkTarget } from './work-dialog';
import { Search } from './search';
import { SearchSourceDialog } from './source-settings';
import { Statistics } from './statistics';
import { Shelf, type ShelfView } from './shelf';
import { TitleBar } from './title-bar';
import { Settings, UpdatePanel, defaultPreferences, layouts, sections, type Layout, type Preferences, type SettingsOperation, type SettingsSection } from './settings';
import {useSync, phases} from './sync-settings';
import {useAppUpdate} from './update';
import { isAndroid } from './platform';
import './style.css';

const pages = {...categories, search: '搜索', statistics: '个人统计'};
const layoutIcons: Record<Layout, IconName> = {
  grid4: 'layout-grid-lg',
  grid5: 'layout-grid-sm',
  detail: 'layout-detail',
  compact: 'layout-compact',
};
const updateLabels = {
  available: '发现新版本', downloading: '正在下载', downloaded: '等待安装', installing: '正在安装',
  'download-error': '下载失败', 'install-error': '安装失败',
};
const initialView = {filter:'all', keyword:''};
const narrowWindow = matchMedia('(max-width:650px)');
function watchWidth(notify: () => void) {
  narrowWindow.addEventListener('change', notify);
  return () => narrowWindow.removeEventListener('change', notify);
}
type Page = keyof typeof pages;
type Overlay = {manual: Category; initialTitle?: string} | 'sources' | WorkTarget | CandidatePanel;
function App() {
  const update = useAppUpdate();
  const [showUpdate, setShowUpdate] = useState(false);
  const updateTrigger = useRef<HTMLButtonElement>(null);
  const releaseState = 'release' in update.state ? update.state : null;
  const updateTitle = releaseState && `${updateLabels[releaseState.status]} v${releaseState.release.version}`;
  const closeUpdate = () => setShowUpdate(false);
  useEffect(() => {
    if (update.state.status !== 'downloaded') return;
    if (document.activeElement === document.body) updateTrigger.current?.focus({preventScroll:true});
    setShowUpdate(true);
  }, [update.state.status]);
  const [page, setPage] = useState<Page>('book');
  const [category, setCategory] = useState<Category>('book');
  const [views, setViews] = useState<Partial<Record<Category, ShelfView>>>({});
  const [searchTerm, setSearchTerm] = useState('');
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
  const [section,setSection] = useState<SettingsSection>('布局设置');
  const [sidebarOverride, setSidebarOverride] = useState<boolean>();
  const narrow = useSyncExternalStore(watchWidth, () => narrowWindow.matches);
  const collapsed = sidebarOverride ?? (inSettings || narrow);
  const settingsTrigger = useRef<HTMLButtonElement>(null);
  const sourceBack = useRef<HTMLButtonElement>(null);
  const [preferences, setPreferences] = useState(defaultPreferences);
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
    setRows(current => current.map(row => row.work_id === work.work_id ? work : row));
  }
  async function refresh() {
    const turn = ++revision.current;
    setLoading(true);
    try {
      const result = await invoke<{rows:Row[]; issues:string[]}>('list_library');
      if (turn === revision.current) {setRows(result.rows); setIssues(result.issues); setError('');}
    }
    catch (reason) { if (turn === revision.current) setError(`读取收藏失败：${reason}`); }
    finally { if (turn === revision.current) setLoading(false); }
  }
  useEffect(() => {void refresh();}, []);
  const sync = useSync(refresh);
  const phase = sync.busy ? 'running' : sync.status?.phase ?? 'unconfigured';
  async function readPreferences() {
    try { setPreferences(await invoke<Preferences>('read_settings')); setSettingsError(''); setSettingsReady(true); }
    catch (reason) { setSettingsError(`读取设置失败：${reason}`); }
  }
  useEffect(() => {void readPreferences();}, []);
  async function changeLayout(layout: Layout) {
    setSavingLayout(true);
    setLayoutError('');
    try {
      const saved = await invoke<Preferences>('save_settings', {value:{layout}});
      setPreferences(current => ({...current, layout:saved.layout}));
    } catch (reason) {
      setLayoutError(`布局保存失败：${reason}`);
    } finally { setSavingLayout(false); }
  }
  function openSettings() {
    if (page in categories && !inSettings) scrollPositions.current[page] = workspace.current!.scrollTop;
    setFindOpen(false);
    setInSettings(true);
  }
  const navigate = useCallback((next: Page, keyword = '') => {
    setFindOpen(false);
    if (isAndroid && !inSettings && page === next) {
      workspace.current!.scrollTop = 0;
      return;
    }
    if (page in categories && !inSettings) scrollPositions.current[page] = workspace.current!.scrollTop;
    setInSettings(false);
    if (next in categories) setCategory(next as Category);
    if (next === 'search') setSearchTerm(keyword);
    setPage(next);
  }, [page,inSettings]);
  useLayoutEffect(() => {
    workspace.current!.scrollTop = scrollPositions.current[page] ?? 0;
  }, [page,view]);
  const updateView = useCallback((next: ShelfView) => {
    if (next.filter !== view.filter) beforeFind.current[category] = 0;
    else if (!view.keyword && next.keyword) beforeFind.current[category] = workspace.current!.scrollTop;
    scrollPositions.current[category] = view.keyword && !next.keyword ? beforeFind.current[category] : 0;
    setViews(current => ({...current, [category]:next}));
  }, [category,view]);
  const searchElsewhere = useCallback((keyword: string) => navigate('search', keyword), [navigate]);
  const back = useCallback(() => {
    if (operation) return;
    setInSettings(false);
    setSection('布局设置');
    settingsTrigger.current?.focus({preventScroll:true});
  }, [operation]);
  const close = () => setOverlay(null);
  const openWork = useCallback<OpenWork>((workId, pass, action) => setOverlay({workId, pass, action}), []);
  const shelf = page in categories;
  const emptyShelf = !loading && !error && !rows.some(row => row.category === category);
  const shelfFindActive = isAndroid && shelf && !emptyShelf && (findOpen || Boolean(view.keyword));
  const openFind = useCallback(() => {
    setFindOpen(true);
  }, []);
  const closeFind = useCallback((clearFilter = false) => {
    restoreFindFocus.current = true;
    setFindOpen(false);
    if (clearFilter) updateView({filter:'all', keyword:''});
    else if (view.keyword) updateView({filter:view.filter, keyword:''});
  }, [updateView, view.filter, view.keyword]);
  useLayoutEffect(() => {
    if (findOpen && shelfFindActive) {
      androidFindInput.current?.focus({preventScroll:true});
      androidFindInput.current?.select();
    } else if (!shelfFindActive && restoreFindFocus.current) {
      restoreFindFocus.current = false;
      findTrigger.current?.focus({preventScroll:true});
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
      const dialogs = document.querySelectorAll('dialog[open]');
      const top = dialogs[dialogs.length - 1];
      if (top) top.dispatchEvent(new Event('cancel', {cancelable:true}));
      else if (inSettings) back();
      else if (sourceBack.current) sourceBack.current.click();
      else if (shelfFindActive) closeFind();
      else if (!shelf) navigate(category);
      else return;
      event.preventDefault();
    }
    window.addEventListener('afterglow-back', onBack);
    return () => window.removeEventListener('afterglow-back', onBack);
  }, [inSettings, back, shelfFindActive, closeFind, shelf, navigate, category]);
  const search = () => navigate('search');
  const manual = () => setOverlay({manual:category});
  const sources = () => setOverlay('sources');
  const menu: MenuAction[] = [];
  if (inSettings) {
    menu.push({label:'返回之前页面', run:back, disabled:!!operation});
    let firstSection = true;
    for (const name of sections) {
      if (name !== section && settingsReady) {
        menu.push({label:name, run:() => setSection(name), disabled:!!operation, separatorBefore:firstSection});
        firstSection = false;
      }
    }
  } else {
    if (!shelf) menu.push({label:`返回${categoryTerms[category].collection}`, run:() => navigate(category)});
    if (page !== 'search') menu.push({label:'搜索并加入', run:search});
    if (shelf) menu.push({label:'手动收藏', run:manual}, {label:'刷新收藏', run:refresh, disabled:loading});
    if (page === 'search') menu.push({label:'数据源设置', run:sources, disabled:!settingsReady});
    if (page !== 'statistics') menu.push({label:'个人统计', run:() => navigate('statistics'), separatorBefore:true});
    menu.push({label:'设置', run:openSettings, disabled:savingLayout, separatorBefore:page === 'statistics'});
  }
  const collectActions = <div className="collect-actions">
    {(!isAndroid || emptyShelf) && <Button onClick={search}><Icon name="search"/>搜索并加入</Button>}
    <Button variant={isAndroid && !emptyShelf ? 'ghost' : 'outline'} aria-label="手动收藏" onClick={manual}>
      <Icon name="plus" strokeWidth={isAndroid && !emptyShelf ? 2.1 : undefined}/><span>手动收藏</span>
    </Button>
  </div>;
  const categoryKeys = Object.keys(categories) as Category[];
  function sidebarItem(key: Page | 'settings', title: string) {
    const settings = key === 'settings';
    return <Tooltip.Root key={key}>
      <Tooltip.Trigger asChild><button type="button" ref={settings ? settingsTrigger : undefined} className={settings ? 'settings-trigger' : undefined}
        aria-label={title} aria-current={(settings ? inSettings : !inSettings && page === key) ? 'page' : undefined}
        disabled={!!operation || (settings && savingLayout)} onClick={() => settings ? openSettings() : navigate(key)}><Icon name={key}/>{!collapsed && <span>{title}</span>}</button></Tooltip.Trigger>
      {collapsed && <Tooltip.Portal><Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6} collisionPadding={4}>{title}</Tooltip.Content></Tooltip.Portal>}
    </Tooltip.Root>;
  }
  return <DesktopMenu actions={menu}><div className={isAndroid ? 'android-shell' : `desktop-shell${collapsed ? ' sidebar-collapsed' : ''}`}>
    {isAndroid ? <nav className="app-nav" aria-label="主导航">
      <button type="button" disabled={!!operation} aria-current={!inSettings && shelf ? 'page' : undefined} onClick={() => navigate(category)}><Icon name="book"/>收藏</button>
      <button type="button" disabled={!!operation} aria-current={!inSettings && page === 'search' ? 'page' : undefined} onClick={() => navigate('search')}><Icon name="search"/>搜索</button>
      <button type="button" disabled={!!operation} aria-current={!inSettings && page === 'statistics' ? 'page' : undefined} onClick={() => navigate('statistics')}><Icon name="statistics"/>个人统计</button>
      <button type="button" ref={settingsTrigger} aria-current={inSettings ? 'page' : undefined} disabled={savingLayout || !!operation} onClick={openSettings}><Icon name="settings"/>设置</button>
    </nav> : <>
    <TitleBar collapsed={collapsed} toggle={() => setSidebarOverride(!collapsed)}/>
    <Tooltip.Provider delayDuration={500} skipDelayDuration={0}><aside id="app-sidebar"><nav aria-label="主导航">
      {!collapsed && <span className="nav-label">我的收藏</span>}
      {categoryKeys.map(key => sidebarItem(key,pages[key]))}
      <hr/>
      {sidebarItem('search',pages.search)}{sidebarItem('statistics',pages.statistics)}
    </nav><div className="sidebar-footer">
      {updateTitle && <Tooltip.Root>
        <Tooltip.Trigger asChild><button type="button" ref={updateTrigger} className="update-trigger" disabled={!!operation}
          aria-label={updateTitle} aria-haspopup="dialog" onClick={() => setShowUpdate(true)}>
          <span className="update-badge" aria-hidden="true"><Icon name="arrow-up" size={12} strokeWidth={2.2}/></span>
          {!collapsed && <span>{updateTitle}</span>}
        </button></Tooltip.Trigger>
        {collapsed && <Tooltip.Portal><Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6}>{updateTitle}</Tooltip.Content></Tooltip.Portal>}
      </Tooltip.Root>}
      {sidebarItem('settings','设置')}{sync.settings?.enabled && <Tooltip.Root>
      <Tooltip.Trigger asChild><button type="button" className="sync-trigger" disabled={!!operation} aria-label={`同步设置：${phases[phase]}`} onClick={() => {setSection('同步设置'); openSettings();}}>
        {phase === 'error' || phase === 'preview' ? <Icon name="alert-circle" size={15} className="text-destructive"/>
          : phase === 'running' ? <Icon name="refresh" size={15} className="sync-spin"/>
          : <span aria-hidden="true" className="sync-dot" data-phase={phase}/>}
      </button></Tooltip.Trigger><Tooltip.Portal><Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={6}>同步设置：{phases[phase]}</Tooltip.Content></Tooltip.Portal>
    </Tooltip.Root>}</div></aside></Tooltip.Provider>
    </>}
    <main key={page} ref={workspace} hidden={inSettings} className="workspace"><header className={shelfFindActive ? 'page-header shelf-searching' : 'page-header'}>
      <h1 className={isAndroid && shelf ? 'sr-only' : undefined}>{pages[page]}</h1>
      {shelfFindActive ? <div className="shelf-search-bar">
        <div className="shelf-find">
          <Icon name="search" size={15} strokeWidth={1.8}/>
          <Input
            ref={androidFindInput}
            aria-label="筛选本机收藏"
            aria-keyshortcuts="Control+f Meta+f"
            enterKeyHint="search"
            placeholder="筛选标题、版本或感想"
            value={view.keyword}
            onChange={event => updateView({filter:view.filter, keyword:event.target.value})}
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
          {view.keyword && <button
            type="button"
            className="shelf-find-clear"
            aria-label="清空筛选词"
            onClick={() => {
              updateView({filter:view.filter, keyword:''});
              androidFindInput.current?.focus({preventScroll:true});
            }}
          ><Icon name="close" size={13} strokeWidth={2.2}/></button>}
        </div>
        <button type="button" className="shelf-search-cancel" onClick={() => closeFind()}>取消</button>
      </div> : <>
        {isAndroid && shelf && <nav aria-label="收藏类别" className="collection-nav">
          {categoryKeys.map(key => <button key={key} type="button" aria-current={category === key ? 'page' : undefined} onClick={() => navigate(key)}>{categories[key]}</button>)}
        </nav>}
        {shelf && !emptyShelf && <div className="shelf-actions">{!isAndroid && collectActions}
          {isAndroid && <button type="button" ref={findTrigger} className="shelf-icon-btn" aria-label="筛选本机收藏" onClick={openFind}>
            <Icon name="search" size={18} strokeWidth={1.8}/>
          </button>}
          {!inSettings && <label className="layout-select" title="切换收藏布局">
            <Icon name={layoutIcons[preferences.layout]} size={isAndroid ? 17 : 16} strokeWidth={1.75}/>
            <span className="layout-name" aria-hidden="true">{layouts[preferences.layout]}</span>
            <Icon name="chevron-down" size={13} strokeWidth={1.75} className="layout-chevron"/>
            <select aria-label="收藏布局" value={preferences.layout} disabled={!settingsReady || savingLayout}
              onChange={event => void changeLayout(event.target.value as Layout)}>
              {Object.entries(layouts).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
            </select>
          </label>}
          {isAndroid && collectActions}
        </div>}
      </>}
      {page === 'search' && <Button variant="outline" aria-haspopup="dialog" disabled={!settingsReady} onClick={sources}><Icon name="settings"/>数据源设置</Button>}</header>
      {error && <p role="alert">{error} <Button variant="outline" onClick={refresh}>重试</Button></p>}
      {!error && issues.length > 0 && <div role="alert"><p>部分收藏无法读取，以下文件需要检查。</p><ul>{issues.map(issue => <li key={issue}>{issue}</li>)}</ul><Button variant="outline" onClick={refresh}>重新读取收藏</Button></div>}
      {shelf && layoutError && <p role="alert">{layoutError}</p>}
      {shelf && (!error || rows.length > 0) && (loading && !rows.length ? <p role="status">正在读取收藏…</p> :
        <Shelf rows={rows} category={category} layout={preferences.layout} openWork={openWork} emptyActions={emptyShelf && collectActions}
          view={view} updateView={updateView} searchElsewhere={searchElsewhere} onClearSearch={isAndroid ? () => closeFind(true) : undefined}/>)}
      {page === 'search' && settingsError && <p role="alert">{settingsError} <Button onClick={readPreferences}>重试</Button></p>}
      {page === 'search' && settingsReady && <Search back={sourceBack} initialKeyword={searchTerm} category={category} preferences={preferences} rows={rows} libraryReady={!loading && !error} openCandidate={setOverlay} openWork={openWork} reloadLibrary={refresh} manual={(selected,initialTitle) => setOverlay({manual:selected,initialTitle})} collected={async id => {setOverlay({workId:id, joined:true}); await refresh();}}/>}
      {page === 'statistics' && <Statistics timeZone={preferences.timeZone} openWork={openWork} revision={revision.current}/>}
    </main>
    {showUpdate && updateTitle && !overlay && !operation && <Dialog fallbackFocus={updateTrigger}
      title={update.state.status === 'downloaded' ? '安装包已下载完成，是否立即安装？' : updateTitle} close={closeUpdate}>
      <UpdatePanel update={update} close={closeUpdate}/>
    </Dialog>}
    {overlay && typeof overlay === 'object' && 'manual' in overlay && <Dialog title="手动收藏" close={close}><CollectForm initial={overlay.manual} initialTitle={overlay.initialTitle} cancel={close} saved={selected => {
      close(); navigate(selected);
      setViews(current => ({...current, [selected]:initialView}));
      scrollPositions.current[selected] = 0;
      workspace.current!.scrollTop = 0;
      void refresh();
    }}/></Dialog>}
    {overlay === 'sources' && <SearchSourceDialog value={preferences} saved={setPreferences} close={close}/>}
    {inSettings && <main className="settings-workspace">{settingsError ? <p role="alert">{settingsError} <Button onClick={readPreferences}>重试</Button><Button onClick={back}>返回</Button></p>
      : settingsReady ? <Settings value={preferences} onChange={setPreferences} back={back} refresh={refresh} section={section} setSection={setSection}
          operation={operation} setOperation={setOperation} sync={sync} update={update}/> : <p role="status">正在读取设置…</p>}</main>}
    {overlay && typeof overlay === 'object' && !('manual' in overlay) &&
      <WorkDialog close={close} saved={workSaved} timeZone={preferences.timeZone}
        workId={'workId' in overlay ? overlay.workId : undefined}
        joined={'joined' in overlay && overlay.joined}
        pass={'pass' in overlay ? overlay.pass : undefined}
        action={'action' in overlay ? overlay.action : undefined}
        candidate={'content' in overlay ? overlay : undefined}/>}
  </div></DesktopMenu>;
}
createRoot(document.getElementById('root')!).render(<App/>);
