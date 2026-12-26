import { useMemo, useState } from 'react';
import { Button } from '../components/ui/button';
import { Icon } from '../components/ui/icon';
import { SegmentedControl } from '../components/ui/segmented-control';
import { Select } from '../components/ui/select';
import { Dialog } from '../dialog';
import type {
  CsvPreview,
  CsvResolution,
  ExternalCategory,
  ExternalDecision,
  ExternalImportPreview,
  ExternalImportSelection,
  ExternalPreviewRow,
  ExternalWorkState,
} from '../import-export-contract';

const categoryLabels: Record<ExternalCategory, string> = {
  book: '书籍',
  screen: '影视',
  game: '游戏',
};

const stateLabels: Record<ExternalCategory, Record<ExternalWorkState, string>> = {
  book: { wanted: '想读', active: '在读', completed: '已读' },
  screen: { wanted: '想看', active: '在看', completed: '看过' },
  game: { wanted: '想玩', active: '在玩', completed: '玩过' },
};

const resultLabels: Record<ExternalPreviewRow['result'], string> = {
  added: '新增',
  updated: '更新',
  unchanged: '未变更',
  conflict: '冲突',
  skipped: '跳过',
};

function decisionLabel(decision: ExternalDecision, row: ExternalPreviewRow): string {
  switch (decision) {
    case 'apply':
      return row.result === 'added' ? '导入新作' : '合并写入';
    case 'advance':
      return '推进进度';
    case 'metadata-only':
      return '仅补资料';
    case 'skip':
      return '跳过';
  }
}

function formatState(category: ExternalCategory | null, state: ExternalWorkState | null): string | null {
  if (!state) return null;
  const cat = category ?? 'book';
  return stateLabels[cat][state];
}

export function CsvImportPreviewDialog({
  preview,
  busy,
  resolve,
}: {
  preview: CsvPreview;
  busy: boolean;
  resolve: (resolution: CsvResolution) => void;
}) {
  const [choices, setChoices] = useState<Record<string, string>>(() =>
    Object.fromEntries(preview.decisions.map(decision => [decision.id, decision.defaultChoiceId]))
  );

  const unresolved = preview.decisions.filter(decision => !choices[decision.id]).length;
  const cancel = () => {
    if (!busy) resolve({ action: 'cancel' });
  };

  return (
    <Dialog title="确认 CSV 导入" close={cancel}>
      <fieldset disabled={busy} aria-busy={busy} className="import-preview">
        <div className="import-summary-strip tnum" role="status">
          <span>共 {preview.total} 条</span>
          <span>新增 {preview.added}</span>
          <span>更新 {preview.updated}</span>
          <span>一致跳过 {preview.identical}</span>
          <span>跳过 {preview.skipped}</span>
          {preview.pending > 0 && (
            <span className="import-summary-accent">待决定 {preview.pending}</span>
          )}
        </div>

        {preview.warnings.length > 0 && (
          <details className="import-warnings">
            <summary>查看 {preview.warnings.length} 条解析提醒</summary>
            <ul className="import-warning-list tnum">
              {preview.warnings.map((issue, index) => (
                <li key={`${issue.row}-${issue.code}-${index}`}>
                  第 {issue.row} 行{issue.column ? `（${issue.column}）` : ''}：{issue.message}
                </li>
              ))}
            </ul>
          </details>
        )}

        {preview.decisions.length > 0 ? (
          <div className="import-decision-list">
            {preview.decisions.map(decision => (
              <fieldset key={decision.id} className="import-decision-card">
                <legend className="tnum">
                  第 {decision.row} 行 · {decision.title}
                </legend>
                <p className="settings-hint">{decision.reason}</p>
                <div className="import-decision-choices">
                  {decision.choices.map(choice => (
                    <label key={choice.id} className="import-radio-pill">
                      <input
                        type="radio"
                        name={`csv-decision-${decision.id}`}
                        value={choice.id}
                        checked={choices[decision.id] === choice.id}
                        onChange={() => setChoices(current => ({ ...current, [decision.id]: choice.id }))}
                      />
                      <span>{choice.label}</span>
                    </label>
                  ))}
                </div>
              </fieldset>
            ))}
          </div>
        ) : (
          <p className="settings-hint">
            未发现需要额外决定的条目，确认后将按上述统计写入本机个人库。
          </p>
        )}

        <div className="settings-actions merge-actions">
          <span role="status">
            {busy
              ? '正在导入 CSV…'
              : unresolved > 0
                ? `还有 ${unresolved} 项待选择`
                : null}
          </span>
          <Button type="button" variant="ghost" onClick={cancel}>
            取消
          </Button>
          <Button
            type="button"
            disabled={unresolved > 0}
            onClick={() => resolve({ action: 'apply', choices })}
          >
            确认导入
          </Button>
        </div>
      </fieldset>
    </Dialog>
  );
}

