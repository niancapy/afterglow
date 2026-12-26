import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import {MergePreview, SyncPanel, type useSync} from './sync-settings';
import type { SyncResolution, SyncStatus } from '../src-tauri/src/sync/contract';
import { isAndroid } from './platform';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { GroupedCard, GroupedRow, GroupedSection } from './components/ui/grouped-card';
import { Icon, type IconName } from './components/ui/icon';
import { Input } from './components/ui/input';
import { Select } from './components/ui/select';
import { Dialog, revealDialogError } from './dialog';
import { SourceManagement } from './source-settings';
import type { Category } from './collect';
import type { AppUpdate } from './update';
import defaults from '../default-settings.json';
import { version } from '../package.json';
import './settings.css';

export const layouts = {
  compact: '紧凑列表', detail: '详细列表', grid4: '大卡片', grid5: '小卡片',
};
export type Layout = keyof typeof layouts;
const layoutChoices = [
  ['compact', 'layout-compact', '每行显示标题、版本和进度'],
  ['grid4', 'layout-grid-lg', '放大封面，便于辨认版本'],
  ['grid5', 'layout-grid-sm', '每行展示更多封面'],
  ['detail', 'layout-detail', '在列表中预览最近的感想'],
] as const;
type Proxy = {mode: 'system' | 'direct'} | {mode: 'custom'; ip: string; port: number};
export type DisabledSources = Partial<Record<Category, string[]>>;
export type Preferences = {layout: Layout; timeZone: string; proxy: Proxy; sourceEnabled?: Record<string, boolean>; disabledSources?: DisabledSources};
export const defaultPreferences = defaults as Preferences;

const proxyModes = {system:'使用系统代理', direct:'不使用代理', custom:'自定义代理'} as const;

function validIp(ip: string) {
  if (ip.includes(':')) {
    if (!/^[a-f\d:.]+$/i.test(ip)) return false;
    try { return new URL(`http://[${ip}]/`).hostname.startsWith('['); }
    catch (error) {
      if (error instanceof TypeError) return false;
      throw error;
    }
  }
  const parts = ip.split('.');
  return parts.length === 4 && parts.every(part => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) <= 255);
}

function ProxySettings({value, save}: {value: Proxy; save: (proxy: Proxy) => void}) {
  const [mode, setMode] = useState(value.mode);
  const [ip, setIp] = useState(value.mode === 'custom' ? value.ip : '');
  const [port, setPort] = useState(value.mode === 'custom' ? String(value.port) : '');
  const unchanged = mode === value.mode && (value.mode !== 'custom' || (ip.trim() === value.ip && Number(port) === value.port));

  return <form onSubmit={event => {
    event.preventDefault();
    save(mode === 'custom' ? {mode, ip:ip.trim(), port:Number(port)} : {mode});
  }}>
    <GroupedSection title="网络代理" headerAction={<span className="settings-hint">保存后生效</span>}>
      <GroupedCard role="group" aria-label="网络代理">
        {(Object.keys(proxyModes) as Proxy['mode'][]).map(option =>
          <GroupedRow key={option} interactive className="p-0">
            <label className="settings-choice">{proxyModes[option]}<input type="radio" name="proxy-mode"
              checked={mode === option} onChange={() => setMode(option)}/></label>
          </GroupedRow>)}
        {mode === 'custom' && <GroupedRow className="flex-col items-stretch gap-2">
          <div className="proxy-address">
            <label>IP 地址<Input required spellCheck={false} placeholder="127.0.0.1" value={ip} onChange={event => setIp(event.target.value)}
              ref={input => input?.setCustomValidity(ip && !validIp(ip.trim()) ? '请输入有效的 IPv4 或 IPv6 地址' : '')}/></label>
            <label>端口<Input className="tnum" type="number" inputMode="numeric" required min="1" max="65535" placeholder="1–65535" value={port} onChange={event => setPort(event.target.value)}/></label>
          </div>
          <p className="settings-hint">使用免认证的 HTTP 代理。</p>
        </GroupedRow>}
        <GroupedRow className="justify-end">
          <Button type="submit" disabled={unchanged}>保存代理设置</Button>
        </GroupedRow>
      </GroupedCard>
    </GroupedSection>
  </form>;
}

type BackupPreview = {
  token: string;
  added: number;
  identical: number;
  updated: number;
  conflicts: SyncStatus['conflicts'];
};

export type SettingsOperation = 'save' | 'backup' | null;
type OperationProps = {operation: SettingsOperation; setOperation: (value: SettingsOperation) => void};

