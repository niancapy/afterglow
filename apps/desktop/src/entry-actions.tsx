import { useId } from 'react';
import { Icon } from './components/ui/icon';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { quantity } from './quantity';
import type { Row } from './work-dialog';

export function PositionEditor({row, busy, autoFocus = false, value, setValue, save}: {
  row: Row; busy: boolean; autoFocus?: boolean; value: string; setValue: (position: string) => void; save: (position: string) => void;
}) {
  const errorId = useId();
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
    <label className="entry-stepper-label" htmlFor={`${errorId}-position`}>累计到</label>
    <div className="entry-stepper-control">
      <Button type="button" variant="ghost" size="icon" aria-label="减少进度" title="减少进度" disabled={busy || current === saved} onClick={() => adjust(-step)}><Icon name="minus" size={16}/></Button>
      <Input id={`${errorId}-position`} autoFocus={autoFocus} data-autofocus={autoFocus || undefined} className="tnum" aria-label={`累计到（${row.unit}）`} inputMode={fractional ? 'decimal' : 'numeric'} value={value} disabled={busy}
        aria-invalid={invalid} aria-describedby={invalid ? errorId : undefined} onFocus={event => event.target.select()} onChange={event => setValue(event.target.value)}/>
      <Button type="button" variant="ghost" size="icon" aria-label="增加进度" title="增加进度" disabled={busy || (target !== null && current === target)} onClick={() => adjust(step)}><Icon name="plus" size={16}/></Button>
    </div>
    <span className="entry-unit tnum">{row.target_scaled && `/ ${quantity(row.target_scaled)} `}{row.unit}</span>
    <Button className="entry-stepper-submit" size="icon" aria-label="确认进度" title="确认进度" disabled={busy || invalid || current === saved}><Icon name="check" size={16}/></Button>
    {invalid && <small role="status" id={errorId}>请填写{fractional ? '最多一位小数的数值' : '整数'}，范围为 {quantity(row.position_scaled)}{row.target_scaled ? ` 至 ${quantity(row.target_scaled)}` : ' 及以上'}。</small>}
  </form>;
}
