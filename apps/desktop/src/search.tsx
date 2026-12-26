import { Fragment, useContext, useEffect, useLayoutEffect, useRef, useState, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { categories, categoryTerms, type Category } from './collect';
import { Cover } from './cover';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { Select } from './components/ui/select';
import { Icon } from './components/ui/icon';
import { MenuActions, type MenuAction } from './context-menu';
import type { Preferences } from './settings';
import { useSources, type Source } from './source-settings';
import type { CandidatePanel, CompletedPass, Row } from './work-dialog';
import { EntryLayout, EntryInfo, type EntryData } from './entry-layout';
import { isAndroid } from './platform';
import './search.css';

type Card = EntryData & {source_id: string; source_name: string; external_id: string; source_ref: string; has_cover: boolean};
type Page = {cards: Card[]; next: number | null; skipped: number};
type WorkAction = 'info' | 'note' | 'progress' | 'more';
type Props = {
  category: Category;
  preferences: Preferences;
  rows: Row[];
  libraryReady: boolean;
  openCandidate: (panel: CandidatePanel) => void;
  openWork: (id: number, pass?: CompletedPass, action?: WorkAction) => void;
  collected: (id: number) => Promise<void>;
  reloadLibrary: () => Promise<void>;
  manual: (category: Category, title: string) => void;
};

function Candidate({initial, collected}: {initial: Card; collected: Props['collected']}) {
  const setMenu = useContext(MenuActions);
  const [card, setCard] = useState(initial);
  const [error, setError] = useState('');
  const [saveError, setSaveError] = useState('');
  const [attempt, setAttempt] = useState(0);
  const [pending, setPending] = useState(true);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let active = true;
    setPending(true); setError('');
    invoke<Card>('get_source_detail', {sourceRef: initial.source_ref}).then(detail => {
      if (active) setCard(detail);
    }).catch(reason => {if (active) setError(String(reason));}).finally(() => {if (active) setPending(false);});
    return () => {active = false;};
  }, [initial.source_ref, attempt]);
  async function save(status: string) {
    if (busy) return;
    setBusy(true); setSaveError('');
    try { await collected(await invoke<number>('collect_source', {sourceRef: initial.source_ref, status})); }
    catch (reason) { setSaveError(String(reason)); setBusy(false); }
  }
  const {collection, states} = categoryTerms[card.category];
  const disabled = busy || pending || error.includes('身份') || (card.source_id === 'steam' && !!error);
  const choices = ['wanted', 'active', 'completed'].map((status, index) => ({
    label: states[index], disabled, run: () => void save(status),
  }));
  const footer = <>
    <div className="candidate-join" role="group" aria-labelledby="collect-destination">
      <h3 id="collect-destination">加入{collection}</h3>
      <div>{choices.map(choice =>
        <Button key={choice.label} disabled={choice.disabled} variant="outline" onClick={choice.run}>{choice.label}</Button>
      )}</div>
    </div>
    {saveError && <p role="alert">{saveError}</p>}
    {busy && <p role="status">正在保存到本机…</p>}
  </>;
  return <div className="contents" onContextMenuCapture={() => {if (!busy) setMenu(choices);}}>
    <EntryLayout entry={card} busy={busy} asset={card.has_cover ? {sourceRef:card.source_ref} : null}
      heading={<h3>作品资料</h3>} footer={footer}>
      {pending && <p role="status">正在读取详情…</p>}
      {error && <div role="alert">{error} <Button variant="outline" onClick={() => setAttempt(value => value + 1)}>重试详情</Button></div>}
      <EntryInfo entry={card}/>
    </EntryLayout>
  </div>;
}

