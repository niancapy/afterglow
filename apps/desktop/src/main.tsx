import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { Tooltip } from 'radix-ui';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { categories, CollectForm, type Category } from './collect';
import { Button } from './components/ui/button';
import { Dialog } from './dialog';
import { WorkDialog, type Row, type CandidatePanel, type CompletedPass } from './work-dialog';
import { Search } from './search';
import { SearchSourceDialog } from './source-settings';
import { Statistics } from './statistics';
import { Shelf, type ShelfView } from './shelf';
import { TitleBar } from './title-bar';
import { Settings, defaultPreferences, layouts, type Layout, type Preferences, type SettingsOperation, type SettingsSection } from './settings';
import {useSync, phases} from './sync-settings';
import { isAndroid } from './platform';
import './style.css';

const pages = {...categories, search: '搜索', statistics: '个人统计'};
const initialView = {filter:'all', keyword:''};
const narrowWindow = matchMedia('(max-width:650px)');
function watchWidth(notify: () => void) {
  narrowWindow.addEventListener('change', notify);
  return () => narrowWindow.removeEventListener('change', notify);
}
type Page = keyof typeof pages;
type Overlay = {manual: Category} | 'sources' | {workId: number; joined?: boolean; pass?: CompletedPass} | CandidatePanel;
const paths = { book: 'M3 4h7l2 2 2-2h7v15h-7l-2 2-2-2H3z M12 6v15', screen: 'M3 5h18v13H3z M8 21h8', game: 'M7 8h10q3 0 4 8t-6-1H9q-7 7-6 1t4-8z M6 11v4m-2-2h4m7-2h1m2 3h1', search: 'M16 16l5 5 M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0', statistics: 'M3 3v18h18 M7 17v-5m5 5V7m5 10V4', settings: 'M3 7h8m5 0h5M3 17h3m5 0h10 M16 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M11 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0'};
function Icon({name}: {name: keyof typeof paths}) { return <svg aria-hidden="true" viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round"><path d={paths[name]}/></svg>; }

function App() {
  const [page, setPage] = useState<Page>('book');
  const [category, setCategory] = useState<Category>('book');
  const [views, setViews] = useState<Partial<Record<Category, ShelfView>>>({});
  const [searchTerm, setSearchTerm] = useState('');
  const workspace = useRef<HTMLElement>(null);
  const scrollPositions = useRef<Partial<Record<Page, number>>>({});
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
    setInSettings(true);
  }
  const navigate = useCallback((next: Page, keyword = '') => {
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
  }, [page]);
  const updateView = useCallback((view: ShelfView) => {
    setViews(current => ({...current, [category]:view}));
    workspace.current!.scrollTop = 0;
  }, [category]);
  const searchElsewhere = useCallback((keyword: string) => navigate('search', keyword), [navigate]);
  const back = useCallback(() => {
    if (operation) return;
    setInSettings(false);
    setSection('布局设置');
    settingsTrigger.current?.focus({preventScroll:true});
  }, [operation]);
  const close = () => setOverlay(null);
  const openWork = useCallback((workId: number, pass?: CompletedPass) => setOverlay({workId, pass}), []);
  const shelf = page in categories;
  useEffect(() => {
    if (!isAndroid) return;
    function onBack(event: Event) {
      const dialogs = document.querySelectorAll('dialog[open]');
      const top = dialogs[dialogs.length - 1];
      if (top) top.dispatchEvent(new Event('cancel', {cancelable:true}));
      else if (inSettings) back();
      else if (sourceBack.current) sourceBack.current.click();
      else if (!shelf) navigate(category);
      else return;
      event.preventDefault();
    }
    window.addEventListener('afterglow-back', onBack);
    return () => window.removeEventListener('afterglow-back', onBack);
  }, [inSettings, back, shelf, navigate, category]);
  const emptyShelf = !loading && !error && !rows.some(row => row.category === category);
  const collectActions = <div className="collect-actions">
    {(!isAndroid || emptyShelf) && <Button variant={emptyShelf ? 'default' : 'outline'} onClick={() => navigate('search')}><Icon name="search"/>搜索并加入</Button>}
    <Button variant={emptyShelf ? 'outline' : isAndroid ? 'default' : 'ghost'} aria-label="手动收藏" onClick={() => setOverlay({manual:category})}>
      <span aria-hidden="true" className="add-mark"/><span>手动收藏</span>
    </Button>
  </div>;
  const categoryKeys = Object.keys(categories) as Category[];
  function sidebarItem(key: Page | 'settings', title: string) {
    const settings = key === 'settings';
    return <Tooltip.Root key={key}>
      <Tooltip.Trigger asChild><button ref={settings ? settingsTrigger : undefined} className={settings ? 'settings-trigger' : undefined}
        aria-label={title} aria-current={(settings ? inSettings : !inSettings && page === key) ? 'page' : undefined}
        disabled={!!operation || (settings && savingLayout)} onClick={() => settings ? openSettings() : navigate(key)}><Icon name={key}/>{!collapsed && <span>{title}</span>}</button></Tooltip.Trigger>
      {collapsed && <Tooltip.Portal><Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={4} collisionPadding={4}>{title}</Tooltip.Content></Tooltip.Portal>}
    </Tooltip.Root>;
  }
  return <div className={isAndroid ? 'android-shell' : `desktop-shell${collapsed ? ' sidebar-collapsed' : ''}`}>
    {isAndroid ? <nav className="app-nav" aria-label="主导航">
      <button disabled={!!operation} aria-current={!inSettings && shelf ? 'page' : undefined} onClick={() => navigate(category)}><Icon name="book"/>收藏</button>
      <button disabled={!!operation} aria-current={!inSettings && page === 'search' ? 'page' : undefined} onClick={() => navigate('search')}><Icon name="search"/>搜索</button>
      <button disabled={!!operation} aria-current={!inSettings && page === 'statistics' ? 'page' : undefined} onClick={() => navigate('statistics')}><Icon name="statistics"/>个人统计</button>
      <button ref={settingsTrigger} aria-current={inSettings ? 'page' : undefined} disabled={savingLayout || !!operation} onClick={openSettings}><Icon name="settings"/>设置</button>
    </nav> : <>
    <TitleBar collapsed={collapsed} toggle={() => setSidebarOverride(!collapsed)}/>
    <Tooltip.Provider delayDuration={500} skipDelayDuration={0}><aside id="app-sidebar"><nav aria-label="主导航">
      {!collapsed && <span className="nav-label">我的收藏</span>}
      {categoryKeys.map(key => sidebarItem(key,pages[key]))}
      <hr/>
      {sidebarItem('search',pages.search)}{sidebarItem('statistics',pages.statistics)}
    </nav><div className={`mt-auto flex items-center ${collapsed ? 'flex-col' : 'flex-wrap'}`}>{sidebarItem('settings','设置')}{sync.settings?.enabled && <Tooltip.Root>
      <Tooltip.Trigger asChild><button type="button" disabled={!!operation} aria-label={`同步设置：${phases[phase]}`} onClick={() => {setSection('同步设置'); openSettings();}}>
        {phase === 'error' || phase === 'preview' ? <strong aria-hidden="true" className="text-destructive">!</strong> : phase === 'running' ? <span aria-hidden="true">↻</span> : <span aria-hidden="true" className="size-2 rounded-full bg-muted-foreground"/>}
      </button></Tooltip.Trigger><Tooltip.Portal><Tooltip.Content className="sidebar-tooltip" side="top" sideOffset={4}>同步设置：{phases[phase]}</Tooltip.Content></Tooltip.Portal>
    </Tooltip.Root>}</div></aside></Tooltip.Provider>
    </>}
    <main key={page} ref={workspace} hidden={inSettings} className="workspace"><header className="page-header">
      <h1 className={isAndroid && shelf ? 'sr-only' : undefined}>{pages[page]}</h1>
      {isAndroid && shelf && <nav className="collection-nav" aria-label="收藏类别">
        {categoryKeys.map(key => <button key={key} aria-current={page === key ? 'page' : undefined} onClick={() => navigate(key)}>{categories[key]}</button>)}
      </nav>}
      {shelf && !emptyShelf && <div className="shelf-actions">{!isAndroid && collectActions}
        {!inSettings && <label className="layout-select" title="切换收藏布局">
          <span aria-hidden="true" className={preferences.layout.startsWith('grid') ? 'grid-symbol' : 'list-symbol'}/>
          <select aria-label="收藏布局" value={preferences.layout} disabled={!settingsReady || savingLayout}
            onChange={event => void changeLayout(event.target.value as Layout)}>
            {Object.entries(layouts).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
          </select>
        </label>}
        {isAndroid && collectActions}
      </div>}
      {page === 'search' && <Button variant="outline" aria-haspopup="dialog" disabled={!settingsReady} onClick={() => setOverlay('sources')}><Icon name="settings"/>数据源设置</Button>}</header>
      {error && <p role="alert">{error} <Button variant="outline" onClick={refresh}>重试</Button></p>}
      {!error && issues.length > 0 && <div role="alert"><p>部分收藏无法读取，以下文件需要检查。</p><ul>{issues.map(issue => <li key={issue}>{issue}</li>)}</ul><Button variant="outline" onClick={refresh}>重新读取收藏</Button></div>}
      {shelf && layoutError && <p role="alert">{layoutError}</p>}
      {shelf && (!error || rows.length > 0) && (loading && !rows.length ? <p role="status">正在读取收藏…</p> :
        <Shelf rows={rows} category={category} layout={preferences.layout} openWork={openWork} emptyActions={emptyShelf && collectActions}
          view={views[category] ?? initialView} updateView={updateView} searchElsewhere={searchElsewhere}/>)}
      {page === 'search' && settingsError && <p role="alert">{settingsError} <Button onClick={readPreferences}>重试</Button></p>}
      {page === 'search' && settingsReady && <Search back={sourceBack} initialKeyword={searchTerm} category={category} preferences={preferences} rows={rows} libraryReady={!loading && !error} openCandidate={setOverlay} openWork={openWork} reloadLibrary={refresh} manual={selected => setOverlay({manual:selected})} collected={async id => {setOverlay({workId:id, joined:true}); await refresh();}}/>}
      {page === 'statistics' && <Statistics timeZone={preferences.timeZone} openWork={openWork} revision={revision.current}/>}
    </main>
    {overlay && typeof overlay === 'object' && 'manual' in overlay && <Dialog title="手动收藏" close={close}><CollectForm initial={overlay.manual} cancel={close} saved={selected => {
      close(); navigate(selected);
      setViews(current => ({...current, [selected]:initialView}));
      scrollPositions.current[selected] = 0;
      workspace.current!.scrollTop = 0;
      void refresh();
    }}/></Dialog>}
    {overlay === 'sources' && <SearchSourceDialog value={preferences} saved={setPreferences} close={close}/>}
    {inSettings && <main className="settings-workspace">{settingsError ? <p role="alert">{settingsError} <Button onClick={readPreferences}>重试</Button><Button onClick={back}>返回</Button></p>
      : settingsReady ? <Settings value={preferences} onChange={setPreferences} back={back} refresh={refresh} section={section} setSection={setSection}
          operation={operation} setOperation={setOperation} sync={sync}/> : <p role="status">正在读取设置…</p>}</main>}
    {overlay && typeof overlay === 'object' && !('manual' in overlay) && <WorkDialog close={close} saved={workSaved} timeZone={preferences.timeZone} joined={'joined' in overlay && !!overlay.joined} workId={'workId' in overlay ? overlay.workId : undefined} pass={'pass' in overlay ? overlay.pass : undefined} candidate={'content' in overlay ? overlay : undefined}/>}
  </div>;
}
createRoot(document.getElementById('root')!).render(<App/>);
