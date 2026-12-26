import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { Icon } from './components/ui/icon';
import { ListGroup, ListLinkRow, type ListValueTone } from './components/ui/list-group';
import { PageHeader } from './components/ui/page-header';
import { revealDialogError } from './dialog';
import { isAndroid } from './platform';
import type { CredentialStatus, StoredCredentialStatus } from './plugin-settings';
import {
  applyTheme,
  defaultPreferences,
  layouts,
  normalizePreferences,
  type DisabledSources,
  type Layout,
  type Preferences,
} from './settings-types';
import { AboutSettingsSubpage } from './settings/about-settings';
import { GeneralSettingsSubpage, themeLabels } from './settings/general-settings';
import { ImportExportSettingsSubpage } from './settings/import-export-settings';
import { ProxySettingsSubpage, proxySummaryLabels } from './settings/proxy-settings';
import { RecordSettingsSubpage } from './settings/record-settings';
import { ShelfSettingsSubpage } from './settings/shelf-settings';
import { UpdatePanel, UpdateSettingsSubpage } from './settings/update-settings';
import { SourceManagement, type Source } from './source-settings';
import { SyncPanel, type useSync } from './sync-settings';
import type { AppUpdate } from './update';
import { version } from '../package.json';
import './settings.css';

export {
  applyTheme,
  defaultPreferences,
  layouts,
  normalizePreferences,
  UpdatePanel,
  type DisabledSources,
  type Layout,
  type Preferences,
};

export async function readSettings(): Promise<Preferences> {
  const raw = await invoke<Partial<Preferences>>('read_settings');
  const prefs = normalizePreferences(raw);
  applyTheme(prefs.theme);
  return prefs;
}

export async function saveSettings(value: Partial<Preferences>): Promise<Preferences> {
  const raw = await invoke<Partial<Preferences>>('save_settings', { value });
  const prefs = normalizePreferences(raw);
  if (value.theme) applyTheme(prefs.theme);
  return prefs;
}

export type SettingsOperation = 'save' | 'backup' | 'import' | null;
type OperationProps = {
  operation: SettingsOperation;
  setOperation: (value: SettingsOperation) => void;
};

export const sections = [
  '通用与外观',
  '视图与书架',
  '记录与统计',
  '数据源管理',
  '导入导出',
  '云同步设置',
  '网络与代理',
  '检查更新',
  '关于余韵',
] as const;

export type SettingsSubpage = (typeof sections)[number];
export type LegacySettingsSection = '布局设置' | '同步设置' | '系统设置';
export type SettingsSection = SettingsSubpage | LegacySettingsSection | null;

function resolveSubpage(section?: SettingsSection): SettingsSubpage | null {
  if (!section || section === '布局设置') return null;
  if (section === '同步设置') return isAndroid ? null : '云同步设置';
  if (section === '系统设置') return '网络与代理';
  if ((sections as readonly string[]).includes(section)) {
    const subpage = section as SettingsSubpage;
    if (isAndroid && subpage === '云同步设置') return null;
    return subpage;
  }
  return null;
}

function getSyncSummary(sync: ReturnType<typeof useSync>): {
  label: string;
  tone: ListValueTone;
  badge: boolean;
} {
  if (!sync.settings?.enabled) {
    return { label: '未开启', tone: 'default', badge: false };
  }
  const phase = sync.busy ? 'running' : sync.status?.phase ?? 'unconfigured';
  switch (phase) {
    case 'ready':
      return { label: '已就绪', tone: 'default', badge: false };
    case 'success':
      return { label: '已同步', tone: 'success', badge: false };
    case 'running':
      return { label: '同步中…', tone: 'ember', badge: false };
    case 'preview':
      return { label: '待确认', tone: 'warning', badge: true };
    case 'error':
      return { label: '同步异常', tone: 'destructive', badge: true };
    case 'disabled':
      return { label: '未开启', tone: 'default', badge: false };
    default:
      return { label: '未配置', tone: 'default', badge: false };
  }
}

