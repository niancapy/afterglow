import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { categoryTerms } from './collect';
import { Button } from './components/ui/button';
import { GroupedCard } from './components/ui/grouped-card';
import { Icon } from './components/ui/icon';
import { Input } from './components/ui/input';
import { Textarea } from './components/ui/textarea';
import type { MenuAction } from './context-menu';
import { cancelEditor, Dialog, DiscardDialog, revealDialogError } from './dialog';
import { EntryInfo, EntryLayout, type EntryData } from './entry-layout';
import { PositionEditor } from './entry-actions';
import { GameRecord, type GameData } from './game-record';
import { quantity } from './quantity';
import { RoundHistory } from './round-history';
import type { DefaultProgressMode } from './settings-types';

export type CompletedPass = {round_id: number; pass_number: number; day: string | null; unit: string | null};
export function passLabel(value: number) { return `${'〇一二三四五六七八九十'[value] ?? value}刷`; }
export type Row = EntryData & { work_id: number; identity: string | null; outcome: string; archived: boolean; completions: CompletedPass[]; round_id: number | null;
  cover_key?: string | null; round_order?: number | null; pass_number?: number | null; latest_note_at_ms?: number | null;
  latest_activity_at_ms: number | null;
  mode: string | null; active: boolean; unit: string | null; target_scaled: string | null; position_scaled: string; latest_note: string | null };
const outcomes = ['wanted', 'open', 'completed'];
export type WorkDetail = Row & {revision: string; game?:GameData|null};
export type WorkAction = 'info' | 'note' | 'progress' | 'more';
export type WorkTarget = {workId: number; joined?: boolean; pass?: CompletedPass; action?: WorkAction};
export type OpenWork = (workId: number, pass?: CompletedPass, action?: WorkAction) => void;

function tracksPosition(row: Row) {
  return row.active && !!row.unit && row.mode !== 'off';
}

export function workMenu(open: OpenWork, workId: number, row?: Row, pass?: CompletedPass): MenuAction[] {
  const historic = pass && pass.round_id !== row?.round_id;
  const items: MenuAction[] = [
    {label:historic ? `查看${passLabel(pass.pass_number)}记录` : '我的记录', run:() => open(workId, pass)},
    {label:'作品资料', run:() => open(workId, pass, 'info')},
  ];
  if (historic) {
    items.push({label:'查看当前状态', run:() => open(workId), separatorBefore:true});
  } else {
    if (row?.active) items.push({label:tracksPosition(row) ? '记录进度' : '进度设置', run:() => open(workId, pass, 'progress')});
    items.push(
      {label:'写感想', run:() => open(workId, pass, 'note')},
      {label:'记录设置', run:() => open(workId, pass, 'more'), separatorBefore:true},
    );
  }
  return items;
}

const viewOptions = [
  {value: '我的记录', label: '我的记录'},
  {value: '作品资料', label: '作品资料'},
] as const;
type DetailView = (typeof viewOptions)[number]['value'];

function useEventId() {
  const id = useRef('');
  if (!id.current) id.current = crypto.randomUUID();
  return id;
}