function BackupFiles({refresh, timeZone, operation, setOperation}: OperationProps & {refresh: () => Promise<void>; timeZone: string}) {
  const [preview, setPreview] = useState<BackupPreview | null>(null);
  const busy = operation === 'backup';
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');

  async function transfer(action: 'export' | 'preview' | SyncResolution) {
    if (operation) return;
    setError('');
    setNotice('');
    setOperation('backup');
    try {
      if (action === 'export') {
        const count = await invoke<number | null>('export_backup');
        if (count !== null) setNotice(`已导出 ${count} 部作品。`);
      } else if (action === 'preview') {
        setPreview(await invoke<BackupPreview | null>('preview_backup'));
      } else if (preview) {
        const result = await invoke<string | null>('resolve_backup', {token:preview.token, resolution:action});
        setPreview(null);
        if (result) {
          setNotice(result);
          await refresh();
        }
      }
    } catch (reason) {
      setPreview(null);
      setError(String(reason));
    } finally {
      setOperation(null);
    }
  }

  return <GroupedSection title="收藏备份">
    <GroupedCard>
      <GroupedRow leading={<Icon name="archive"/>} label="JSON 备份"
        description="包含作品、进度、私人感想和图片，请妥善保管。手机和电脑都可预览后导入，文件上限 64 MiB。"/>
      <GroupedRow className="settings-actions">
        <Button variant="outline" disabled={busy} onClick={() => void transfer('preview')}>导入备份</Button>
        <Button variant="secondary" disabled={busy} onClick={() => void transfer('export')}>导出备份</Button>
      </GroupedRow>
    </GroupedCard>
    {busy && !preview && <p role="status">正在处理备份…</p>}
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert" ref={revealDialogError}>{error}</p>}
    {preview && <MergePreview backup busy={busy} timeZone={timeZone} resolve={transfer}
      status={{conflicts:preview.conflicts, message:`新增 ${preview.added} 部，合并感想 ${preview.updated} 部，重复 ${preview.identical} 部，需选择版本 ${preview.conflicts.length} 部。`}}/>}
  </GroupedSection>;
}

function RestoreCollection({refresh}: {refresh: () => Promise<void>}) {
  const [source, setSource] = useState('');
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [count, setCount] = useState<number>();
  async function restore() {
    if (busy) return;
    setBusy(true);
    try {
      setCount(await invoke<number>('restore_collection', {source:source.trim()}));
      await refresh();
    } catch (reason) {setError(String(reason));}
    finally {setBusy(false); setConfirm(false);}
  }
  return <GroupedSection title="从备份恢复收藏">
    <form onSubmit={event => {event.preventDefault(); setError(''); setCount(undefined); setConfirm(true);}}>
      <GroupedCard>
        <GroupedRow label="整份文件夹只能恢复到空库。" description="请填写含 library.json 的文件夹路径。已有收藏时，可在上方导入 JSON 备份。"/>
        <GroupedRow className="flex-wrap items-end">
          <label className="grid min-w-0 flex-1 basis-60 gap-1.5">备份文件夹路径<Input required spellCheck={false} placeholder="~/Backups/Afterglow" value={source} onChange={event => setSource(event.target.value)}/></label>
          <Button variant="outline" disabled={busy || !source.trim()}>恢复收藏</Button>
        </GroupedRow>
      </GroupedCard>
    </form>
    {error && <p role="alert" ref={revealDialogError}>恢复失败：{error}</p>}
    {count !== undefined && <p role="status">已恢复 {count} 部作品。</p>}
    {confirm && <Dialog title="恢复收藏" close={() => {if (!busy) setConfirm(false);}}>
      <p>从 <strong className="break-all">{source.trim()}</strong> 恢复所有作品、记录和图片？</p>
      <div className="mt-4 flex flex-wrap justify-end gap-2"><Button data-autofocus variant="outline" disabled={busy} onClick={() => setConfirm(false)}>取消</Button>
        <Button disabled={busy} onClick={() => void restore()}>{busy ? '正在恢复…' : '确认恢复'}</Button></div>
    </Dialog>}
  </GroupedSection>;
}