function getUpdateSummary(update: AppUpdate): {
  label: string;
  tone: ListValueTone;
  badge: boolean;
  checking: boolean;
} {
  const { state } = update;
  switch (state.status) {
    case 'idle':
      return { label: `v${version}`, tone: 'default', badge: false, checking: false };
    case 'checking':
      return { label: '检查中…', tone: 'default', badge: false, checking: true };
    case 'up-to-date':
      return { label: `已是最新 · v${state.currentVersion}`, tone: 'success', badge: false, checking: false };
    case 'available':
      return { label: `发现 v${state.release.version}`, tone: 'ember', badge: true, checking: false };
    case 'unavailable':
      return { label: `发现 v${state.info.version}`, tone: 'warning', badge: true, checking: false };
    case 'downloading': {
      const pct =
        state.progress && state.progress.total && state.progress.total > 0
          ? Math.floor((state.progress.downloaded / state.progress.total) * 100)
          : null;
      return {
        label: pct !== null ? `下载中 ${pct}%` : '下载中…',
        tone: 'ember',
        badge: true,
        checking: false,
      };
    }
    case 'downloaded':
      return { label: `待安装 v${state.release.version}`, tone: 'ember', badge: true, checking: false };
    case 'installing':
      return { label: '正在安装…', tone: 'ember', badge: true, checking: false };
    case 'download-error':
      return { label: '下载失败', tone: 'destructive', badge: true, checking: false };
    case 'install-error':
      return { label: '安装失败', tone: 'destructive', badge: true, checking: false };
    case 'check-error':
      return { label: '检查失败', tone: 'destructive', badge: false, checking: false };
  }
}

