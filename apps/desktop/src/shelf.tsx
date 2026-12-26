import { memo, useContext, useEffect, useRef, type ReactNode } from 'react';
import { MenuActions } from './context-menu';
import { Input } from './components/ui/input';
import { Icon } from './components/ui/icon';
import { Button } from './components/ui/button';
import { categories, categoryTerms, type Category } from './collect';
import { Cover } from './cover';
import { passLabel, workMenu, type OpenWork, type CompletedPass, type Row } from './work-dialog';
import { quantity } from './quantity';
import type { Layout, ShelfDensity, ShelfSort } from './settings-types';
import { isAndroid } from './platform';
import './shelf.css';

export type ShelfView = { filter: string; keyword: string };

const titleCollator = new Intl.Collator('zh-Hans-CN', { numeric: true, sensitivity: 'base' });

function compareRows(left: Row, right: Row, sort: ShelfSort): number {
  if (sort === 'titleAsc') {
    return titleCollator.compare(left.title, right.title);
  }
  if (sort === 'updatedDesc') {
    return (right.latest_activity_at_ms ?? Number.MIN_SAFE_INTEGER)
      - (left.latest_activity_at_ms ?? Number.MIN_SAFE_INTEGER);
  }
  return 0;
}

const ShelfCard = memo(function ShelfCard({ row, pass, layout, openWork, showVersionHint, showNotePreview }: {
  row: Row; pass?: CompletedPass; layout: Layout; openWork: OpenWork; showVersionHint: boolean; showNotePreview: boolean;
}) {
  const setMenu = useContext(MenuActions);
  const number = pass?.pass_number ?? row.pass_number;
  return (
    <li>
      <button
        type="button"
        className="shelf-card"
        onClick={() => openWork(row.work_id, pass)}
        onContextMenu={() => setMenu(workMenu(openWork, row.work_id, row, pass))}
      >
        <Cover lazy entry={row} asset={row.cover_key ? { workId: row.work_id } : null} />
        <span className="shelf-caption">
          <strong>{row.title}</strong>
          {number != null && (number > 1 || pass) && <span className="pass-label">{passLabel(number)}</span>}
          {showVersionHint && row.version_hint && <span className="shelf-version" title={row.version_hint}>{row.version_hint}</span>}
          {!pass && row.unit && (
            <span className="shelf-position tnum">
              累计 {quantity(row.position_scaled)}{row.target_scaled && ` / ${quantity(row.target_scaled)}`} {row.unit}
              {row.target_scaled && <progress aria-hidden="true" value={row.position_scaled} max={Number(row.target_scaled)} />}
            </span>
          )}
          {showNotePreview && !pass && layout !== 'compact' && row.latest_note && <span className="shelf-note">{row.latest_note}</span>}
        </span>
      </button>
    </li>
  );
});

