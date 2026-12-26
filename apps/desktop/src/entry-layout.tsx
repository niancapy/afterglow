import { Fragment, useContext, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { MenuActions, type MenuAction } from './context-menu';
import { GroupedCard } from './components/ui/grouped-card';
import type { Category } from './collect';
import { Cover, type CoverRef } from './cover';
import './entry.css';

export type EntryData = {
  work_id?: number;
  category: Category; title: string; version_hint?: string | null; summary?: string | null;
  facts?: {label: string; value: string}[]; external_id?: string | null; source_id?: string | null; source_name?: string | null;
};

const sourceNames = new Map([['bangumi','Bangumi'],['douban','豆瓣']]);

export function EntryLayout({entry, asset, heading, children, footer, busy, draft, readingKey, menu}: {
  entry: EntryData; asset: CoverRef | null; heading: ReactNode; children: ReactNode; footer?: ReactNode;
  busy?: boolean; draft?: string; readingKey?: string; menu?: MenuAction[] | (() => MenuAction[]);
}) {
  const setMenu = useContext(MenuActions);
  const reading = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    reading.current!.scrollTop = 0;
    reading.current!.closest('.entry-layout')!.scrollTop = 0;
  }, [readingKey]);
  const fact = (label: string) => entry.facts?.find(field => field.label === label)?.value;
  const creator = fact('作者') ?? fact('导演') ?? fact('开发者');
  const edition = [fact('出版社') ?? fact('平台') ?? fact('季数'), fact('出版日期') ?? fact('播出日期') ?? fact('发售日期')].filter(Boolean).join(' · ');
  return <div className="entry-layout" aria-busy={busy} data-draft={draft}
    onContextMenuCapture={() => { if (menu && !busy) setMenu(typeof menu === 'function' ? menu() : menu); }}>
    <aside className="entry-identity"><Cover entry={entry} asset={asset}/>
      <div className="entry-identity-meta"><h2>{entry.title}</h2>
        {creator && <p className="entry-creator">{creator}</p>}
        {(edition || entry.version_hint) && <p className="entry-muted">{edition || entry.version_hint}</p>}
        <p className="entry-muted entry-source">资料来源：{entry.source_id ? entry.source_name || sourceNames.get(entry.source_id) || entry.source_id : '手动录入'}</p>
      </div></aside>
    <section className="entry-main"><header className="entry-heading">{heading}</header>
      <div ref={reading} className="entry-reading">{children}</div>{footer && <footer className="entry-footer">{footer}</footer>}
    </section></div>;
}

export function EntryInfo({entry}: {entry: EntryData}) {
  const paragraph = useRef<HTMLParagraphElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [overflows, setOverflows] = useState(false);
  useLayoutEffect(() => {
    const element = paragraph.current;
    if (!element || expanded) return;
    const measure = () => setOverflows(element.scrollHeight > element.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [entry.summary, expanded]);
  const extraClues = entry.version_hint?.split(' · ').filter(clue => !entry.facts?.some(({label,value}) => clue === value || clue === `${label} ${value}`)).join(' · ');
  return <div className="entry-info">
    <section className="entry-info-section">
      <h3>版本信息</h3>
      {entry.facts?.length ? <GroupedCard className="entry-facts-card"><dl>{entry.facts.map(({label,value}, index) =>
        <Fragment key={`${label}-${index}`}><dt>{label}</dt><dd className={label === 'ISBN' ? 'select-all font-mono' : undefined}>{value}</dd></Fragment>)}</dl></GroupedCard>
        : <p className="entry-muted">{entry.version_hint || '暂无版本资料。'}</p>}
      {!!entry.facts?.length && extraClues && <p className="entry-muted">{extraClues}</p>}
    </section>
    <section className="entry-info-section">
      <h3>内容简介</h3>
      <p ref={paragraph} className={`entry-summary-text${expanded ? '' : ' line-clamp-4'}`}>{entry.summary || '暂无简介。'}</p>
      {overflows && <button type="button" className="entry-link" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>{expanded ? '收起全文' : '展开全文'}</button>}
    </section>
  </div>;
}