export function Settings({
  value,
  onChange,
  back,
  refresh,
  section,
  setSection,
  sync,
  update,
  operation,
  setOperation,
  resetSignal,
}: OperationProps & {
  value: Preferences;
  onChange: (next: Preferences) => void;
  back: () => void;
  refresh: () => Promise<void>;
  section?: SettingsSection;
  setSection?: (next: SettingsSection) => void;
  sync: ReturnType<typeof useSync>;
  update: AppUpdate;
  resetSignal?: number;
}) {
  const prefs = normalizePreferences(value);
  const saving = operation !== null;
  const navLocked = saving || sync.busy;
  const scrollContainer = useRef<HTMLDivElement>(null);
  const lastControl = useRef<HTMLElement | null>(null);
  const pending = saving || sync.busy || sync.saving;

  const [activeSubpage, setActiveSubpage] = useState<SettingsSubpage | null>(() =>
    resolveSubpage(section)
  );
  const [feedback, setFeedback] = useState<{ error?: string; notice?: string }>({});

  // 数据源首页摘要（静默探测，容错失败）
  const [sourceList, setSourceList] = useState<Source[] | null>(null);
  const [twitchCredStatus, setTwitchCredStatus] = useState<Record<string, CredentialStatus>>({});

  useEffect(() => {
    let active = true;
    invoke<Source[]>('list_sources')
      .then(list => {
        if (!active || !Array.isArray(list)) return;
        setSourceList(list);
        const authSources = list.filter(item => item.auth === 'twitch');
        for (const item of authSources) {
          invoke<StoredCredentialStatus>('plugin_credential_status', { pluginId: item.id })
            .then(status => {
              if (active) {
                setTwitchCredStatus(current => ({ ...current, [item.id]: status }));
              }
            })
            .catch(() => {
              // 静默忽略摘要读取失败，进入数据源管理子页后由 CredentialHeading 完整处理重试
            });
        }
      })
      .catch(() => {
        // 静默忽略首页摘要读取失败
      });
    return () => {
      active = false;
    };
  }, []);

  const handleCredentialStatusChange = useCallback((pluginId: string, status: CredentialStatus) => {
    setTwitchCredStatus(current =>
      current[pluginId] === status ? current : { ...current, [pluginId]: status }
    );
  }, []);

  // 响应外部 section 变更（如桌面右键直达、侧栏同步点、搜索页入口）
  const prevSectionRef = useRef<SettingsSection | undefined>(section);
  useEffect(() => {
    if (section === prevSectionRef.current) return;
    prevSectionRef.current = section;
    setActiveSubpage(resolveSubpage(section));
  }, [section]);

  // 响应外部重置信号（如 Android 点击底部「设置」Tab 返回首页）
  const prevResetRef = useRef<number | undefined>(resetSignal);
  useEffect(() => {
    if (resetSignal === undefined || resetSignal === prevResetRef.current) return;
    prevResetRef.current = resetSignal;
    if (!navLocked) {
      setActiveSubpage(null);
      setSection?.(null);
      if (scrollContainer.current) scrollContainer.current.scrollTop = 0;
    }
  }, [resetSignal, navLocked, setSection]);

  const openSubpage = useCallback(
    (subpage: SettingsSubpage) => {
      if (navLocked) return;
      setActiveSubpage(subpage);
      setSection?.(subpage);
    },
    [navLocked, setSection]
  );

  const goHome = useCallback(() => {
    if (navLocked) return;
    setActiveSubpage(null);
    setSection?.(null);
  }, [navLocked, setSection]);

  useLayoutEffect(() => {
    if (scrollContainer.current) scrollContainer.current.scrollTop = 0;
  }, [activeSubpage]);

  useLayoutEffect(() => {
    // 宿主处理期间禁用的控件会失焦，用户已移到其他控件时保留新焦点。
    if (!pending && document.activeElement === document.body) {
      lastControl.current?.focus({ preventScroll: true });
    }
  }, [pending]);

  useEffect(() => {
    setFeedback({});
  }, [activeSubpage]);

  useEffect(() => {
    if (!feedback.notice) return;
    const timer = setTimeout(() => setFeedback({}), 2500);
    return () => clearTimeout(timer);
  }, [feedback]);

  // 桌面 Escape 两段返回：子页 → 设置首页 → 退出设置（操作进行中严格锁定）
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (
        event.key !== 'Escape' ||
        event.repeat ||
        event.isComposing ||
        event.defaultPrevented ||
        document.querySelector('dialog[open]')
      ) {
        return;
      }
      event.preventDefault();
      if (saving || sync.busy) return;
      if (activeSubpage !== null) goHome();
      else back();
    }
    window.addEventListener('keydown', keydown);
    return () => window.removeEventListener('keydown', keydown);
  }, [activeSubpage, back, goHome, saving, sync.busy]);

  // Android afterglow-back：首次挂载时一次性注册并用 ref 读最新状态，确保始终排在父级监听之前
  const backStateRef = useRef({ activeSubpage, saving, goHome });
  backStateRef.current = { activeSubpage, saving, goHome };
  useEffect(() => {
    if (!isAndroid) return;
    function onBack(event: Event) {
      if (document.querySelector('dialog[open]')) return;
      const current = backStateRef.current;
      if (current.saving) {
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
      }
      if (current.activeSubpage !== null) {
        event.preventDefault();
        event.stopImmediatePropagation();
        current.goHome();
      }
    }
    window.addEventListener('afterglow-back', onBack, { capture: true });
    return () => window.removeEventListener('afterglow-back', onBack, { capture: true });
  }, []);

  async function save(next: Partial<Preferences>, label = '') {
    if (saving) return;
    setOperation('save');
    setFeedback({});
    try {
      const saved = await saveSettings(next);
      onChange(saved);
      if (!next.sourceEnabled) {
        setFeedback({ notice: `${label || '偏好'}设置已保存` });
      }
    } catch (reason) {
      if (next.theme) applyTheme(prefs.theme);
      setFeedback({
        error: next.sourceEnabled
          ? '数据源启停保存失败。草稿已保留，请再次保存。'
          : `保存设置失败：${reason}`,
      });
    } finally {
      setOperation(null);
    }
  }

  async function handleUpdateRowClick() {
    if (navLocked || update.state.status === 'checking') return;
    const status = update.state.status;
    if (status === 'idle' || status === 'up-to-date' || status === 'check-error') {
      const outcome = await update.check({ manual: true });
      const current = backStateRef.current;
      if (!outcome || outcome === 'up-to-date') return;
      if (!scrollContainer.current || current.activeSubpage !== null || current.saving) return;
    }
    openSubpage('检查更新');
  }

  // 计算数据源首页摘要
  const needsTwitchCred = Object.values(twitchCredStatus).some(
    status => status === 'missing' || status === 'corrupt'
  );
  const sourceEnabledSummary = (() => {
    if (needsTwitchCred) {
      return { value: '待配置凭据', tone: 'warning' as ListValueTone, badge: true };
    }
    if (sourceList && sourceList.length > 0) {
      const enabledCount = sourceList.filter(
        source => (prefs.sourceEnabled?.[source.id] ?? true) !== false
      ).length;
      return {
        value: `${enabledCount}/${sourceList.length} 已启用`,
        tone: 'default' as ListValueTone,
        badge: false,
      };
    }
    return { value: undefined, tone: 'default' as ListValueTone, badge: false };
  })();

  const syncSummary = getSyncSummary(sync);
  const updateSummary = getUpdateSummary(update);

  const feedbackNode = feedback.error ? (
    <p role="alert" ref={revealDialogError}>
      {feedback.error}
    </p>
  ) : feedback.notice ? (
    <p role="status">{feedback.notice}</p>
  ) : null;

  return (
    <div
      ref={scrollContainer}
      className="settings-hub"
      onFocusCapture={event => {
        if (!event.target.closest('dialog')) lastControl.current = event.target;
      }}
    >
      <div className="settings-shell">
        {activeSubpage === null ? (
          <>
            <PageHeader
              className="settings-page-header"
              title="设置"
              headingLevel={1}
              trailing={
                !isAndroid ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={navLocked}
                    aria-label="返回之前页面"
                    onClick={back}
                  >
                    <Icon name="chevron-left" size={16} />
                    返回
                  </Button>
                ) : undefined
              }
            />

            <div className="settings-hub-groups" aria-label="设置目录">
              {/* 分组 1：偏好与体验 */}
              <ListGroup aria-label="偏好与体验">
                <ListLinkRow
                  icon="palette"
                  title="通用与外观"
                  value={themeLabels[prefs.theme]}
                  disabled={navLocked}
                  onClick={() => openSubpage('通用与外观')}
                />
                <ListLinkRow
                  icon="grid"
                  title="视图与书架"
                  value={layouts[prefs.layout]}
                  disabled={navLocked}
                  onClick={() => openSubpage('视图与书架')}
                />
                <ListLinkRow
                  icon="calendar"
                  title="记录与统计"
                  value={prefs.weekStart === 'sunday' ? '周日' : '周一'}
                  disabled={navLocked}
                  onClick={() => openSubpage('记录与统计')}
                />
              </ListGroup>

              {/* 分组 2：数据与来源 */}
              <ListGroup aria-label="数据与来源">
                <ListLinkRow
                  icon="sliders"
                  title="数据源管理"
                  value={sourceEnabledSummary.value}
                  valueTone={sourceEnabledSummary.tone}
                  badge={sourceEnabledSummary.badge}
                  disabled={navLocked}
                  onClick={() => openSubpage('数据源管理')}
                />
                <ListLinkRow
                  icon="arrow-left-right"
                  title="导入导出"
                  value="备份 · CSV · 同步"
                  disabled={navLocked}
                  onClick={() => openSubpage('导入导出')}
                />
                {!isAndroid && (
                  <ListLinkRow
                    icon="cloud"
                    title="云同步设置"
                    value={syncSummary.label}
                    valueTone={syncSummary.tone}
                    badge={syncSummary.badge}
                    disabled={navLocked}
                    onClick={() => openSubpage('云同步设置')}
                  />
                )}
              </ListGroup>

              {/* 分组 3：网络与高级 */}
              <ListGroup aria-label="网络与高级">
                <ListLinkRow
                  icon="globe"
                  title="网络与代理"
                  value={proxySummaryLabels[prefs.proxy.mode]}
                  disabled={navLocked}
                  onClick={() => openSubpage('网络与代理')}
                />
              </ListGroup>

              {/* 分组 4：更新与关于 */}
              <ListGroup aria-label="更新与关于">
                <ListLinkRow
                  icon="arrow-up-circle"
                  title="检查更新"
                  value={updateSummary.label}
                  valueTone={updateSummary.tone}
                  badge={updateSummary.badge}
                  trailing={
                    updateSummary.checking ? (
                      <Icon name="refresh" size={14} className="sync-spin" />
                    ) : undefined
                  }
                  disabled={navLocked || updateSummary.checking}
                  onClick={() => void handleUpdateRowClick()}
                />
                <ListLinkRow
                  icon="info"
                  title="关于余韵"
                  disabled={navLocked}
                  onClick={() => openSubpage('关于余韵')}
                />
              </ListGroup>
            </div>
          </>
        ) : (
          <>
            <PageHeader
              className="settings-page-header"
              leading={
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="settings-back-btn"
                  disabled={navLocked}
                  aria-label="返回设置"
                  onClick={goHome}
                >
                  <Icon name="chevron-left" size={18} />
                  <span>设置</span>
                </Button>
              }
              title={activeSubpage}
              headingLevel={1}
            />

            <div key={activeSubpage} id="settings-detail" className="settings-content">
              {activeSubpage === '通用与外观' && (
                <GeneralSettingsSubpage
                  value={prefs}
                  saving={saving}
                  save={save}
                  feedback={feedbackNode}
                />
              )}

              {activeSubpage === '视图与书架' && (
                <ShelfSettingsSubpage
                  value={prefs}
                  saving={saving}
                  save={save}
                  feedback={feedbackNode}
                />
              )}

              {activeSubpage === '记录与统计' && (
                <RecordSettingsSubpage
                  value={prefs}
                  saving={saving}
                  save={save}
                  feedback={feedbackNode}
                />
              )}

              {activeSubpage === '数据源管理' && (
                <SourceManagement
                  enabled={prefs.sourceEnabled}
                  saving={saving}
                  error={feedback.error}
                  save={sourceEnabled => void save({ sourceEnabled })}
                  onCredentialStatusChange={handleCredentialStatusChange}
                />
              )}

              {activeSubpage === '导入导出' && (
                <ImportExportSettingsSubpage
                  refresh={refresh}
                  timeZone={prefs.timeZone}
                  operation={operation}
                  setOperation={setOperation}
                />
              )}

              {activeSubpage === '云同步设置' && !isAndroid && (
                <>
                  {feedbackNode}
                  <SyncPanel
                    model={sync}
                    timeZone={prefs.timeZone}
                    syncNotify={prefs.syncNotify}
                    savingPrefs={saving}
                    onSyncNotifyChange={checked => void save({ syncNotify: checked }, '同步提示')}
                  />
                </>
              )}

              {activeSubpage === '网络与代理' && (
                <ProxySettingsSubpage
                  key={JSON.stringify(prefs.proxy)}
                  value={prefs.proxy}
                  saving={saving}
                  save={proxy => void save({ proxy }, '代理')}
                  feedback={feedbackNode}
                />
              )}

              {activeSubpage === '检查更新' && <UpdateSettingsSubpage update={update} />}

              {activeSubpage === '关于余韵' && <AboutSettingsSubpage />}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