export function Search({category: initial, initialKeyword, preferences, manual, back, ...actions}: Props & {initialKeyword: string; back: RefObject<HTMLButtonElement | null>}) {
  const [category, setCategory] = useState(initial);
  const [keyword, setKeyword] = useState(initialKeyword);
  const [submitted, setSubmitted] = useState('');
  const [batch, setBatch] = useState(0);
  const [sourceId, setSourceId] = useState<string | null>(null);
  const [singleSourceQuery, setSingleSourceQuery] = useState(false);
  const searchInput = useRef<HTMLInputElement>(null);
  const [pending, setPending] = useState(0);
  const {sources,notice} = useSources();
  const available = sources?.filter(source => source.categories.includes(category) && preferences.sourceEnabled?.[source.id] !== false);
  const enabled = available?.filter(source => !preferences.disabledSources?.[category]?.includes(source.id));
  const focused = enabled?.find(source => source.id === sourceId);
  useEffect(() => {
    if (sourceId && !focused) setSourceId(null);
  }, [sourceId,focused]);
  const canSearch = (pending === 0 || keyword.trim() !== submitted) && !!enabled?.length && !!keyword.trim();
  const searchLabel = focused ? `搜索 ${focused.name}` : '搜索作品';
  function enterSource(id:string) {
    setSourceId(id);
    requestAnimationFrame(() => back.current?.focus());
  }
  function leaveSource() {
    setSourceId(null);
    setSingleSourceQuery(false);
    requestAnimationFrame(() => (document.getElementById(`view-source-${sourceId}`) ?? searchInput.current)?.focus());
  }
  return <section className="source-search">
    <form role="search" className="search-bar" onSubmit={event => {
      event.preventDefault();
      if (!canSearch) return;
      if (isAndroid) searchInput.current?.blur();
      setSubmitted(keyword.trim());
      setSingleSourceQuery(!!focused);
      setBatch(count => count + 1);
    }}>
      <Select aria-label="搜索类别" wrapperClassName="w-auto" value={category} onChange={event => {
        setBatch(0);
        setSourceId(null);
        setCategory(event.target.value as Category);
      }}>
        {Object.entries(categories).map(([value,label]) => <option key={value} value={value}>{label}</option>)}
      </Select>
      <div className="search-query">
        <Input ref={searchInput} aria-label="作品关键词" placeholder="输入作品名称" enterKeyHint="search"
          autoFocus={!isAndroid} maxLength={200} required value={keyword} onChange={event => setKeyword(event.target.value)}/>
        {keyword && <Button type="button" size="icon-sm" variant="ghost" aria-label="清空关键词"
          onClick={() => {setKeyword(''); searchInput.current?.focus();}}><Icon name="close"/></Button>}
      </div>
      <Button disabled={!canSearch} aria-label={searchLabel}><Icon name="search"/><span>{searchLabel}</span></Button>
    </form>
    <div className="search-options">
      {focused && <Button ref={back} variant="ghost" size="sm" onClick={leaveSource}>
        <Icon name="chevron-left"/>返回全部来源
      </Button>}
      {!batch && enabled && enabled.length > 0 && <details key={category}>
        <summary>已启用 {enabled.length} 个{categories[category]}数据源<Icon name="chevron-down" size={14}/></summary>
        {enabled.map(source => source.name).join('、')}
      </details>}
      {notice}
      {enabled?.length === 0 && <span>{categories[category]}未启用搜索源，请在「{available?.length ? '数据源设置' : '设置 → 数据源管理'}」中启用来源。</span>}
      <div className="search-actions">
        {enabled?.some(source => source.discover) && !focused && <Button size="sm" variant="secondary"
          disabled={pending > 0 && !submitted} onClick={() => {
            setKeyword(''); setSubmitted(''); setSingleSourceQuery(false); setBatch(count => count + 1);
          }}><Icon name="game"/>发现游戏</Button>}
        <Button size="sm" variant="ghost" onClick={() => manual(category, keyword.trim())}><Icon name="plus"/>手动收藏</Button>
      </div>
    </div>
    {batch > 0 && enabled?.filter(source => (submitted || source.discover) && (!singleSourceQuery || !focused || source.id === focused.id)).map(source =>
      <SourceResults key={`${batch}:${source.id}`} source={source} category={category} keyword={submitted} setPending={setPending}
        visible={!focused || focused.id === source.id} expanded={focused?.id === source.id} enterSource={enterSource} {...actions}/>)}
  </section>;
}

function SavedRefreshableResult({card,workId,reloadLibrary,disabled,children}: {card:Card; workId:number; reloadLibrary:Props['reloadLibrary']; disabled:boolean; children:ReactNode}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [revision, setRevision] = useState(0);
  const command = card.source_id === 'qidian' ? 'refresh_qidian' : 'refresh_weread';
  async function refresh() {
    setBusy(true); setError('');
    try {
      await invoke(command, {sourceRef:card.source_ref,workId});
      await reloadLibrary();
      setRevision(value => value + 1);
    } catch (reason) {setError(String(reason));}
    finally {setBusy(false);}
  }
  return <div className="search-saved-result"><Fragment key={revision}>{children}</Fragment>
    <Button variant="link" size="sm" aria-label={`刷新资料：${card.title}`} disabled={disabled || busy} onClick={refresh}>{busy ? '刷新中…' : '刷新资料'}</Button>
    {error ? <p role="alert">{error}</p> : !busy && revision > 0 && <p role="status">资料已刷新</p>}
  </div>;
}

