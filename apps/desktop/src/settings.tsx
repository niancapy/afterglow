import { useEffect, useState } from 'react';
import {MergePreview, SyncPanel, type useSync} from './sync-settings';
import type { SyncResolution, SyncStatus } from '../src-tauri/src/sync/contract';
import { isAndroid } from './platform';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { Input } from './components/ui/input';
import { Dialog } from './dialog';
import { SourceManagement } from './source-settings';
import type { Category } from './collect';
import defaults from '../default-settings.json';
import './shelf.css';
import './settings.css';

export const layouts = {
  compact: '紧凑列表', detail: '详细列表', grid4: '大卡片', grid5: '小卡片',
};
export type Layout = keyof typeof layouts;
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

  return <form className="mt-6" onSubmit={event => {
    event.preventDefault();
    save(mode === 'custom' ? {mode, ip:ip.trim(), port:Number(port)} : {mode});
  }}>
    <fieldset className="grid gap-2"><legend className="mb-2 font-medium">网络代理</legend>
      {(Object.keys(proxyModes) as Proxy['mode'][]).map(option => <label key={option} className="flex items-center gap-2 text-sm">
        <input type="radio" name="proxy-mode" checked={mode === option} onChange={() => setMode(option)}/>{proxyModes[option]}
      </label>)}
      {mode === 'custom' && <div className="grid gap-2 text-sm">
        <label>IP 地址<Input required placeholder="127.0.0.1" value={ip} onChange={event => setIp(event.target.value)}
          ref={input => input?.setCustomValidity(ip && !validIp(ip.trim()) ? '请输入有效的 IPv4 或 IPv6 地址' : '')}/></label>
        <label>端口<Input type="number" required min="1" max="65535" placeholder="1–65535" value={port} onChange={event => setPort(event.target.value)}/></label>
        <p className="text-muted-foreground">使用免认证的 HTTP 代理。</p>
      </div>}
      <Button className="justify-self-start" type="submit" disabled={unchanged}>保存代理设置</Button>
    </fieldset>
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

  return <section className="backup-files grid gap-2">
    <h3 className="font-medium">收藏备份</h3>
    <p className="text-sm text-muted-foreground">导出的 JSON 包含作品、进度、私人感想和图片，请妥善保管。手机和电脑都可预览后导入，文件上限 64 MiB。</p>
    <div className="flex flex-wrap gap-2">
      <Button disabled={busy} onClick={() => void transfer('export')}>导出备份</Button>
      <Button variant="outline" disabled={busy} onClick={() => void transfer('preview')}>导入备份</Button>
    </div>
    {busy && !preview && <p role="status">正在处理备份…</p>}
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    {preview && <MergePreview backup busy={busy} timeZone={timeZone} resolve={transfer}
      status={{conflicts:preview.conflicts, message:`新增 ${preview.added} 部，合并感想 ${preview.updated} 部，重复 ${preview.identical} 部，需选择版本 ${preview.conflicts.length} 部。`}}/>}
  </section>;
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
  return <section className="mt-6 grid gap-2"><h3 className="font-medium">从备份恢复收藏</h3>
    <p className="text-sm text-muted-foreground">整份文件夹只能恢复到空库。请选择含 library.json 的文件夹。已有收藏时，可在上方导入单个 JSON 备份。</p>
    <form className="grid gap-2" onSubmit={event => {event.preventDefault(); setError(''); setCount(undefined); setConfirm(true);}}>
      <label>备份文件夹路径<Input required placeholder="~/Backups/Afterglow" value={source} onChange={event => setSource(event.target.value)}/></label>
      <Button className="justify-self-start" variant="outline" disabled={busy || !source.trim()}>恢复收藏</Button>
    </form>
    {error && <p role="alert" className="text-sm text-destructive">恢复失败：{error}</p>}
    {count !== undefined && <p role="status">已恢复 {count} 部作品。</p>}
    {confirm && <Dialog title="恢复收藏" close={() => {if (!busy) setConfirm(false);}}>
      <p>从 <strong className="break-all">{source.trim()}</strong> 恢复所有作品、记录和图片？</p>
      <div className="mt-4 flex justify-end gap-2"><Button variant="outline" disabled={busy} onClick={() => setConfirm(false)}>取消</Button>
        <Button disabled={busy} onClick={() => void restore()}>{busy ? '正在恢复…' : '确认恢复'}</Button></div>
    </Dialog>}
  </section>;
}

