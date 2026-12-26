import type { ReactNode } from 'react';
import { ListGroup, ListRow } from '../components/ui/list-group';
import { SegmentedControl } from '../components/ui/segmented-control';
import { Select } from '../components/ui/select';
import { Switch } from '../components/ui/switch';
import { isAndroid } from '../platform';
import {
  applyTheme,
  type DefaultCategory,
  type Preferences,
  type ThemeMode,
  type TimeZone,
} from '../settings-types';

export const themeLabels: Record<ThemeMode, string> = {
  system: '跟随系统',
  light: '浅色纸页',
  dark: '深色灯影',
};

const themeOptions: readonly { value: ThemeMode; label: string }[] = [
  { value: 'system', label: '跟随系统' },
  { value: 'light', label: '浅色纸页' },
  { value: 'dark', label: '深色灯影' },
];

export function GeneralSettingsSubpage({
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
    <fieldset disabled={saving} aria-label="通用与外观" className="settings-groups">
      <ListGroup title="外观主题" headerAction={<span className="settings-hint">即改即存</span>}>
        <ListRow className="settings-row-stack">
          <div className="grid gap-1">
            <span className="font-medium text-foreground">界面外观</span>
            <span className="settings-hint">在温润暖纸与灯影暖炭之间切换，或跟随系统外观。</span>
          </div>
          <SegmentedControl
            ariaLabel="外观主题"
            className="w-full"
            options={themeOptions}
            value={value.theme}
            disabled={saving}
            onValueChange={nextTheme => {
              applyTheme(nextTheme);
              void save({ theme: nextTheme }, '外观主题');
            }}
          />
        </ListRow>
      </ListGroup>

      <ListGroup title="启动与区域" headerAction={<span className="settings-hint">即改即存</span>}>
        <ListRow>
          <label className="settings-field">
            默认启动分类
            <Select
              value={value.defaultCategory}
              wrapperClassName="justify-self-end max-w-64"
              onChange={event => void save({ defaultCategory: event.target.value as DefaultCategory }, '默认启动分类')}
            >
              <option value="book">书籍</option>
              <option value="screen">影视</option>
              <option value="game">游戏</option>
              <option value="last">上次浏览</option>
            </Select>
          </label>
        </ListRow>
        <ListRow>
          <label className="settings-field">
            时区
            <Select
              value={value.timeZone}
              wrapperClassName="justify-self-end max-w-64"
              onChange={event => void save({ timeZone: event.target.value as TimeZone }, '时区')}
            >
              <option value="Asia/Shanghai">上海（Asia/Shanghai）</option>
              <option value="UTC">协调世界时（UTC）</option>
              <option value="Asia/Tokyo">东京（Asia/Tokyo）</option>
            </Select>
          </label>
        </ListRow>
        {!isAndroid && (
          <ListRow
            title="记住侧栏折叠状态"
            description="重新打开应用时恢复上次的侧栏展开或收起状态。"
            trailing={
              <Switch
                aria-label="记住侧栏折叠状态"
                checked={value.rememberSidebar}
                disabled={saving}
                onCheckedChange={checked => void save({ rememberSidebar: checked }, '侧栏偏好')}
              />
            }
          />
        )}
      </ListGroup>

      {feedback}

      {!isAndroid && (
        <ListGroup>
          <ListRow>
            <details className="w-full">
              <summary>手动编辑本机设置</summary>
              <p className="settings-hint mt-2">
                在 Windows「文档」中编辑 <code>Afterglow\settings.json</code>。重启后读取修改，省略的项使用默认设置。
              </p>
            </details>
          </ListRow>
        </ListGroup>
      )}
    </fieldset>
  );
}
