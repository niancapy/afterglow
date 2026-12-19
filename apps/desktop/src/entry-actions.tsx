import { useState } from 'react';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { quantity } from './quantity';
import type { Row } from './work-dialog';

const paths = {
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  note: 'M9 18v-1.5c0-2.5-3-3.3-3-7a6 6 0 0 1 12 0c0 3.7-3 4.5-3 7V18z M10 21h4',
  minus: 'M5 12h14', plus: 'M5 12h14M12 5v14', check: 'm4 12 5 5L20 6',
};
export function ActionIcon({name}: {name: keyof typeof paths}) {
  return <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={name === 'more' ? 4 : 1.8} strokeLinecap="round" strokeLinejoin="round"><path d={paths[name]}/></svg>;
}

export function PositionEditor({row, busy, save}: {row: Row; busy: boolean; save: (position: string) => void}) {
  const [value, setValue] = useState(quantity(row.position_scaled));
  const saved = BigInt(row.position_scaled);
  const target = row.target_scaled ? BigInt(row.target_scaled) : null;
  const fractional = row.category === 'game' && ['小时','分钟','秒'].includes(row.unit ?? '');
  const step = fractional ? 1n : 10n;
  const parts = /^(\d{1,18})(?:\.(\d))?$/.exec(value);
  const current = parts && (fractional || !Number(parts[2])) ? BigInt(parts[1]) * 10n + BigInt(parts[2] || 0) : null;
  const invalid = current === null || current < saved || (target !== null && current > target);
  function adjust(delta: bigint) {
    let next = (current ?? saved) + delta;
    if (next < saved) next = saved;
    if (target !== null && next > target) next = target;
    setValue(quantity(next.toString()));
  }
  return <form className="entry-stepper" onSubmit={event => {event.preventDefault(); if (!busy && !invalid && current !== saved) save(value);}}>
    <label>累计到<Input aria-label={`累计到（${row.unit}）`} inputMode={fractional ? 'decimal' : 'numeric'} value={value} disabled={busy}
      aria-invalid={invalid} onFocus={event => event.target.select()} onChange={event => setValue(event.target.value)}/></label>
    <span className="entry-unit">{row.target_scaled && `/ ${quantity(row.target_scaled)} `}{row.unit}</span>
    <Button type="button" variant="ghost" size="icon" aria-label="减少进度" disabled={busy || current === saved} onClick={() => adjust(-step)}><ActionIcon name="minus"/></Button>
    <Button type="button" variant="ghost" size="icon" aria-label="增加进度" disabled={busy || (target !== null && current === target)} onClick={() => adjust(step)}><ActionIcon name="plus"/></Button>
    <Button size="icon" aria-label="确认进度" title="确认进度" disabled={busy || invalid || current === saved}><ActionIcon name="check"/></Button>
    {invalid && <small role="status">请填写{fractional ? '最多一位小数的数值' : '整数'}，范围为 {quantity(row.position_scaled)}{row.target_scaled ? ` 至 ${quantity(row.target_scaled)}` : ' 及以上'}。</small>}
  </form>;
}
