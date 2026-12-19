import { useId, useRef, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { cancelEditor, Dialog, revealDialogError } from './dialog';
import { quantity } from './quantity';
import type { WorkDetail } from './work-dialog';

type RoundRecord = {enabled:boolean; unlocked:number; total:number|null; cleared:boolean; perfected:boolean};
export type GameData = {hours_scaled:string|null; needs_initial_hours:boolean; platforms:string[]; rounds:Record<string,RoundRecord>};
const emptyRound: RoundRecord = {enabled:false, unlocked:0, total:null, cleared:false, perfected:false};
type Editor = 'hours' | 'initial' | 'platforms' | 'achievements' | 'cleared' | 'perfected';
const titles = {hours:'添加时长', initial:'设置已有累计时长', platforms:'我的游玩平台', achievements:'成就进度', cleared:'已通关', perfected:'全成就'};

function achievementCount(round:RoundRecord) {
  return round.total === null ? `已解锁 ${round.unlocked} 个` : `已解锁 ${round.unlocked} / ${round.total}`;
}

export function GameRecord({row, roundId, reload, saved}: {row:WorkDetail; roundId:number|null; reload:(verify:(next:WorkDetail)=>void)=>Promise<void>; saved:()=>Promise<void>}) {
  const game = row.game!;
  const round = game.rounds[String(roundId)] ?? emptyRound;
  const editable = row.active && roundId === row.round_id;
  const [editor,setEditor] = useState<Editor|null>(null);
  const [hours,setHours] = useState('');
  const [hoursTouched,setHoursTouched] = useState(false);
  const hoursHintId = useId();
  const [platforms,setPlatforms] = useState<string[]>([]);
  const [enabled,setEnabled] = useState(false);
  const [unlocked,setUnlocked] = useState('');
  const [total,setTotal] = useState('');
  const [busy,setBusy] = useState(false);
  const [error,setError] = useState('');
  const [reviewCounts,setReviewCounts] = useState(false);
  const eventId = useRef('');
  const saving = useRef(false);
  const sourcePlatforms = row.facts?.filter(fact => ['平台','游戏平台'].includes(fact.label)).flatMap(fact => fact.value.split(/[、,，/]/).map(value => value.trim()).filter(Boolean)) ?? [];
  const choices = [...new Set([...sourcePlatforms,...game.platforms,...platforms,'PC','PlayStation','Xbox','Nintendo Switch'])];
  const amount = /^(\d{1,18})(?:\.(\d))?$/.exec(hours);
  const scaled = amount ? BigInt(amount[1])*10n + BigInt(amount[2] ?? 0) : null;
  const after = scaled === null ? null : (editor === 'initial' ? 0n : BigInt(game.hours_scaled ?? '0')) + scaled;
  const validHours = after !== null && after <= 9223372036854775807n && (editor === 'initial' || scaled! > 0n);
  const hoursHint = validHours ? `保存后共 ${quantity(after!.toString())} 小时` : after !== null && after > 9223372036854775807n
    ? '累计时长超出可保存的范围。' : editor === 'initial' ? '已有时长可填 0，最多保留一位小数。' : '新增时长须大于 0，最多保留一位小数。';
  const combinedHours = editor === 'achievements' && hours !== '';
  const count = Number(unlocked), maximum = total === '' ? null : Number(total);
  const validCounts = !enabled || (/^\d+$/.test(unlocked) && Number.isSafeInteger(count) && (maximum === null || (/^\d+$/.test(total) && Number.isSafeInteger(maximum) && maximum > 0 && count <= maximum && (!round.perfected || count === maximum))));
  const fill = editor === 'perfected' && round.total !== null && round.unlocked < round.total;
  const countsChanged = enabled !== round.enabled || (enabled && (count !== round.unlocked || maximum !== round.total));
  const canSave = editor !== null && {
    hours:validHours, initial:validHours,
    platforms:platforms.length !== game.platforms.length || platforms.some(value => !game.platforms.includes(value)),
    achievements:editable && validCounts && (combinedHours ? validHours : countsChanged),
    cleared:editable && !round.cleared, perfected:editable && !round.perfected,
  }[editor];
  const hasDraft = hours !== '' || (editor === 'platforms' && canSave) ||
    (editor === 'achievements' && (enabled !== round.enabled || unlocked !== String(round.unlocked) || total !== String(round.total ?? '')));

  function open(next:Editor) {
    setHours('');setHoursTouched(false);setPlatforms(game.platforms);setEnabled(round.enabled);setUnlocked(String(round.unlocked));setTotal(String(round.total ?? ''));
    setError('');setReviewCounts(false);eventId.current = crypto.randomUUID();setEditor(next);
  }
  function close() { if (!saving.current) setEditor(null); }
  async function submit(event:FormEvent) {
    event.preventDefault();
    if (!editor || !canSave || saving.current) return;
    let change;
    if (editor === 'hours' || editor === 'initial') {
      change = editor === 'hours' ? {add_hours:hours} : {initial_hours:quantity(scaled!.toString())};
    } else if (editor === 'platforms') change = {platforms};
    else {
      const values = editor === 'achievements' ? {enabled,unlocked:enabled ? count : round.unlocked,total:enabled ? maximum : round.total} : {};
      change = {...(combinedHours && {add_hours:hours}), round:{...round,...values,round_id:roundId,cleared:round.cleared || editor === 'cleared',perfected:round.perfected || editor === 'perfected',confirm_fill:fill}};
    }
    saving.current=true;setBusy(true);setError('');
    try {
      await invoke('save_game_record',{workId:row.work_id,revision:row.revision,eventId:eventId.current,change});
      await saved();setEditor(null);
    } catch (reason) {setError(String(reason));}
    finally {saving.current=false;setBusy(false);}
  }
  async function refresh() {
    if (saving.current) return;
    saving.current=true;setBusy(true);
    try {
      await reload(next => {
        if (!next.game) throw Error('游戏记录已改变，请重新打开收藏。');
        if ((editor === 'hours' || editor === 'initial' || combinedHours) && next.game.needs_initial_hours !== game.needs_initial_hours) throw Error('已有累计时长的起点已改变，请核对输入后重新打开。');
        if (editor === 'hours' || editor === 'initial') return;
        if (editor === 'platforms') {
          const kept = next.game.platforms.filter(value => !game.platforms.includes(value) || platforms.includes(value));
          const added = platforms.filter(value => !game.platforms.includes(value));
          setPlatforms([...new Set([...kept,...added])]);
          return;
        }
        if (next.round_id !== roundId || !next.active) throw Error('本轮已改变，请保留需要的输入，关闭作品详情后重新打开。');
        const latest = next.game.rounds[String(roundId)] ?? emptyRound;
        if (editor === 'achievements') {
          if (latest.enabled !== round.enabled || latest.unlocked !== round.unlocked || latest.total !== round.total) {
            if (!countsChanged) setEnabled(latest.enabled);
            if (unlocked === String(round.unlocked)) setUnlocked(String(latest.unlocked));
            if (total === String(round.total ?? '')) setTotal(String(latest.total ?? ''));
            setReviewCounts(true);
          }
        } else if ((editor === 'cleared' || editor === 'perfected') && latest[editor]) setEditor(null);
      });setError('');
    } catch (reason) {setError(String(reason));} finally {saving.current=false;setBusy(false);}
  }
  return <section className="game-record grid gap-3" aria-label="游戏游玩记录">
    <div className="flex flex-wrap items-center justify-between gap-2"><div><h3>累计游玩</h3><p className="entry-position">{game.needs_initial_hours ? '待设置' : `${quantity(game.hours_scaled ?? '0')} 小时`}</p></div>
      <Button size="sm" onClick={() => open(game.needs_initial_hours ? 'initial' : 'hours')}>{game.needs_initial_hours ? titles.initial : titles.hours}</Button></div>
    <div className="flex flex-wrap items-center justify-between gap-2"><div><h3>我的游玩平台</h3><p>{game.platforms.join('、') || '选择平台'}</p></div><Button aria-label="编辑游玩平台" variant="outline" size="sm" onClick={() => open('platforms')}>编辑</Button></div>
    {roundId != null && <div className="grid gap-2 border-t pt-3"><fieldset className="flex flex-wrap items-center gap-3"><legend className="mb-1 font-semibold">本轮游玩进度</legend>
      {(['cleared','perfected'] as const).map(key => <label key={key} className="flex items-center gap-1"><input type="checkbox" checked={round[key] || editor === key} disabled={!editable || round[key]} onChange={() => open(key)}/>{titles[key]}</label>)}</fieldset>
      {(round.enabled || editable) && <div className="flex flex-wrap items-center justify-between gap-2"><p className="text-sm">{round.enabled ? achievementCount(round) : '未记录成就数量'}</p>
        {editable && <Button variant="outline" size="sm" onClick={() => open('achievements')}>{round.enabled ? '更新成就进度' : '设置成就进度'}</Button>}</div>}</div>}
    {editor && <Dialog title={titles[editor]} close={close}><form className="game-editor grid gap-4" onSubmit={submit} aria-busy={busy} data-draft={hasDraft ? '游戏记录' : undefined}>
      {editor === 'platforms' && <fieldset className="grid gap-2" disabled={busy}><legend className="sr-only">选择实际玩过的平台</legend>{choices.map(choice => <label key={choice}><input type="checkbox" checked={platforms.includes(choice)} onChange={event => setPlatforms(event.target.checked ? [...platforms,choice] : platforms.filter(value => value !== choice))}/> {choice}</label>)}</fieldset>}
      {editor === 'achievements' && reviewCounts && <p role="status">最新记录为{achievementCount(round)}，数量记录{round.enabled ? '已开启' : '已关闭'}。请核对后保存。</p>}
      {editor === 'achievements' && <fieldset className="game-counts grid gap-3" disabled={busy}><label><input type="checkbox" checked={enabled} onChange={event => setEnabled(event.target.checked)}/> 记录成就进度</label>
        {enabled && <><label>已解锁<Input value={unlocked} inputMode="numeric" onChange={event => setUnlocked(event.target.value)}/></label><label>成就总数<Input value={total} inputMode="numeric" placeholder="可留空" onChange={event => setTotal(event.target.value)}/></label>
          {!validCounts && <p role="status">请填写非负整数；总数须为正整数且不少于已解锁数。已达全成就时两者须相等。</p>}
          {validCounts && !round.perfected && count === maximum && <p role="status">保存后将同时记录本轮全成就。</p>}</>}</fieldset>}
      {(editor === 'hours' || editor === 'initial' || (editor === 'achievements' && !game.needs_initial_hours)) && <>
        <label>{editor === 'initial' ? '已有累计小时数' : editor === 'hours' ? '本次新增小时数' : '同时追加小时数'}
          <Input data-autofocus={editor !== 'achievements' || undefined} inputMode="decimal" value={hours} disabled={busy} required={editor !== 'achievements'}
            placeholder={editor === 'achievements' ? '可留空' : undefined} aria-describedby={hoursHintId} aria-invalid={hoursTouched && !validHours && (editor !== 'achievements' || combinedHours)}
            onBlur={() => setHoursTouched(true)} onChange={event => setHours(event.target.value)}/></label>
        <p id={hoursHintId} role="status" className="entry-muted empty:hidden">{(editor !== 'achievements' || combinedHours) && hoursHint}</p></>}
      {(editor === 'cleared' || editor === 'perfected') && <div><p>{fill ? `将已解锁成就从 ${round.unlocked} 补到 ${round.total}` : `记录本轮「${titles[editor]}」的达成日期？`}</p><p className="entry-muted mt-2">达成日期保存后不可撤销，仍可继续本轮游玩。</p></div>}
      {error && <div role="alert" ref={revealDialogError}><span>{error}</span> <Button type="button" variant="outline" disabled={busy} onClick={refresh}>重新载入</Button></div>}
      <div className="dialog-actions flex justify-end gap-2"><Button type="button" variant="outline" onClick={cancelEditor} disabled={busy}>取消</Button><Button disabled={busy || !canSave}>{fill ? '确认补足' : reviewCounts ? '确认保存' : '保存'}</Button></div>
    </form></Dialog>}
  </section>;
}