function Work({row, saved, reload, deleted, timeZone, joined, pass, action, defaultProgressMode}: {
  row: WorkDetail; saved: () => Promise<void>; reload: (verify?: (next:WorkDetail) => void) => Promise<void>;
  deleted: () => Promise<void>; timeZone: string; joined: boolean; pass?: CompletedPass; action?: WorkAction;
  defaultProgressMode: DefaultProgressMode;
}) {
  const [view, setView] = useState<DetailView>(action === 'info' ? '作品资料' : '我的记录');
  const [editor, setEditor] = useState<'note' | 'progress' | 'more' | 'delete' | null>(() => {
    if (pass && pass.round_id !== row.round_id) return null;
    if (action === 'progress' && row.active && !tracksPosition(row)) return 'progress';
    return action === 'note' || action === 'more' ? action : null;
  });
  const [goalMode, setGoalMode] = useState<'ongoing' | 'fixed'>(() => (row.target_scaled ? 'fixed' : 'ongoing'));
  const [revision, setRevision] = useState(0);
  const [text, setText] = useState('');
  const [positionDraft, setPositionDraft] = useState<{roundId: number | null; value: string}>();
  const [discard, setDiscard] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const eventId = useEventId();
  const restartId = useEventId();
  const startId = useEventId();
  const progressId = useEventId();
  const [selected, setSelected] = useState(pass);
  const historic = selected && selected.round_id !== row.round_id ? selected : undefined;
  const [confirm, setConfirm] = useState<'finish' | 'restart' | null>(null);
  const actionId = useEventId();
  function shelfAction(nextAction: string | Record<string, unknown>) {
    return write('shelf_action', {workId:row.work_id, previous:row.round_id, eventId:actionId.current, action:nextAction});
  }
  async function write(command: string, args: Record<string, unknown>) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      await invoke(command, {...args, workId:row.work_id, revision:row.revision});
      if (command === 'delete_work') { await deleted(); return; }
      const startedNewRound =
        command === 'start_round' ||
        (command === 'shelf_action' &&
          (args.action === 'start_archived' ||
            (typeof args.action === 'object' && args.action !== null && 'restart' in args.action))) ||
        (command === 'change_progress' &&
          typeof args.choice === 'object' &&
          args.choice !== null &&
          'restart' in args.choice);
      setConfirm(null);
      setSelected(undefined);
      if (command === 'shelf_action') actionId.current = crypto.randomUUID();
      if (command === 'add_note') { setText(''); eventId.current = crypto.randomUUID(); }
      if (command === 'start_round') startId.current = crypto.randomUUID();
      if (command === 'change_progress') restartId.current = crypto.randomUUID();
      if (command === 'record_progress') progressId.current = crypto.randomUUID();
      setEditor(null);
      await saved();
      if (command === 'record_progress') setPositionDraft(undefined);
      if (defaultProgressMode === 'ongoing' && !row.game && startedNewRound) {
        setGoalMode('ongoing');
        setEditor('progress');
      }
      setRevision(value => value + 1);
    } catch (reason) { setError(String(reason)); }
    finally { setBusy(false); }
  }
  function note(event: FormEvent) {
    event.preventDefault();
    void write('add_note', { workId: row.work_id, eventId: eventId.current, text });
  }
  const {states, collection, activity: verb, defaultUnit} = categoryTerms[row.category];
  const label = states[outcomes.indexOf(row.outcome)] ?? '已中止';
  const savedPosition = tracksPosition(row) ? quantity(row.position_scaled) : null;
  const tracking = savedPosition !== null;
  const position = positionDraft && positionDraft.roundId === row.round_id ? positionDraft.value : undefined;
  const gameRecord = row.game && <GameRecord row={row} roundId={historic?.round_id ?? row.round_id} saved={saved} reload={reload}/>;
  const progressTitle = row.game ? '自定义进度' : '进度设置';
  const finishLabel = row.game ? '结束本轮' : `结束${verb}`;
  const finish = () => row.target_scaled && BigInt(row.target_scaled) > BigInt(row.position_scaled) ? setConfirm('finish') : void shelfAction({finish:{position:row.position_scaled,target:row.target_scaled}});
  function openEditor(next: typeof editor) {
    setError('');
    setConfirm(null);
    if (next === 'progress') setGoalMode(row.target_scaled ? 'fixed' : 'ongoing');
    setEditor(next);
  }
  const closePanel = () => {
    if (busy) return;
    if (editor === 'note' && text.trim()) {setDiscard(true); return;}
    if (editor === 'note') setText('');
    setEditor(null); setConfirm(null); setError('');
  };
  const failure = error && <div role="alert" ref={revealDialogError} className="text-[length:var(--text-callout)] text-[color:var(--semantic-destructive)]"><span>{error}</span> <Button type="button" variant="outline" disabled={busy} onClick={async () => {
    setBusy(true);
    setConfirm(null);
    try {
      await reload(next => {
        if (row.round_id !== next.round_id) throw Error('磁盘中的轮次已改变，请先复制未保存的输入，再重新打开作品。');
        if ((editor === 'progress' || (!editor && tracking)) && (!next.active ||
          (tracking && next.mode === 'off') || (editor === 'progress' && row.position_scaled === '0' && next.position_scaled !== '0'))) {
          throw Error('磁盘中的进度模式已改变，请先复制未保存的输入，再重新打开作品。');
        }
      });
      if (editor === 'delete') setEditor(null);
      setError('');
    } catch (reason) {setError(String(reason));} finally {setBusy(false);}
  }}>重新载入</Button></div>;
  const showControls = view === '我的记录' && !historic;
  const editingGoal = editor === 'progress' && row.active && row.position_scaled === '0';
  const guideOngoing = defaultProgressMode === 'ongoing' && !row.game && !row.unit && !row.target_scaled;
  const controls = <>{!editor && !confirm && failure}
    <div className="entry-actions">
      {tracking ? <PositionEditor row={row} busy={busy} autoFocus={action === 'progress'} value={position ?? savedPosition}
        setValue={value => setPositionDraft(value === savedPosition ? undefined : {roundId:row.round_id, value})}
        save={position => void write('record_progress', {roundId:row.round_id,eventId:progressId.current,position})}/>
        : row.active ? <>{!row.game && <Button disabled={busy} onClick={() => openEditor('progress')}>进度模式</Button>}<Button variant="outline" disabled={busy} onClick={finish}>{finishLabel}</Button></>
        : row.outcome === 'open' ? <><Button disabled={busy} onClick={() => void shelfAction('resume')}>继续本轮</Button><Button variant="outline" disabled={busy} onClick={() => setConfirm('restart')}>重新开始</Button></>
        : <Button disabled={busy} onClick={() => row.archived ? void shelfAction('start_archived') : void write('start_round', {workId: row.work_id, previous: row.round_id, eventId: startId.current})}>
          {row.outcome === 'completed' ? '再刷一次' : `开始${verb}`}</Button>}
      <Button className="entry-note-action" variant="secondary" aria-label="写感想" title="写感想" disabled={busy} onClick={() => openEditor('note')}><Icon name="note" size={16}/><span>写感想</span></Button>
    </div></>;
  function menu(): MenuAction[] {
    const nextView: DetailView = view === '我的记录' ? '作品资料' : '我的记录';
    const items: MenuAction[] = [{label:nextView, run:() => setView(nextView)}];
    if (historic) {
      items.push({label:'查看当前状态', run:() => {setSelected(undefined); setView('我的记录');}});
    } else {
      if (row.active) items.push({label:progressTitle, run:() => openEditor('progress')});
      items.push({label:'写感想', run:() => openEditor('note')});
    }
    items.push({label:'记录设置', run:() => openEditor('more'), separatorBefore:true});
    return items;
  }
  return <><EntryLayout entry={row} busy={busy} menu={menu} readingKey={`${view}-${historic?.round_id}-${revision}`}
    draft={tracking && position !== undefined && position !== savedPosition ? '累计进度' : undefined}
    asset={row.cover_key ? {workId:row.work_id} : null} footer={showControls && controls} heading={<>
      <div role="group" aria-label="详情视图" className="entry-view-switch">
        {viewOptions.map(option => (
          <button key={option.value} type="button" className="entry-view-tab" aria-pressed={view === option.value}
            disabled={busy} onClick={() => setView(option.value)}>{option.label}</button>
        ))}
      </div>
      <Button className="entry-more" variant="ghost" size="icon" title="记录设置" aria-label="记录设置" aria-haspopup="dialog" disabled={busy} onClick={() => openEditor('more')}><Icon name="more" size={18}/></Button>
    </>}>
    {view === '作品资料' ? <EntryInfo entry={row}/> : historic ? <div className="entry-record">
      <GroupedCard className="entry-historic-banner">
        <div className="entry-summary"><p className="tnum">{states[2]} · {passLabel(historic.pass_number)} · {historic.day ?? '日期未知'}</p>
          <Button variant="outline" size="sm" onClick={() => setSelected(undefined)}>查看当前状态</Button></div>
      </GroupedCard>
      {gameRecord}
      <RoundHistory key={historic.round_id} category={row.category} workId={row.work_id} roundId={historic.round_id} unit={historic.unit} timeZone={timeZone}/>
    </div> : <div className="entry-record">
    <div className="entry-overview">
    <p className="entry-state"><span className="entry-state-badge" role={joined ? 'status' : undefined}>{joined && revision === 0 ? `已加入${collection} · ${label}` : label}</span>{row.archived && ' · 已归档'}{row.pass_number != null && ` · ${passLabel(row.pass_number)}`}</p>
    {gameRecord}
    {row.unit && <GroupedCard className="entry-progress-card">
      <p className="entry-position tnum"><span>{row.game ? '本轮进度' : '累计'}</span> {quantity(row.position_scaled)}{row.target_scaled && <span> / {quantity(row.target_scaled)}</span>} <span>{row.unit}</span></p>
      {row.target_scaled && <progress className="entry-progress" aria-label="本轮进度" aria-valuetext={`${quantity(row.position_scaled)} / ${quantity(row.target_scaled)} ${row.unit}`} max={Number(row.target_scaled)} value={Number(row.position_scaled)}/>}
    </GroupedCard>}</div>
    <section id="entry-latest-note" className="entry-latest-note"><div className="entry-summary"><h3>最近感想</h3>{row.latest_note_at_ms != null && <time className="entry-muted tnum" dateTime={new Date(row.latest_note_at_ms).toISOString()}>{new Intl.DateTimeFormat('zh-CN',{dateStyle:'medium',timeZone}).format(row.latest_note_at_ms)}</time>}</div>
      <p className={row.latest_note ? 'entry-note' : 'entry-muted'}>{row.latest_note || '还没有写过感想。'}</p></section>
    {row.round_id != null && <RoundHistory key={`${row.round_id}-${row.revision}`} latest={row} category={row.category} workId={row.work_id} roundId={row.round_id} unit={row.unit} timeZone={timeZone}/>}
    </div>}
    {!showControls && !editor && !confirm && failure}
    </EntryLayout>
    {(editor || confirm) && <Dialog title={confirm ? (confirm === 'restart' ? '重新开始' : finishLabel) : ({note:'写感想',progress:progressTitle,more:'记录设置',delete:'删除收藏'} as const)[editor!]} close={closePanel}>
    {editor === 'more' && <GroupedCard className="entry-menu">
      {!historic && row.active && (tracking || row.game) && <Button variant="ghost" disabled={busy} onClick={() => openEditor('progress')}><Icon name="sliders" size={16}/><span>{progressTitle}</span></Button>}
      {!historic && row.game && tracking && <Button variant="ghost" disabled={busy} onClick={() => {setEditor(null);finish();}}><Icon name="check" size={16}/><span>结束本轮</span></Button>}
      {!historic && (row.outcome === 'wanted' || row.outcome === 'open') && <Button variant="ghost" disabled={busy} onClick={() => void shelfAction(row.archived ? 'restore' : 'archive')}><Icon name="archive" size={16}/><span>{row.archived ? `恢复到${collection}` : '归档'}</span></Button>}
      <Button variant="ghost" className="entry-menu-destructive text-[color:var(--semantic-destructive)]" onClick={() => openEditor('delete')}><Icon name="trash" size={16}/><span>删除条目</span></Button>
    </GroupedCard>}
    {editor === 'delete' && <><p className="text-[length:var(--text-body)] leading-[var(--leading-reading)]">永久删除《{row.title}》及其全部轮次、进度、感想和封面？历次完成记录也会一并删除。此操作无法撤销。</p>
      <div className="mt-5 flex justify-end gap-2"><Button variant="outline" disabled={busy} onClick={closePanel}>取消</Button><Button variant="destructive" disabled={busy} onClick={() => void write('delete_work',{workId:row.work_id,identity:row.identity})}>确认删除</Button></div></>}
    {confirm && <div className="grid gap-3"><p className="text-[length:var(--text-body)] leading-[var(--leading-reading)]">{confirm === 'restart' ? '重新开始会中止当前轮，从零开始，保留原记录和刷数。' : `将剩余 ${quantity((BigInt(row.target_scaled!) - BigInt(row.position_scaled)).toString())} ${row.unit} 补足并完成本轮。`}</p>
      <div className="flex justify-end gap-2"><Button variant="outline" disabled={busy} onClick={() => setConfirm(null)}>取消</Button>
      <Button disabled={busy} onClick={() => void shelfAction({[confirm]:{position:row.position_scaled,target:row.target_scaled}})}>确认{confirm === 'restart' ? '重新开始' : '完成'}</Button></div></div>}
    {editor === 'note' && <form onSubmit={note} className="entry-note-editor grid gap-3" aria-busy={busy}><Textarea data-autofocus aria-label={`给《${row.title}》写感想`} rows={5} required
      value={text} disabled={busy} onChange={event => setText(event.target.value)} onKeyDown={event => {
        if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.nativeEvent.isComposing) {
          event.preventDefault();
          if (text.trim() && !busy && !event.repeat) event.currentTarget.form?.requestSubmit();
        }
      }}/>{failure}<div className="dialog-actions flex justify-end gap-2">
        <Button type="button" variant="ghost" disabled={busy} onClick={closePanel}>取消</Button>
        <Button aria-keyshortcuts="Control+Enter Meta+Enter" disabled={busy || !text.trim()}>保存感想</Button>
      </div></form>}
    {discard && <DiscardDialog draft="感想" keep={() => setDiscard(false)} discard={() => {
      setDiscard(false); setText(''); setError(''); setEditor(null);
    }}/>}
    {editor === 'progress' && <>{row.game && <p className="entry-muted mb-3">单独记录本轮进度。设定总量后，达到目标会结束本轮。</p>}{editingGoal && <form key={row.round_id} aria-busy={busy} className="entry-goal" onSubmit={event => {
      event.preventDefault(); const fields = new FormData(event.currentTarget);
      const target = guideOngoing && goalMode === 'ongoing' ? null : (fields.get('target') || null);
      void write('set_initial_goal', { roundId: row.round_id, unit: fields.get('unit'), target });
    }}>
      {guideOngoing && <>
        <div role="group" aria-label="追踪方式" className="entry-goal-mode">
          <button type="button" aria-pressed={goalMode === 'ongoing'} disabled={busy} onClick={() => setGoalMode('ongoing')}>持续记录</button>
          <button type="button" aria-pressed={goalMode === 'fixed'} disabled={busy} onClick={() => setGoalMode('fixed')}>设定总量</button>
        </div>
        {goalMode === 'ongoing' && <p role="status" className="entry-goal-hint">已按默认设置预选「持续记录」，保存后按「{defaultUnit}」持续累计。</p>}
      </>}
      <label className={guideOngoing && goalMode === 'ongoing' ? 'entry-goal-full' : undefined}>进度单位<Input data-autofocus data-draft="进度设置" required disabled={busy} name="unit" defaultValue={row.unit ?? defaultUnit} /></label>
      {(!guideOngoing || goalMode === 'fixed') && <label>总量<Input className="tnum" data-draft="进度设置" disabled={busy} name="target" inputMode="decimal" placeholder="留空则持续记录" defaultValue={row.target_scaled ? quantity(row.target_scaled) : ''} /></label>}
      {failure}
      <div className="dialog-actions flex justify-end gap-2">
        <Button type="button" variant="ghost" disabled={busy} onClick={cancelEditor}>取消</Button>
        <Button disabled={busy}>保存进度设置</Button>
      </div></form>}
    {row.active && row.position_scaled !== '0' && <div className="flex flex-wrap gap-2">{(row.mode === 'off' ? [['继续本轮', 'continue'], ['重新开始', 'restart']] : [['关闭进度', 'disable']]).map(([title, choiceAction]) =>
      <Button key={choiceAction} variant="outline" disabled={busy} onClick={() => void write('change_progress', { roundId: row.round_id,
        choice: choiceAction === 'restart' ? { restart: restartId.current } : choiceAction })}>{title}</Button>)}</div>}</>}
    {editor !== 'note' && !editingGoal && failure}
    </Dialog>}</>;
}

