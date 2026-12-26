import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { quantity } from './quantity';
import { categoryTerms, type Category } from './collect';

type HistoryProps = {
  workId: number; roundId: number; unit: string | null; timeZone: string; category: Category;
  latest?: {latest_note: string | null; latest_note_at_ms?: number | null};
};
const actions = {start: '开始本轮', restart: '重新开始', resume: '继续本轮', progress: '记录进度', finish: '完成本轮', note: '感想', archive: '归档', restore: '恢复收藏'};
type HistoryEvent = {event_id: string; kind: keyof typeof actions; game_description?:string|null; occurred_at_ms: number | null; occurred_on: string | null;
  note_text: string | null; position_scaled: string | null; previous_scaled: string | null; elapsed_days: number | null; completion_kind: string | null};
type Page = {events: HistoryEvent[]; next_before: number | null};

function describe(event: HistoryEvent, category: HistoryProps['category'], unit: string | null) {
  if (event.game_description) return event.game_description;
  const {activity, ordinalUnits, progressVerb} = categoryTerms[category];
  if (event.completion_kind || event.kind === 'finish') return `完成${activity}${event.elapsed_days == null ? '' : `（用时 ${event.elapsed_days} 天）`}`;
  if (event.kind !== 'progress' || !event.position_scaled) return actions[event.kind];
  const end = quantity(event.position_scaled);
  const previous = BigInt(event.previous_scaled ?? '0');
  if (!ordinalUnits.includes(unit ?? '') || previous % 10n || BigInt(event.position_scaled) % 10n) return `${activity}进度 ${quantity(previous.toString())} → ${end}${unit ? ` ${unit}` : ''}`;
  const start = quantity((previous + 10n).toString());
  return `${progressVerb}第 ${start === end ? end : `${start}–${end}`} ${unit}`;
}

export function RoundHistory({workId, roundId, unit, timeZone, category, latest}: HistoryProps) {
  const [request, setRequest] = useState<{before: number | null}>({before: null});
  const [page, setPage] = useState<Page>({events: [], next_before: null});
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    invoke<Page>('get_round_timeline', {workId, roundId, before: request.before}).then(result => {
      if (!current) return;
      setPage(previous => ({events: [...previous.events, ...result.events], next_before: result.next_before}));
      setLoading(false);
    }).catch(reason => {
      if (!current) return;
      setError(String(reason));
      setLoading(false);
    });
    return () => { current = false; };
  }, [workId, roundId, request]);

  function load(before: number | null) {
    setError(null);
    setLoading(true);
    setRequest({before});
  }
  const clock = new Intl.DateTimeFormat('zh-CN', {timeZone, dateStyle: 'medium', timeStyle: 'medium', hour12: false});
  // 最近感想跨轮次，只有本轮倒序第一条感想可能与上方全文对应。
  const firstNote = page.events.find(event => event.kind === 'note');
  const shownAbove = firstNote && latest && firstNote.note_text === latest.latest_note &&
    firstNote.occurred_at_ms === (latest.latest_note_at_ms ?? null) ? firstNote : undefined;
  return <section className="entry-history">
    <h3>本轮记录</h3>
    {page.events.length > 0 && <ol aria-label="本轮记录">{page.events.map(event => <li key={event.event_id} className="entry-history-row"
      data-kind={event.kind} data-completed={event.completion_kind || event.kind === 'finish' ? 'true' : undefined}
      aria-details={event === shownAbove ? 'entry-latest-note' : undefined}>
      <div className="entry-history-meta">
        <span className="entry-history-action">{describe(event, category, unit)}</span>
        {event.occurred_at_ms !== null
          ? <time className="entry-history-date tnum" dateTime={new Date(event.occurred_at_ms).toISOString()}>{clock.format(event.occurred_at_ms)}</time>
          : event.occurred_on !== null
            ? <time className="entry-history-date tnum" dateTime={event.occurred_on}>{event.occurred_on}</time>
            : <span className="entry-history-date tnum">日期未知</span>}
      </div>
      {event !== shownAbove && event.note_text !== null && <p className="entry-history-note">{event.note_text}</p>}
    </li>)}</ol>}
    {loading ? <p role="status" className="entry-muted">正在读取本轮记录…</p>
      : error !== null ? <div className="flex flex-wrap items-center gap-2"><p role="alert">读取本轮记录失败：{error}</p>
        <Button type="button" variant="outline" size="sm" onClick={() => load(request.before)}>重试</Button></div>
      : page.next_before !== null ? <Button type="button" variant="outline" size="sm" className="justify-self-start" onClick={() => load(page.next_before)}>加载更多</Button>
      : !page.events.length && <p className="entry-muted">本轮还没有记录。</p>}
  </section>;
}