type RowFilter = 'all' | 'actionable' | 'conflict' | 'unchanged';

export function ExternalImportPreviewDialog({
  preview,
  busy,
  onCancel,
  onConfirm,
  onSwitchToCsv,
}: {
  preview: ExternalImportPreview;
  busy: boolean;
  onCancel: () => void;
  onConfirm: (selections: ExternalImportSelection[], acceptPartial: boolean) => void;
  onSwitchToCsv?: () => void;
}) {
  const [decisions, setDecisions] = useState<Record<string, ExternalDecision>>(() =>
    Object.fromEntries(preview.rows.map(row => [row.rowId, row.defaultDecision]))
  );
  const [filter, setFilter] = useState<RowFilter>('all');

  const sourceTitle = preview.source === 'weread' ? '微信读书书架同步预览' : '豆瓣公开记录同步预览';

  const filterOptions = useMemo(() => {
    const actionableCount = preview.rows.filter(
      row => row.result === 'added' || row.result === 'updated' || row.result === 'conflict'
    ).length;
    const conflictCount = preview.rows.filter(row => row.result === 'conflict').length;
    const unchangedCount = preview.rows.filter(
      row => row.result === 'unchanged' || row.result === 'skipped'
    ).length;
    return [
      { value: 'all' as const, label: `全部 (${preview.rows.length})` },
      { value: 'actionable' as const, label: `变更 (${actionableCount})` },
      ...(conflictCount > 0 ? [{ value: 'conflict' as const, label: `冲突 (${conflictCount})` }] : []),
      { value: 'unchanged' as const, label: `跳过 (${unchangedCount})` },
    ];
  }, [preview.rows]);

  const visibleRows = useMemo(() => {
    switch (filter) {
      case 'actionable':
        return preview.rows.filter(
          row => row.result === 'added' || row.result === 'updated' || row.result === 'conflict'
        );
      case 'conflict':
        return preview.rows.filter(row => row.result === 'conflict');
      case 'unchanged':
        return preview.rows.filter(row => row.result === 'unchanged' || row.result === 'skipped');
      default:
        return preview.rows;
    }
  }, [filter, preview.rows]);

  const writeCount = useMemo(
    () => preview.rows.filter(row => (decisions[row.rowId] ?? row.defaultDecision) !== 'skip').length,
    [decisions, preview.rows]
  );

  function resetDefaults() {
    setDecisions(Object.fromEntries(preview.rows.map(row => [row.rowId, row.defaultDecision])));
  }

  function skipAllConflicts() {
    setDecisions(current => {
      const next = { ...current };
      for (const row of preview.rows) {
        if (row.result === 'conflict' && row.allowed.includes('skip')) {
          next[row.rowId] = 'skip';
        }
      }
      return next;
    });
  }

  function submit() {
    const selections: ExternalImportSelection[] = preview.rows.map(row => ({
      rowId: row.rowId,
      decision: decisions[row.rowId] ?? row.defaultDecision,
    }));
    onConfirm(selections, preview.partial);
  }

  const cancel = () => {
    if (!busy) onCancel();
  };

  return (
    <Dialog title={sourceTitle} close={cancel}>
      <fieldset disabled={busy} aria-busy={busy} className="import-preview">
        <div className="import-summary-strip tnum" role="status">
          <span>新增 {preview.counts.added}</span>
          <span>更新 {preview.counts.updated}</span>
          <span>未变更 {preview.counts.unchanged}</span>
          {preview.counts.conflicts > 0 && (
            <span className="import-summary-accent">冲突 {preview.counts.conflicts}</span>
          )}
          <span>跳过 {preview.counts.skipped}</span>
          {preview.counts.duplicates > 0 && <span>去重 {preview.counts.duplicates}</span>}
        </div>

        {preview.partial && (
          <div className="import-partial-banner" role="status">
            <Icon name="alert-circle" size={16} />
            <div className="grid gap-1.5 min-w-0 flex-1">
              <p className="font-medium text-foreground">
                {preview.source === 'douban'
                  ? '部分豆瓣页面受限（如 403 或限流），已保留当前拉取到的记录。'
                  : '部分书架或阅读进度拉取未完成，已保留当前获取到的记录。'}
              </p>
              <p className="settings-hint">
                {preview.source === 'douban'
                  ? '你可以直接确认合并以下已拉取条目，或改用「本地 CSV 导入」导入完整的导出档案。'
                  : '你可以直接确认合并已获取条目，或稍后重试完整拉取。'}
              </p>
              {preview.source === 'douban' && onSwitchToCsv && (
                <div>
                  <Button type="button" variant="outline" size="sm" onClick={onSwitchToCsv}>
                    改用本地 CSV 导入
                  </Button>
                </div>
              )}
            </div>
          </div>
        )}

        {preview.warnings.length > 0 && (
          <details className="import-warnings">
            <summary>查看 {preview.warnings.length} 条同步提醒</summary>
            <ul className="import-warning-list">
              {preview.warnings.map((warning, index) => (
                <li key={`${index}-${warning}`}>{warning}</li>
              ))}
            </ul>
          </details>
        )}

        <div className="import-toolbar">
          <SegmentedControl
            ariaLabel="预览条目筛选"
            size="sm"
            options={filterOptions}
            value={filter}
            disabled={busy}
            onValueChange={setFilter}
          />
          {preview.counts.conflicts > 0 && (
            <div className="flex flex-wrap gap-1.5">
              <Button type="button" variant="ghost" size="xs" onClick={skipAllConflicts}>
                冲突全部跳过
              </Button>
              <Button type="button" variant="ghost" size="xs" onClick={resetDefaults}>
                恢复默认
              </Button>
            </div>
          )}
        </div>

        {visibleRows.length === 0 ? (
          <p className="settings-hint py-4 text-center">当前筛选下没有条目。</p>
        ) : (
          <div className="import-row-list">
            {visibleRows.map(row => {
              const selected = decisions[row.rowId] ?? row.defaultDecision;
              const beforeLabel = formatState(row.category, row.before);
              const afterLabel = formatState(row.category, row.after);
              const showStateDiff =
                (beforeLabel || afterLabel) && beforeLabel !== afterLabel;
              const showPercentDiff =
                (row.beforePercent !== null || row.afterPercent !== null) &&
                row.beforePercent !== row.afterPercent;

              return (
                <div key={row.rowId} className="import-row-item" data-result={row.result}>
                  <div className="grid min-w-0 flex-1 gap-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      {row.category && (
                        <span className="import-tag">{categoryLabels[row.category]}</span>
                      )}
                      <span className="import-result-tag" data-result={row.result}>
                        {resultLabels[row.result]}
                      </span>
                      <strong className="truncate font-medium text-foreground">{row.title}</strong>
                    </div>

                    {row.subtitle && <p className="settings-hint truncate">{row.subtitle}</p>}

                    <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 settings-hint tnum">
                      {showStateDiff && (
                        <span>
                          状态：{beforeLabel ?? '未收藏'} → {afterLabel ?? '保持'}
                        </span>
                      )}
                      {showPercentDiff && (
                        <span>
                          进度：{row.beforePercent !== null ? `${row.beforePercent}%` : '—'} →{' '}
                          {row.afterPercent !== null ? `${row.afterPercent}%` : '—'}
                        </span>
                      )}
                      {!showPercentDiff && row.afterPercent !== null && (
                        <span>进度：{row.afterPercent}%</span>
                      )}
                      {row.markedOn && <span>日期：{row.markedOn}</span>}
                    </div>

                    {row.changes.length > 0 && (
                      <p className="settings-hint">{row.changes.join(' · ')}</p>
                    )}
                    {row.reasons.length > 0 && (
                      <p className="settings-hint text-[color:var(--semantic-warning)]">
                        {row.reasons.join('；')}
                      </p>
                    )}
                  </div>

                  <div className="import-row-control">
                    {row.allowed.length > 1 ? (
                      <Select
                        size="sm"
                        aria-label={`${row.title} 处理方式`}
                        value={selected}
                        wrapperClassName="w-32"
                        onChange={event =>
                          setDecisions(current => ({
                            ...current,
                            [row.rowId]: event.target.value as ExternalDecision,
                          }))
                        }
                      >
                        {row.allowed.map(option => (
                          <option key={option} value={option}>
                            {decisionLabel(option, row)}
                          </option>
                        ))}
                      </Select>
                    ) : (
                      <span className="settings-hint">
                        {decisionLabel(row.allowed[0] ?? row.defaultDecision, row)}
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}

        <div className="settings-actions merge-actions">
          <span role="status" className="tnum">
            {busy ? '正在合并入库…' : `预计写入 ${writeCount} 部`}
          </span>
          <Button type="button" variant="ghost" onClick={cancel}>
            取消
          </Button>
          <Button type="button" disabled={writeCount === 0} onClick={submit}>
            确认合并入库
          </Button>
        </div>
      </fieldset>
    </Dialog>
  );
}
