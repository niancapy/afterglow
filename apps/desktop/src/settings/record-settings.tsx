import type { ReactNode } from 'react';
import { ListGroup, ListRow } from '../components/ui/list-group';
import { SegmentedControl } from '../components/ui/segmented-control';
import { Select } from '../components/ui/select';
import type {
  DefaultProgressMode,
  Preferences,
  StatsDefaultCategory,
  WeekStart,
} from '../settings-types';

const progressModes: readonly { value: DefaultProgressMode; title: string; description: string }[] = [
  {
    value: 'ask',
    title: '手动开启',
    description: '开始阅读或观看后，由你决定是否开启进度追踪。',
  },
  {
    value: 'ongoing',
    title: '预选持续记录',
    description: '开始阅读或观看时默认预选「持续记录」表单，确认保存后生效。',
  },
];

const weekStartOptions: readonly { value: WeekStart; label: string }[] = [
  { value: 'monday', label: '周一' },
  { value: 'sunday', label: '周日' },
];

export function RecordSettingsSubpage({
  value,
  saving,
  save,
  feedback,
}: {
  value: Preferences;
  saving: boolean;
  save: (next: Partial<Preferences>, label: string) => Promise<void>;
  feedback?: ReactNode;
}) {
  return (
    <fieldset disabled={saving} aria-label="记录与统计" className="settings-groups">
      <ListGroup
        role="group"
        aria-label="默认进度追踪模式"
        title="默认进度追踪模式"
        headerAction={<span className="settings-hint">即改即存</span>}
      >
        {progressModes.map(mode => (
          <ListRow key={mode.value} interactive className="settings-row-flush">
            <label className="settings-choice">
              <span className="grid flex-1 gap-0.5">
                <span>{mode.title}</span>
                <span className="settings-hint" id={`progress-mode-${mode.value}`}>
                  {mode.description}
                </span>
              </span>
              <input
                type="radio"
                name="default-progress-mode"
                value={mode.value}
                checked={value.defaultProgressMode === mode.value}
                aria-label={mode.title}
                aria-describedby={`progress-mode-${mode.value}`}
                disabled={saving}
                onChange={() => void save({ defaultProgressMode: mode.value }, '进度追踪模式')}
              />
            </label>
          </ListRow>
        ))}
      </ListGroup>

      <ListGroup title="统计与日历" headerAction={<span className="settings-hint">即改即存</span>}>
        <ListRow
          title="日历周起始日"
          description="同时应用于桌面活动热力图与移动端月历首列。"
          trailing={
            <SegmentedControl
              ariaLabel="日历周起始日"
              size="sm"
              options={weekStartOptions}
              value={value.weekStart}
              disabled={saving}
              onValueChange={next => void save({ weekStart: next }, '周起始日')}
            />
          }
        />
        <ListRow>
          <label className="settings-field">
            统计默认类别
            <Select
              value={value.statsDefaultCategory}
              wrapperClassName="justify-self-end max-w-64"
              onChange={event => void save({ statsDefaultCategory: event.target.value as StatsDefaultCategory }, '统计默认类别')}
            >
              <option value="all">全部</option>
              <option value="book">书籍</option>
              <option value="screen">影视</option>
              <option value="game">游戏</option>
            </Select>
          </label>
        </ListRow>
      </ListGroup>

      {feedback}
    </fieldset>
  );
}
