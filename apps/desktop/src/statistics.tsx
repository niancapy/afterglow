import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { categories, categoryTerms, type Category } from './collect';
import { Button } from './components/ui/button';
import { GroupedCard } from './components/ui/grouped-card';
import { Icon } from './components/ui/icon';
import { Select } from './components/ui/select';
import { MenuActions } from './context-menu';
import { isAndroid } from './platform';
import type { StatsDefaultCategory, WeekStart } from './settings-types';
import { workMenu, type OpenWork } from './work-dialog';
import './statistics.css';

type Activity = {work_id: number; title: string; action: string; note: string | null};
type Summary = {wanted: number; active: number; completed: number; completed_rounds: number; completed_works: number};
type Data = {summary: Record<Category, Summary>; days: Record<string, Activity[]>};

const mondayWeekdays = ['一', '二', '三', '四', '五', '六', '日'] as const;
const sundayWeekdays = ['日', '一', '二', '三', '四', '五', '六'] as const;

function calendar(year: number, weekStart: WeekStart) {
  const first = new Date(`${String(year).padStart(4, '0')}-01-01T00:00:00Z`);
  const day = first.getUTCDay();
  const offset = weekStart === 'sunday' ? day : (day + 6) % 7;
  const dates: string[] = [];
  for (const cursor = new Date(first); cursor.getUTCFullYear() === year; cursor.setUTCDate(cursor.getUTCDate() + 1)) {
    dates.push(cursor.toISOString().slice(0, 10));
  }
  return {dates, offset};
}

function level(count: number) { return Math.min(4, count); }