function SourceResults({category,source,keyword,rows,libraryReady,openCandidate,openWork,collected,reloadLibrary,setPending,visible,expanded,enterSource}: Omit<Props,'preferences'|'manual'> & {
  source:Source; keyword:string; setPending:Dispatch<SetStateAction<number>>; visible:boolean; expanded:boolean; enterSource:(id:string)=>void;
}) {
  const setMenu = useContext(MenuActions);
  const grid = useRef<HTMLDivElement>(null);
  const [columns, setColumns] = useState(1);
  const [request, setRequest] = useState<{offset:number} | null>({offset:0});
  const [{cards,next,skipped,error}, setResults] = useState<Page & {error:string}>({cards:[],next:null,skipped:0,error:''});
  useLayoutEffect(() => {
    const element = grid.current;
    if (!element) return;
    const measure = () => setColumns(getComputedStyle(element).gridTemplateColumns.split(' ').length);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [visible]);
  useEffect(() => {
    if (!visible || !request) return;
    setPending(count => count + 1);
    return () => setPending(count => count - 1);
  }, [visible,request,setPending]);
  useEffect(() => {
    if (!request) return;
    let active = true;
    const {offset} = request;
    invoke<Page>('search_page', {sourceId:source.id,category,keyword,offset}).then(page => {
      if (!active) return;
      setResults(previous => {
        const known = new Set(previous.cards.map(card => card.source_ref));
        const fresh = page.cards.filter(card => {
          if (known.has(card.source_ref)) return false;
          known.add(card.source_ref);
          return true;
        });
        const repeated = (offset > 0 && page.cards.length > 0 && !fresh.length) || (page.next !== null && page.next <= offset);
        return {cards:[...previous.cards,...fresh],skipped:previous.skipped + page.skipped,next:repeated ? null : page.next,
          error:repeated ? '来源重复返回同一页，已停止翻页。' : ''};
      });
    }).catch(reason => {
      if (active) setResults(previous => ({...previous,next:offset,error:String(reason)}));
    }).finally(() => {if (active) setRequest(null);});
    return () => {active = false;};
  }, [source.id,category,keyword,request]);
  function select(card: Card, id?: number) {
    if (id !== undefined) openWork(id);
    else openCandidate({title:card.title,content:<Candidate initial={card} collected={collected}/>});
  }
  if (!visible) return null;
  const saved = new Map(rows.filter(row => row.category === category && row.source_id === source.id).map(row => [row.external_id,row]));
  function resultMenu(card: Card, row?: Row) {
    if (!libraryReady) return;
    const items: MenuAction[] = [];
    if (row) {
      const open = (action?: WorkAction) => openWork(row.work_id, undefined, action);
      items.push({label:'我的记录', run:() => open()}, {label:'作品资料', run:() => open('info')});
      if (row.active) items.push({label:row.unit && row.mode !== 'off' ? '记录进度' : '进度设置', run:() => open('progress')});
      items.push({label:'写感想', run:() => open('note')}, {label:'记录设置', run:() => open('more')});
    } else {
      items.push({label:'查看资料并收藏', run:() => select(card)});
    }
    if (!expanded) items.push({label:'查看此来源', separatorBefore:true, run:() => enterSource(source.id)});
    setMenu(items);
  }
  return <section aria-label={`${source.name} 搜索结果`} className="search-results">
    <header>
      <h2>{source.name}</h2>
      {cards.length > 0 && <span className="tnum">已载入 {cards.length} 项</span>}
      {!expanded && <Button id={`view-source-${source.id}`} variant="link" size="sm"
        aria-label={`查看 ${source.name} 全部结果`} onClick={() => enterSource(source.id)}>
        查看此来源<Icon name="chevron-right"/>
      </Button>}
    </header>
    <div className="search-grid" ref={grid}>
      {request && !cards.length && Array.from({length:columns}, (_, index) =>
        <span key={index} className="search-placeholder" aria-hidden="true"/>
      )}
      {(expanded ? cards : cards.slice(0,columns)).map(card => {
        const row = saved.get(card.external_id);
        const localCover = row?.cover_key ? {workId:row.work_id} : null;
        const asset = !row && libraryReady && card.has_cover ? {sourceRef:card.source_ref} : localCover;
        const result = <button type="button" className="shelf-card" key={card.source_ref} disabled={!libraryReady}
          onClick={() => select(card,row?.work_id)} onContextMenu={() => resultMenu(card,row)}>
          <Cover lazy={isAndroid} entry={row ?? card} asset={asset}/>
          <span className="search-caption">
            <strong>{card.title}</strong>
            {card.version_hint && <span>{card.version_hint}</span>}
            {row && <span className="search-collected"><Icon name="check" size={14}/>已收藏</span>}
          </span>
        </button>;
        return (source.id === 'weread' || source.id === 'qidian') && row
          ? <SavedRefreshableResult key={card.source_ref} card={card} workId={row.work_id} reloadLibrary={reloadLibrary} disabled={!libraryReady}>{result}</SavedRefreshableResult>
          : result;
      })}
    </div>
    {skipped > 0 && <p className="tnum">已跳过 {skipped} 条无效结果。</p>}
    {request && <p role="status">正在搜索…</p>}
    {!request && error && <div role="alert" className="search-error">
      <span>{error}</span>
      {next !== null && <Button variant="outline" size="sm" onClick={() => setRequest({offset:next})}><Icon name="refresh"/>重试 {source.name}</Button>}
    </div>}
    {!error && !request && !cards.length && <p role="status">{next === null ? '没有找到作品，可以换个关键词或手动收藏。' : '本页没有可展示的作品。'}</p>}
    {expanded && !error && next !== null && <Button variant="secondary" className="search-more" aria-disabled={!!request}
      onClick={() => {if (!request) setRequest({offset:next});}}>获取更多</Button>}
  </section>;
}