export const Shelf = memo(function Shelf({
  rows,
  category,
  layout,
  openWork,
  emptyActions,
  view,
  updateView,
  searchElsewhere,
  onClearSearch,
  density = 'comfortable',
  showVersionHint = true,
  showNotePreview = true,
  sort = 'createdDesc',
}: {
  emptyActions: ReactNode;
  view: ShelfView;
  updateView: (view: ShelfView) => void;
  searchElsewhere: (keyword: string) => void;
  onClearSearch?: () => void;
  rows: Row[];
  category: Category;
  layout: Layout;
  openWork: OpenWork;
  density?: ShelfDensity;
  showVersionHint?: boolean;
  showNotePreview?: boolean;
  sort?: ShelfSort;
}) {
  const { filter, keyword } = view;
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (isAndroid) return;
    function find(event: KeyboardEvent) {
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'f' || event.isComposing || event.altKey || event.shiftKey) return;
      if (!input.current?.getClientRects().length || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      input.current.focus({ preventScroll: true });
      input.current.select();
    }
    window.addEventListener('keydown', find);
    return () => window.removeEventListener('keydown', find);
  }, []);

  const query = keyword.trim().toLowerCase();
  const items = rows.filter(row => row.category === category);
  if (!items.length) {
    return (
      <div className="shelf-empty first-collection">
        <img src="/afterglow.svg" width="144" height="144" alt="" />
        <h2>还没有收藏{categories[category]}</h2>
        <p className="shelf-empty-hint">从数据源搜索加入，或手动建档开始你的个人记录。</p>
        {emptyActions}
      </div>
    );
  }

  const archived = items.filter(row => row.archived);
  const shelf = items.filter(row => !row.archived);
  const matches = (row: Row) => !query || [row.title, row.version_hint, row.latest_note].some(value => value?.toLowerCase().includes(query));
  const works = (filter === 'archived' ? archived : shelf).filter(matches);
  const [wanted, open, completed] = categoryTerms[category].states;
  const labels: Record<string, string> = { wanted, open, completed, stopped: '已中止' };
  const finished = items.filter(row => row.completions?.length);
  const filters = [
    ['all', '全部', items.filter(row => !row.archived || row.completions?.length).length],
    ['wanted', wanted, shelf.filter(row => row.outcome === 'wanted').length],
    ['open', open, shelf.filter(row => row.outcome === 'open').length],
    ['completed', completed, finished.length],
    ['archived', '归档', archived.length],
  ] as const;

  const history = filter === 'all' || filter === 'completed' ? finished.filter(matches) : [];
  const passes = history
    .flatMap(row => row.completions.map(pass => ({ row, pass })))
    .sort((left, right) => (right.pass.day ?? '').localeCompare(left.pass.day ?? '') || right.pass.round_id - left.pass.round_id);
  const months = new Map<string, typeof passes>();
  for (const entry of passes) {
    const month = entry.pass.day?.slice(0, 7) ?? '';
    if (!months.has(month)) months.set(month, []);
    months.get(month)!.push(entry);
  }
  if (sort !== 'createdDesc') {
    for (const entries of months.values()) {
      entries.sort((left, right) => compareRows(left.row, right.row, sort)
        || (right.pass.day ?? '').localeCompare(left.pass.day ?? '')
        || right.pass.round_id - left.pass.round_id);
    }
  }

  const visibleIds = new Set<number>();
  const sections = ['wanted', 'open', 'completed', 'stopped']
    .filter(key => filter === 'all' || filter === 'archived' || key === filter)
    .map(key => {
      if (key === 'completed' && filter !== 'archived') passes.forEach(({ row }) => visibleIds.add(row.work_id));
      if (key === 'completed') {
        return filter !== 'archived' && months.size > 0 && (
          <section key={key} className="shelf-section" aria-label={completed}>
            <h2>{completed}</h2>
            {Array.from(months, ([month, entries]) => (
              <div className="shelf-month" key={month}>
                <h3 className="tnum">{month ? `${month.slice(0, 4)} 年 ${Number(month.slice(5))} 月` : '日期未知'}</h3>
                <ul className={`shelf-works shelf-${layout}`}>
                  {entries.map(({ row, pass }) => (
                    <ShelfCard key={pass.round_id} row={row} pass={pass} layout={layout} openWork={openWork} showVersionHint={showVersionHint} showNotePreview={showNotePreview} />
                  ))}
                </ul>
              </div>
            ))}
          </section>
        );
      }
      const group = works.filter(row => row.outcome === key);
      if (sort !== 'createdDesc') group.sort((left, right) => compareRows(left, right, sort));
      group.forEach(row => visibleIds.add(row.work_id));
      return group.length > 0 && (
        <section key={key} className="shelf-section" aria-label={labels[key]}>
          <h2>{labels[key]}</h2>
          <ul className={`shelf-works shelf-${layout}`}>
            {group.map(row => (
              <ShelfCard key={row.work_id} row={row} layout={layout} openWork={openWork} showVersionHint={showVersionHint} showNotePreview={showNotePreview} />
            ))}
          </ul>
        </section>
      );
    });

  function clearKeyword() {
    updateView({ filter, keyword: '' });
    input.current?.focus();
  }

  return (
    <div className="collection-shelf" data-density={density}>
      <div className="shelf-filters">
        <div role="group" aria-label="收藏状态" className="status-tabs">
          {filters.map(([key, label, count]) => (
            <button
              key={key}
              type="button"
              className="status-pill"
              aria-pressed={filter === key}
              onClick={() => updateView({ filter: key, keyword })}
            >
              <span>{label}</span>
              <span className="count tnum">{count}</span>
            </button>
          ))}
        </div>
        {!isAndroid && (
          <div className="shelf-find">
            <Icon name="search" size={15} strokeWidth={1.75} />
            <Input
              ref={input}
              aria-label="筛选本机收藏"
              aria-keyshortcuts="Control+f Meta+f"
              enterKeyHint="search"
              placeholder="筛选标题、版本或感想"
              value={keyword}
              onChange={event => updateView({ filter, keyword: event.target.value })}
              onKeyDown={event => {
                if (event.nativeEvent.isComposing) return;
                if (event.key === 'Escape' && keyword) clearKeyword();
                if (event.key === 'Enter' && query) {
                  event.preventDefault();
                  event.currentTarget.closest('main')?.querySelector<HTMLButtonElement>('.shelf-card')?.click();
                }
              }}
            />
            {keyword ? (
              <Button variant="ghost" size="xs" onClick={clearKeyword}>清空</Button>
            ) : (
              <kbd aria-hidden="true">Ctrl F</kbd>
            )}
          </div>
        )}
      </div>
      {query && <p className="match-count tnum" role="status">匹配 {visibleIds.size} 部作品</p>}
      {sections}
      {!sections.some(Boolean) && (
        <div className="shelf-empty">
          {query ? (
            <>
              <h2>当前筛选下没有匹配的作品</h2>
              <p className="shelf-empty-hint">可以清空筛选查看全部本机收藏，或去数据源查找「{keyword.trim()}」。</p>
              <div className="shelf-empty-actions">
                <Button variant="outline" onClick={() => searchElsewhere(keyword.trim())}>去数据源搜索</Button>
                <Button
                  variant="link"
                  onClick={() => {
                    if (onClearSearch) {
                      onClearSearch();
                    } else {
                      updateView({ filter: 'all', keyword: '' });
                      input.current?.focus();
                    }
                  }}
                >
                  清空筛选
                </Button>
              </div>
            </>
          ) : filter !== 'all' ? (
            <>
              <h2>还没有{filters.find(([key]) => key === filter)?.[1]}的作品</h2>
              <p className="shelf-empty-hint">切换回全部状态即可浏览当前类别中的所有记录。</p>
              <div className="shelf-empty-actions">
                <Button variant="link" onClick={() => updateView({ filter: 'all', keyword })}>查看全部收藏</Button>
              </div>
            </>
          ) : (
            <>
              <h2>收藏的{categories[category]}均已归档</h2>
              <p className="shelf-empty-hint">归档作品保留完整历史与感想，可随时在归档视图中查看或恢复。</p>
              <div className="shelf-empty-actions">
                <Button variant="link" onClick={() => updateView({ filter: 'archived', keyword })}>查看归档</Button>
              </div>
            </>
          )}
        </div>
      )}
    </div>
  );
});
