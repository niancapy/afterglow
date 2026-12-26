import { useRef, useState, type FormEvent } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { Select } from './components/ui/select';
import { GroupedCard, GroupedRow } from './components/ui/grouped-card';
import { cancelEditor, revealDialogError } from './dialog';
import { isAndroid } from './platform';

export const fieldStyle = 'h-9 min-w-0 rounded-[var(--radius-sm)] border border-[var(--border-input)] bg-[var(--surface-control)] px-3 text-[length:var(--text-callout)] font-medium text-foreground shadow-[var(--shadow-control)] outline-none hover:bg-[var(--surface-control-hover)] focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/25';

export const categories = { book: '书籍', screen: '影视', game: '游戏' };
export type Category = keyof typeof categories;
export const categoryTerms = {
  book: { collection: '书架', states: ['想读', '在读', '已读'], activity: '阅读', defaultUnit: '章', ordinalUnits: ['章', '节', '页', '卷', '册', '回'], progressVerb: '读完' },
  screen: { collection: '片单', states: ['想看', '在看', '已看'], activity: '观看', defaultUnit: '集', ordinalUnits: ['集', '季', '话'], progressVerb: '看完' },
  game: { collection: '游戏库', states: ['想玩', '在玩', '玩过'], activity: '游玩', defaultUnit: '小时', ordinalUnits: ['关'], progressVerb: '完成' },
} satisfies Record<Category, {collection: string; states: [string, string, string]; activity: string; defaultUnit: string; ordinalUnits: string[]; progressVerb: string}>;

function TimeField({ name, label }: { name: string; label: string }) {
  const [mode, setMode] = useState('now');
  return <GroupedRow>
    <fieldset className="collect-time">
      <legend>{label}</legend>
      <Select aria-label={`${label}精度`} name={name} value={mode} onChange={event => setMode(event.target.value)}>
        <option value="now">提交时刻</option><option value="instant">指定时刻（本机时间）</option>
        <option value="date">仅上海日期</option><option value="unknown">未知</option>
      </Select>
      {(mode === 'instant' || mode === 'date') && <Input key={mode} className="tnum" aria-label={label}
        name={`${name}-value`} required type={mode === 'date' ? 'date' : 'datetime-local'} step={mode === 'instant' ? '0.001' : undefined}/>}
    </fieldset>
  </GroupedRow>;
}

function timeValue(data: FormData, name: string, now: number) {
  const value = String(data.get(`${name}-value`));
  switch (data.get(name)) {
    case 'unknown': return 'unknown';
    case 'date': return { date: value };
    case 'instant': return { instant: new Date(value).getTime() };
    default: return { instant: now };
  }
}

export function CollectForm({ initial, initialTitle, saved, cancel }: {
  initial: Category; initialTitle?: string; saved: (category: Category) => void; cancel: () => void;
}) {
  const [category, setCategory] = useState(initial);
  const [state, setState] = useState('wanted');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [requestId] = useState(() => crypto.randomUUID());
  const title = useRef<HTMLInputElement>(null);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const data = new FormData(event.currentTarget);
    const now = Date.now();
    const start = timeValue(data, 'start', now);
    const initialState = state === 'completed' ? { completed: { start, finish: timeValue(data, 'finish', now) } }
      : state === 'active' ? { active: { start } } : 'wanted';
    setBusy(true);
    setError('');
    try {
      await invoke('collect', { requestId, category, title: title.current?.value, state: initialState });
      saved(category);
    } catch (reason) { setError(String(reason)); setBusy(false); }
  }
  return <form className="collect-form" onSubmit={submit} aria-label="手动收藏" aria-busy={busy}
    data-draft={category !== initial || state !== 'wanted' ? '手动收藏' : undefined}>
    <fieldset disabled={busy} className="grid gap-4">
      <GroupedCard>
        <GroupedRow>
          <label>标题
            <Input data-autofocus data-draft="手动收藏" ref={title} defaultValue={initialTitle} required placeholder="输入作品名称"/>
          </label>
        </GroupedRow>
        <div className="collect-pair-grid">
          <GroupedRow>
            <label>类别
              <Select value={category} onChange={event => setCategory(event.target.value as Category)}>
                {Object.entries(categories).map(([key, text]) => <option key={key} value={key}>{text}</option>)}
              </Select>
            </label>
          </GroupedRow>
          <GroupedRow>
            <label>状态
              <Select value={state} onChange={event => setState(event.target.value)}>
                {['wanted', 'active', 'completed'].map((value, index) => <option key={value} value={value}>{categoryTerms[category].states[index]}</option>)}
              </Select>
            </label>
          </GroupedRow>
        </div>
      </GroupedCard>
      {state !== 'wanted' && <GroupedCard>
        <TimeField name="start" label="开始时间"/>
        {state === 'completed' && <TimeField name="finish" label="完成时间"/>}
      </GroupedCard>}
      {error && <p role="alert" ref={revealDialogError} className="text-[length:var(--text-footnote)] text-destructive">{error}</p>}
      <div className="dialog-actions flex justify-end gap-2">
        <Button type="button" variant="ghost" onClick={isAndroid ? cancelEditor : cancel}>取消</Button>
        <Button>保存收藏</Button>
      </div>
    </fieldset></form>;
}