export function Statistics({
  timeZone,
  openWork,
  revision,
  weekStart = 'monday',
  defaultCategory = 'all',
}: {
  timeZone: string;
  openWork: OpenWork;
  revision: number;
  weekStart?: WeekStart;
  defaultCategory?: StatsDefaultCategory;
}) {
  const setMenu = useContext(MenuActions);
  const today = new Intl.DateTimeFormat('sv-SE', {timeZone, year: 'numeric', month: '2-digit', day: '2-digit'}).format(new Date());
  const [year, setYear] = useState(Number(today.slice(0, 4)));
  const [category, setCategory] = useState<Category | ''>(() => (defaultCategory === 'all' ? '' : defaultCategory));
  const lastDefaultCategory = useRef(defaultCategory);
  useEffect(() => {
    if (lastDefaultCategory.current !== defaultCategory) {
      lastDefaultCategory.current = defaultCategory;
      setCategory(defaultCategory === 'all' ? '' : defaultCategory);
    }
  }, [defaultCategory]);
  const [selection, select] = useState('');
  const [response, setResponse] = useState<{query: string; data?: Data; error?: string}>();
  const [retry, setRetry] = useState(0);
  const query = `${year}:${category}:${timeZone}`;
  const cells = useRef<HTMLDivElement>(null);
  const {dates, offset} = useMemo(() => calendar(year, weekStart), [year, weekStart]);
  const weekdays = weekStart === 'sunday' ? sundayWeekdays : mondayWeekdays;
  const weeks = Math.ceil((dates.length + offset) / 7);
  useEffect(() => {
    let current = true;
    invoke<Data>('get_statistics', {year, category: category || null, timeZone})
      .then(data => { if (current) setResponse({query, data}); })
      .catch(reason => { if (current) setResponse({query, error: String(reason)}); });
    return () => { current = false; };
  }, [year, category, timeZone, revision, query, retry]);

  const result = response?.query === query ? response : undefined;
  const data = result?.data;
  const selected = dates.includes(selection) ? selection : dates.includes(today) ? today : Object.keys(data?.days ?? {})[0] ?? dates[0];
  const month = selected.slice(0, 7);
  const visibleDates = isAndroid ? dates.filter(date => date.startsWith(month)) : dates;
  const firstDay = isAndroid ? (dates.indexOf(visibleDates[0]) + offset) % 7 : offset;
  const calendarStyle = isAndroid
    ? {'--first-day': firstDay + 1} as CSSProperties
    : {gridTemplateColumns: `2rem repeat(${weeks}, minmax(.625rem, 1fr))`};
  const entries = data?.days[selected] ?? [];
  const total = Object.values(data?.days ?? {}).reduce((sum, day) => sum + day.length, 0);
  useLayoutEffect(() => {
    if (isAndroid) return;
    const cell = cells.current?.querySelector<HTMLButtonElement>('[aria-pressed="true"]');
    const viewport = cell?.closest<HTMLElement>('.stats-scroll');
    if (!cell || !viewport) return;
    const label = viewport.querySelector<HTMLElement>('.weekday-label')!;
    const observer = new ResizeObserver(() => {
      const left = cell.getBoundingClientRect().left - viewport.getBoundingClientRect().left;
      if (left < label.offsetWidth + 2 || left + cell.offsetWidth > viewport.clientWidth - 4) {
        viewport.scrollLeft += left - viewport.clientWidth / 2;
      }
    });
    observer.observe(viewport);
    return () => observer.disconnect();
  }, [selected, data, weekStart]);

  function move(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    const weeksInRows = getComputedStyle(cells.current!).gridAutoFlow === 'row';
    const horizontal = weeksInRows ? 1 : 7;
    const vertical = weeksInRows ? 7 : 1;
    const steps: Record<string, number> = {ArrowLeft: -horizontal, ArrowRight: horizontal, ArrowUp: -vertical, ArrowDown: vertical, Home: -visibleDates.length, End: visibleDates.length};
    if (!(event.key in steps)) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(index + steps[event.key], visibleDates.length - 1));
    select(visibleDates[next]);
    cells.current?.querySelectorAll('button')[next]?.focus();
  }

  return <section className="statistics" aria-label="个人统计">
    {data && <GroupedCard className="stats-summary" role="group" aria-label="收藏概览">{(Object.keys(categories) as Category[]).map(key => {
      const summary = data.summary[key];
      return <section key={key}>
        <h2><Icon name={key} size={15} className="stats-category-icon"/><span>{categories[key]}</span></h2>
        <dl className="tnum">{[summary.wanted, summary.active, summary.completed].map((value, index) =>
          <div key={index}><dt>{categoryTerms[key].states[index]}</dt><dd className="tnum">{value}</dd></div>)}</dl>
        <p className="tnum">累计完成 {summary.completed_works} 部作品 · {summary.completed_rounds} 轮</p>
      </section>;
    })}</GroupedCard>}
    <section className="stats-activity"><header><div className="stats-heading"><h2>活动日历</h2>{data && <p className="tnum">全年 {total} 次活动</p>}</div>
      <div className="stats-filters"><div role="group" aria-label="统计年份" className="stats-year">
        <Button variant="ghost" size="icon-sm" aria-label="上一年" disabled={year <= 1} onClick={() => setYear(year - 1)}><Icon name="chevron-left" size={16}/></Button>
        <span className="tnum">{year}</span>
        <Button variant="ghost" size="icon-sm" aria-label="下一年" disabled={year >= 9998} onClick={() => setYear(year + 1)}><Icon name="chevron-right" size={16}/></Button></div>
        {isAndroid && <Select size="sm" wrapperClassName="stats-select-wrap" aria-label="统计月份" value={month} onChange={event => select(`${event.target.value}-01`)}>
          {dates.filter(date => date.endsWith('-01')).map(date => <option key={date} value={date.slice(0, 7)}>{Number(date.slice(5, 7))} 月</option>)}
        </Select>}
        <Select size="sm" wrapperClassName="stats-select-wrap" aria-label="统计类别" value={category} onChange={event => setCategory(event.target.value as Category | '')}><option value="">全部类别</option>
          {Object.entries(categories).map(([key, name]) => <option key={key} value={key}>{name}</option>)}</Select></div></header>
      {result?.error ? <p role="alert">读取统计失败：{result.error} <Button variant="outline" size="sm" onClick={() => setRetry(retry + 1)}>重试</Button></p> : !data ? <p role="status">正在读取统计…</p> : <>
        <GroupedCard className="stats-months">
          <div className="stats-scroll"><div ref={cells} className="stats-calendar" style={calendarStyle}>
            {!isAndroid && dates.map((date, index) => date.endsWith('-01') && <span key={date} className="month-label tnum" style={{gridColumn: 2 + Math.floor((index + offset) / 7), gridRow: 1}}>{Number(date.slice(5, 7))}月</span>)}
            {weekdays.map((day, index) => <span key={day} className="weekday-label" style={isAndroid ? undefined : {gridColumn: 1, gridRow: index + 2}}>{!isAndroid && '周'}{day}</span>)}
            <div className="stats-cells" role="group" aria-label="每日活动，方向键切换日期">{visibleDates.map((date, index) => {
              const count = data.days[date]?.length ?? 0;
              const label = `${date}，${count} 次活动`;
              const week = Math.floor((index + offset) / 7);
              const weekday = (index + offset) % 7;
              return <button key={date} type="button" aria-label={label} title={label} aria-current={date === today ? 'date' : undefined}
                aria-pressed={date === selected} tabIndex={date === selected ? 0 : -1} className="stats-cell" data-level={level(count)}
                style={isAndroid ? undefined : {gridColumn: 2 + week, gridRow: 2 + weekday}}
                onKeyDown={event => move(event, index)} onClick={() => select(date)}>
                <span className="tnum">{isAndroid && Number(date.slice(-2))}</span>
              </button>;
            })}</div>
          </div></div>
          <footer><span>时区 · {timeZone}</span><div role="img" aria-label="活动次数从少到多" className="stats-legend">少 {[0, 1, 2, 3, 4].map(value => <i key={value} data-level={value}/>)} 多</div></footer>
        </GroupedCard>
        <GroupedCard className="stats-details-card">
          <section className="stats-details" aria-live="polite"><h3><time className="tnum" dateTime={selected}>{new Intl.DateTimeFormat('zh-CN',{month:'long',day:'numeric',weekday:'long',timeZone:'UTC'}).format(new Date(`${selected}T00:00:00Z`))}</time><span className="tnum">{entries.length} 次活动</span></h3>
            {entries.length ? <ul>{entries.map((entry, index) => <li key={index}><span>{entry.action}</span><div>
              <button type="button" onClick={() => openWork(entry.work_id)} onContextMenu={() => setMenu(workMenu(openWork, entry.work_id))}>{entry.title}</button>
              {entry.note && <p>{entry.note}</p>}</div></li>)}</ul> : <p>这一天没有活动。</p>}
          </section>
        </GroupedCard>
      </>}
    </section>
  </section>;
}