export type CandidatePanel = {title: string; content: ReactNode};
export function WorkDialog({ workId, candidate, saved, close, timeZone, joined = false, pass, action, defaultProgressMode = 'ask' }: Partial<WorkTarget> & {
  candidate?: CandidatePanel; saved: (work?: Row) => Promise<void>; close: () => void; timeZone: string; defaultProgressMode?: DefaultProgressMode;
}) {
  const [row, setRow] = useState<WorkDetail>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    if (workId === undefined) return;
    let live = true;
    setError('');
    void invoke<WorkDetail>('get_work', {workId}).then(value => { if (live) setRow(value); }).catch(reason => { if (live) setError(String(reason)); });
    return () => {live = false;};
  }, [workId, attempt]);
  const current = row?.work_id === workId ? row : undefined;
  async function reload(verify?: (next:WorkDetail) => void, afterSave = false) {
    const value = await invoke<WorkDetail>('get_work', {workId});
    if (value.identity !== current?.identity) throw Error('该位置已是另一部作品。请复制未保存的输入后重新打开收藏。');
    verify?.(value);
    setRow(value);
    if (afterSave) await saved(value);
  }
  return <Dialog entry title={current?.title ?? candidate?.title ?? '条目详情'} close={close}>
    {error && <p className="entry-message" role="alert">读取收藏失败：{error} <Button onClick={() => retry(count => count + 1)}>重试</Button></p>}
    {current ? <Work key={current.work_id} row={current} pass={pass} action={action} timeZone={timeZone} joined={joined} defaultProgressMode={defaultProgressMode} reload={reload} deleted={async () => {close(); await saved();}} saved={() => reload(undefined, true)} /> : candidate?.content ?? (!error && <p className="entry-message">正在读取收藏…</p>)}
  </Dialog>;
}