export function UpdatePanel({update, close}: {update: AppUpdate; close?: () => void}) {
  const {state, check, download, cancel, install} = update;
  const release = 'release' in state ? state.release : null;
  const progress = state.status === 'downloading' ? state.progress : null;
  const ready = state.status === 'downloaded' || state.status === 'install-error';
  const canDownload = state.status === 'available' || state.status === 'download-error';
  return <div className="update-panel" data-compact={!release || undefined}>
    {state.status === 'idle' && <span className="tnum">Afterglow v{version}</span>}
    {state.status === 'checking' && <p role="status">正在检查更新…</p>}
    {state.status === 'up-to-date' && <p role="status" className="tnum">当前已是最新版本 v{state.currentVersion}。</p>}
    {state.status === 'check-error' && <p role="alert">更新检查失败：{state.error}</p>}
    {release && <>
      <p className="tnum flex flex-wrap items-baseline justify-between gap-x-3">
        <span>当前版本 v{release.currentVersion} → <strong>v{release.version}</strong></span>
        {release.publishedAt && <time className="settings-hint" dateTime={release.publishedAt}>
          {new Date(release.publishedAt).toLocaleString('zh-CN', {dateStyle: 'medium', timeStyle: 'short'})} 发布
        </time>}
      </p>
      <div className="update-notes" tabIndex={0} role="region" aria-label="改动说明">
        <h4 className="mb-1 font-semibold">改动说明</h4>
        <p>{release.notes.trim() || '本次更新未附带详细说明'}</p>
      </div>
    </>}
    {progress && <div className="tnum grid gap-1.5">
      <p role="status">已下载 {(progress.downloaded / 1048576).toFixed(1)} MB
        {progress.total ? ` · ${Math.floor(progress.downloaded / progress.total * 100)}%` : null}</p>
      <progress aria-label="更新下载进度" max={progress.total || undefined} value={progress.total ? progress.downloaded : undefined}/>
    </div>}
    {state.status === 'downloading' && state.cancelError && <p role="alert">取消下载失败：{state.cancelError}</p>}
    {state.status === 'download-error' && <p role="alert">下载更新失败：{state.error}</p>}
    {state.status === 'downloaded' && <p role="status">安装包已通过 SHA-256 校验。确认后将自动打开安装程序，若 Afterglow 正在运行，将先自动关闭，安装完成后自动重新打开 Afterglow。</p>}
    {state.status === 'install-error' && <p role="alert">打开安装程序失败：{state.error}</p>}
    {state.status === 'installing' && <p role="status">正在打开安装程序，安装时将自动关闭当前应用并在完成后重新打开…</p>}
    {state.status !== 'installing' && <div className="settings-actions">
      {!close && (!release || canDownload) && <Button variant="outline" disabled={state.status === 'checking'} onClick={check}>
        <Icon name="refresh"/>{state.status === 'check-error' ? '重新检查' : '检查更新'}
      </Button>}
      {close && <Button variant="outline" data-autofocus onClick={close}>
        {ready ? '稍后安装' : state.status === 'downloading' ? '后台下载' : '稍后'}
      </Button>}
      {canDownload && <Button onClick={download}>{state.status === 'download-error' ? '重试下载' : '立即下载更新'}</Button>}
      {state.status === 'downloading' && <Button variant="outline" disabled={!progress || state.cancelling} onClick={cancel}>
        {state.cancelling ? '正在取消…' : '取消下载'}
      </Button>}
      {state.status === 'install-error' && <Button variant="outline" onClick={download}>重新下载</Button>}
      {ready && <Button onClick={install}>{state.status === 'install-error' ? '重试安装' : '立即安装'}</Button>}
    </div>}
  </div>;
}

