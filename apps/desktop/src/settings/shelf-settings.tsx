import type { ReactNode } from 'react';
import { Icon } from '../components/ui/icon';
import { ListGroup, ListRow } from '../components/ui/list-group';
import { SegmentedControl } from '../components/ui/segmented-control';
import { Select } from '../components/ui/select';
import { Switch } from '../components/ui/switch';
import {
  layouts,
  type Layout,
  type Preferences,
  type ShelfDensity,
  type ShelfSort,
} from '../settings-types';

const layoutChoices = [
  ['compact', 'layout-compact', '每行显示标题、版本和进度'],
  ['grid4', 'layout-grid-lg', '放大封面，便于辨认版本'],
  ['grid5', 'layout-grid-sm', '每行展示更多封面'],
  ['detail', 'layout-detail', '在列表中预览最近的感想'],
] as const;

const densityOptions: readonly { value: ShelfDensity; label: string }[] = [
  { value: 'comfortable', label: '舒展' },
  { value: 'compact', label: '紧凑' },
];

export function ShelfSettingsSubpage({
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
    <fieldset disabled={saving} aria-label="视图与书架" className="settings-groups">
      <ListGroup
        role="group"
        aria-label="我的收藏布局"
        title="我的收藏布局"
        headerAction={<span className="settings-hint">即改即存</span>}
      >
        {layoutChoices.map(([layout, icon, description]) => (
          <ListRow key={layout} interactive className="settings-row-flush">
            <label className="settings-choice">
              <Icon name={icon} size={20} />
              <span className="grid flex-1 gap-0.5">
                <span>{layouts[layout]}</span>
                <span className="settings-hint" id={`layout-desc-${layout}`}>
                  {description}
                </span>
              </span>
              <input
                type="radio"
                name="shelf-layout"
                value={layout}
                checked={value.layout === layout}
                aria-label={layouts[layout]}
                aria-describedby={`layout-desc-${layout}`}
                disabled={saving}
                onChange={() => void save({ layout: layout as Layout }, '布局')}
              />
            </label>
          </ListRow>
        ))}
      </ListGroup>

      <ListGroup title="卡片展示与排序" headerAction={<span className="settings-hint">即改即存</span>}>
        <ListRow
          title="卡片信息密度"
          description="调整书架网格间距与列表紧凑度。"
          trailing={
            <SegmentedControl
              ariaLabel="卡片信息密度"
              size="sm"
              options={densityOptions}
              value={value.shelfDensity}
              disabled={saving}
              onValueChange={next => void save({ shelfDensity: next }, '卡片信息密度')}
            />
          }
        />
        <ListRow
          title="显示版本副标题"
          description="在书架卡片中显示作者、出版社、季别等版本线索。"
          trailing={
            <Switch
              aria-label="显示版本副标题"
              checked={value.showVersionHint}
              disabled={saving}
              onCheckedChange={checked => void save({ showVersionHint: checked }, '版本副标题')}
            />
          }
        />
        <ListRow
          title="卡片预览最近感想"
          description="在网格与详细列表中预览一行最近写下的感想。"
          trailing={
            <Switch
              aria-label="卡片预览最近感想"
              checked={value.showNotePreview}
              disabled={saving}
              onCheckedChange={checked => void save({ showNotePreview: checked }, '感想预览')}
            />
          }
        />
        <ListRow>
          <label className="settings-field">
            默认排序方式
            <Select
              value={value.shelfSort}
              wrapperClassName="justify-self-end max-w-64"
              onChange={event => void save({ shelfSort: event.target.value as ShelfSort }, '默认排序')}
            >
              <option value="createdDesc">最近加入</option>
              <option value="updatedDesc">最近记录</option>
              <option value="titleAsc">标题排序</option>
            </Select>
          </label>
        </ListRow>
      </ListGroup>

      {feedback}
    </fieldset>
  );
}