const sections = ['布局设置','数据源管理','同步设置','系统设置'] as const;
export type SettingsSection = typeof sections[number];
const mobileLabels = {'布局设置':'布局', '数据源管理':'数据源', '系统设置':'系统与备份'};
export function Settings({value, onChange, back, refresh, section, setSection, sync, operation, setOperation}: OperationProps & {
  value: Preferences; onChange: (next: Preferences) => void; back: () => void; refresh: () => Promise<void>;
  section: SettingsSection; setSection: (next: SettingsSection) => void; sync: ReturnType<typeof useSync>;
}) {
  const saving = operation !== null;
  const [feedback,setFeedback] = useState<{error?:string; notice?:string}>({});
  useEffect(() => {setFeedback({});}, [section]);
  useEffect(() => {
    if (!feedback.notice) return;
    const timer = setTimeout(() => setFeedback({}),2500);
    return () => clearTimeout(timer);
  }, [feedback]);
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('dialog[open]')) {event.preventDefault(); back();}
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
      if (!next.sourceEnabled) setFeedback({notice:`${next.layout ? '布局' : next.proxy ? '代理' : '时区'}设置已保存`});
    } catch (reason) {
      setFeedback({error:next.sourceEnabled
        ? '数据源启停保存失败。草稿已保留，请再次保存。'
        : `保存设置失败：${reason}`});
    }
    finally { setOperation(null); }
  }

  return <div className="desktop-settings">
    <div className="settings-sidebar">
      <div className="settings-page-heading"><h1>设置</h1><button type="button" disabled={saving} aria-label="返回之前页面" onClick={back}><span aria-hidden="true">←</span> 返回</button></div>
      <nav aria-label="设置分类">{sections.map(name => {
        if (isAndroid && name === '同步设置') return null;
        return <button type="button" key={name} disabled={saving} aria-current={section === name ? 'page' : undefined}
          onClick={() => setSection(name)}>{isAndroid && name !== '同步设置' ? mobileLabels[name] : name}</button>;
      })}
      </nav>
    </div>
    <div key={section} className="settings-detail"><div className="settings-content"><h2 className={isAndroid ? 'sr-only' : undefined}>{section}</h2>
    {section === '布局设置' ? <fieldset disabled={saving}>
      <legend>我的收藏布局</legend>
      <div className="layout-options">{(Object.keys(layouts) as Layout[]).map(layout =>
        <label key={layout} className="layout-choice">
          <input type="radio" name="shelf-layout" value={layout} checked={value.layout === layout}
            onChange={() => void save({layout})}/>
          <span aria-hidden="true" className={`layout-preview preview-${layout}`}>
            {Array.from({length: layout === 'compact' || layout === 'grid5' ? 3 : 2}, (_, index) => <i key={index}/>)}
          </span><span>{layouts[layout]}</span>
        </label>)}
      </div>
    </fieldset> : section === '数据源管理' ? <SourceManagement enabled={value.sourceEnabled} saving={saving} save={sourceEnabled => void save({sourceEnabled})}/> : section === '同步设置' ? <SyncPanel model={sync} timeZone={value.timeZone}/> : <fieldset disabled={saving} aria-label="系统设置">
      <label className="time-zone-field">时区<select value={value.timeZone}
        onChange={event => void save({timeZone: event.target.value})}>
        <option value="Asia/Shanghai">上海（Asia/Shanghai）</option>
        <option value="UTC">协调世界时（UTC）</option>
        <option value="Asia/Tokyo">东京（Asia/Tokyo）</option>
      </select></label>
      <BackupFiles refresh={refresh} timeZone={value.timeZone} operation={operation} setOperation={setOperation}/>
      <ProxySettings key={JSON.stringify(value.proxy)} value={value.proxy} save={proxy => void save({proxy})}/>
      {!isAndroid && <>
        <p className="mt-6 text-sm text-muted-foreground">也可以在 Windows「文档」中编辑 <code>Afterglow\settings.json</code>。重启后读取手动修改，省略的项使用默认设置。</p>
        <RestoreCollection refresh={refresh}/>
      </>}
    </fieldset>}
    {feedback.notice && <p role="status">{feedback.notice}</p>}
    {feedback.error && <p role="alert" className="text-sm text-destructive">{feedback.error}</p>}
    </div></div>
  </div>;
}