export const sections = ['布局设置','数据源管理','同步设置','系统设置'] as const;
export type SettingsSection = typeof sections[number];
const sectionIcons: Record<SettingsSection, IconName> = {
  布局设置:'layout-grid-lg', 数据源管理:'archive', 同步设置:'cloud', 系统设置:'sliders',
};
const mobileLabels = {'布局设置':'布局', '数据源管理':'数据源', '系统设置':'系统与备份'};
export function Settings({value, onChange, back, refresh, section, setSection, sync, update, operation, setOperation}: OperationProps & {
  value: Preferences; onChange: (next: Preferences) => void; back: () => void; refresh: () => Promise<void>;
  section: SettingsSection; setSection: (next: SettingsSection) => void; sync: ReturnType<typeof useSync>; update: AppUpdate;
}) {
  const saving = operation !== null;
  const detail = useRef<HTMLDivElement>(null);
  const lastControl = useRef<HTMLElement | null>(null);
  const pending = saving || sync.busy || sync.saving;
  useLayoutEffect(() => {
    // 宿主处理期间禁用的控件会失焦，用户已移到其他控件时保留新焦点。
    if (!pending && document.activeElement === document.body) lastControl.current?.focus({preventScroll:true});
  }, [pending]);
  const [feedback,setFeedback] = useState<{proxy?:boolean; error?:string; notice?:string}>({});
  useEffect(() => {setFeedback({});}, [section]);
  useEffect(() => {
    if (!feedback.notice) return;
    const timer = setTimeout(() => setFeedback({}),2500);
    return () => clearTimeout(timer);
  }, [feedback]);
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (event.key === 'Escape' && !event.repeat && !event.isComposing && !event.defaultPrevented && !document.querySelector('dialog[open]')) {event.preventDefault(); back();}
    }
    window.addEventListener('keydown',keydown);
    return () => window.removeEventListener('keydown',keydown);
  }, [back]);

  async function save(next: Partial<Preferences>) {
    if (saving) return;
    setOperation('save');
    setFeedback({});
    try {
      onChange(await invoke<Preferences>('save_settings', {value: next}));
      if (!next.sourceEnabled) setFeedback({proxy:!!next.proxy, notice:`${next.layout ? '布局' : next.proxy ? '代理' : '时区'}设置已保存`});
    } catch (reason) {
      setFeedback({proxy:!!next.proxy, error:next.sourceEnabled
        ? '数据源启停保存失败。草稿已保留，请再次保存。'
        : `保存设置失败：${reason}`});
    }
    finally { setOperation(null); }
  }

  const message = feedback.error ? <p role="alert" ref={revealDialogError}>{feedback.error}</p>
    : feedback.notice && <p role="status">{feedback.notice}</p>;
  return <div className="desktop-settings">
    <div className="settings-sidebar">
      <div className="settings-page-heading">
        <h1>设置</h1>
        <Button type="button" size="sm" variant="outline" disabled={saving} aria-label="返回之前页面" onClick={back}>
          <Icon name="chevron-left"/>返回
        </Button>
      </div>
      <nav aria-label="设置分类">{sections.map(name => {
        if (isAndroid && name === '同步设置') return null;
        return <Button type="button" variant="ghost" key={name} disabled={saving} autoFocus={section === name}
          aria-current={section === name ? 'page' : undefined} aria-controls="settings-detail"
          onClick={() => {
            if (section === name) detail.current!.scrollTop = 0;
            else setSection(name);
          }}><Icon name={sectionIcons[name]}/>{isAndroid && name !== '同步设置' ? mobileLabels[name] : name}</Button>;
      })}
      </nav>
    </div>
    <div key={section} ref={detail} id="settings-detail" className="settings-detail" onFocusCapture={event => {
      if (!event.target.closest('dialog')) lastControl.current = event.target;
    }}><div className="settings-content">
    <h2 className={isAndroid ? 'sr-only' : undefined}>{section}</h2>
    {section === '布局设置' ? <GroupedSection title="我的收藏布局" headerAction={<span className="settings-hint">即改即存</span>}>
      <GroupedCard role="group" aria-label="我的收藏布局">
        {layoutChoices.map(([layout, icon, description]) =>
          <GroupedRow key={layout} interactive className="p-0">
            <label className="settings-choice">
              <Icon name={icon} size={22}/>
              <span className="grid flex-1 gap-0.5">
                <span>{layouts[layout]}</span>
                <span className="settings-hint" id={layout}>{description}</span>
              </span>
              <input type="radio" name="shelf-layout" value={layout} checked={value.layout === layout}
                aria-label={layouts[layout]} aria-describedby={layout} disabled={saving} onChange={() => void save({layout})}/>
            </label>
          </GroupedRow>)}
      </GroupedCard>
      {message}
    </GroupedSection> : section === '数据源管理' ?
      <SourceManagement enabled={value.sourceEnabled} saving={saving} error={feedback.error} save={sourceEnabled => void save({sourceEnabled})}/>
    : section === '同步设置' ? <SyncPanel model={sync} timeZone={value.timeZone}/>
    : <fieldset disabled={saving} aria-label="系统设置" className="settings-groups">
      <GroupedSection title="日期与时间" headerAction={<span className="settings-hint">即改即存</span>}>
        <GroupedCard>
          <GroupedRow>
            <label className="settings-field">时区
              <Select value={value.timeZone} wrapperClassName="justify-self-end max-w-64"
                onChange={event => void save({timeZone: event.target.value})}>
                <option value="Asia/Shanghai">上海（Asia/Shanghai）</option>
                <option value="UTC">协调世界时（UTC）</option>
                <option value="Asia/Tokyo">东京（Asia/Tokyo）</option>
              </Select>
            </label>
          </GroupedRow>
        </GroupedCard>
        {!feedback.proxy && message}
      </GroupedSection>
      <BackupFiles refresh={refresh} timeZone={value.timeZone} operation={operation} setOperation={setOperation}/>
      {!isAndroid && <GroupedSection title="应用更新">
        <GroupedCard>
          <GroupedRow><UpdatePanel update={update}/></GroupedRow>
        </GroupedCard>
      </GroupedSection>}
      <div className="grid gap-2">
        <ProxySettings key={JSON.stringify(value.proxy)} value={value.proxy} save={proxy => void save({proxy})}/>
        {feedback.proxy && message}
      </div>
      {!isAndroid && <>
        <RestoreCollection refresh={refresh}/>
        <GroupedCard>
          <GroupedRow>
            <details>
              <summary>手动编辑本机设置</summary>
              <p className="settings-hint mt-2">在 Windows「文档」中编辑 <code>Afterglow\settings.json</code>。重启后读取修改，省略的项使用默认设置。</p>
            </details>
          </GroupedRow>
        </GroupedCard>
      </>}
    </fieldset>}
    </div></div>
  </div>;
}
