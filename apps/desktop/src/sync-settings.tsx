import {useEffect, useState} from 'react';
import {invoke} from '@tauri-apps/api/core';
import type {SyncCommands, SyncResolution, SyncSettings, SyncSide, SyncStatus, SyncTarget, SyncWork} from '../src-tauri/src/sync/contract';
import {Button} from './components/ui/button';
import {Input} from './components/ui/input';
import {Dialog} from './dialog';
import {fieldStyle} from './collect';
import {isAndroid} from './platform';

const fieldLabel = 'grid gap-1.5 text-sm font-medium';
const hint = 'text-sm text-muted-foreground';

function command<Name extends keyof SyncCommands>(name: Name, args: SyncCommands[Name][0]) {
  return invoke<SyncCommands[Name][1]>(name, args);
}
export const phases = {disabled:'同步已关闭', unconfigured:'未配置', ready:'已就绪', running:'同步中', preview:'等待确认', success:'同步成功', error:'同步失败'};
const names = {git:'Git', webdav:'WebDAV', s3:'S3'};
type Kind = keyof typeof names;
const defaults: {[Key in Kind]: Extract<SyncTarget,{kind:Key}>} = {
  git:{kind:'git', url:'', branch:'main', path:'', username:'', authenticated:false},
  webdav:{kind:'webdav', url:'', path:'/afterglow', username:''},
  s3:{kind:'s3', endpoint:'', region:'auto', bucket:'', prefix:'afterglow/', accessKeyId:'', pathStyle:false},
};

export function useSync(refresh: () => Promise<void>) {
  const [settings, setSettings] = useState<SyncSettings>();
  const [status, setStatus] = useState<SyncStatus>();
  const [loadError, setLoadError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saving,setSaving] = useState(false);
  const [saveError,setSaveError] = useState('');
  async function load() {
    setLoadError(false);
    try {
      const [saved, state] = await Promise.all([command('get_sync_settings', {}), command('get_sync_status', {})]);
      setSettings(saved); setStatus(state);
    } catch {setLoadError(true);}
  }
  useEffect(() => {if (!isAndroid) void load();}, []);
  async function synchronize(resolution?: SyncResolution) {
    if (busy || (resolution && !status?.preview)) return;
    setBusy(true);
    try {
      const next = resolution ? await command('resolve_sync', {preview:status!.preview!, resolution}) : await command('run_sync', {});
      setStatus(next);
      if (next.phase === 'success' || next.localApplied === true) await refresh();
    } catch (reason) {
      setStatus({phase:'error', message:String(reason), lastSuccessMs:status?.lastSuccessMs ?? null, preview:null, conflicts:[]});
    } finally {setBusy(false);}
  }
  async function save(args: SyncCommands['save_sync_settings'][0]) {
    setSaving(true);
    setSaveError('');
    try {
      setSettings(await command('save_sync_settings', args));
      try {setStatus(await command('get_sync_status', {}));}
      catch {setLoadError(true);}
      return true;
    } catch (reason) {
      setSaveError(`保存配置失败：${String(reason)}`);
      return false;
    } finally {setSaving(false);}
  }
  return {settings, status, busy, saving, saveError, loadError, load, save, synchronize};
}
type Model = ReturnType<typeof useSync>;

function date(milliseconds: number | null, timeZone: string) {
  return milliseconds === null ? '未知' : new Intl.DateTimeFormat('zh-CN',{dateStyle:'medium',timeStyle:'medium',timeZone}).format(milliseconds);
}
function summary(target: SyncTarget | null) {
  if (!target) return '尚未配置目标';
  let host: string;
  try {host = new URL(target.kind === 's3' ? target.endpoint : target.url).host;} catch {host = '';}
  return `${names[target.kind]} · ${host || (target.kind === 'git' ? '本地仓库' : '远端服务')}`;
}

function invalidField(target: SyncTarget): [string,string] | undefined {
  const address = target.kind === 's3' ? target.endpoint : target.url;
  if (target.kind === 'git' && /^(?:[a-z]:|~)[\\/]/i.test(address)) {
    if (target.authenticated) return ['url','本地仓库请选择无认证。'];
  } else {
    const url = URL.canParse(address) ? new URL(address) : null;
    const loopback = target.kind !== 'git' && url?.protocol === 'http:' && ['localhost','127.0.0.1','[::1]'].includes(url.hostname);
    if (!url || (!loopback && url.protocol !== 'https:') || url.username || url.password || url.search || url.hash) {
      return [target.kind === 's3' ? 'endpoint' : 'url','请输入不含凭据、查询参数或片段的 HTTPS 地址。'];
    }
  }
  if (target.kind === 'git' && (/\s|\.\.|[~^:?*\[\\]|@\{/.test(target.branch) || !target.branch.trim())) return ['branch','请输入有效的 Git 分支名称。'];
  const path = target.kind === 's3' ? target.prefix : target.path;
  if (path.split('/').some(part => part === '..' || part === '.' || part.toLowerCase() === '.git') || /[%\\:?#]/.test(path)) return [target.kind === 's3' ? 'prefix' : 'path','请输入有效的远端目录。'];
  if (target.kind === 's3') {
    if (!/^[a-z0-9.-]{3,63}$/.test(target.bucket)) return ['bucket','桶名需为 3 至 63 位小写字母、数字、点或连字符。'];
    if (!/^[a-z\d-]+$/i.test(target.region)) return ['region','请检查区域名称。'];
    if (!target.accessKeyId.trim()) return ['accessKeyId','请输入 Access Key ID。'];
  }
}

export function MergePreview({status, busy, resolve, timeZone, backup = false}: {
  status: Pick<SyncStatus, 'message' | 'conflicts'>;
  busy: boolean;
  resolve: (choice: SyncResolution) => void;
  timeZone: string;
  backup?: boolean;
}) {
  const [choices, setChoices] = useState<Record<string,SyncSide>>({});
  const incoming = backup ? '备份' : '远端';
  function chooseAll(side: SyncSide) {
    if (backup) setChoices(Object.fromEntries(status.conflicts.map(({key}) => [key, side])));
    else resolve({action:'all',side});
  }
  function version(work: SyncWork | null) {
    return work ? <><span>{work.title}</span><span className={hint}>{work.roundCount} 轮 · {work.eventCount} 条记录 · {date(work.latestEventMs,timeZone)}</span>{work.lastNote && <span className="whitespace-pre-wrap">{work.lastNote}</span>}</> : <span className={hint}>此侧缺项</span>;
  }
  const cancel = () => {if (!busy) resolve({action:'cancel'});};
  return <Dialog title={backup ? '确认导入' : '确认同步'} close={cancel}><fieldset disabled={busy} aria-busy={busy} className="grid gap-4">
    <p>{status.message}</p>
    {status.conflicts.map(({key,local,remote}) => <fieldset key={key} className="grid min-w-0 gap-2 wrap-anywhere"><legend>{local?.title || remote?.title}</legend>
      {(['local','remote'] as const).map(side => <label key={side} className="flex items-start gap-2 rounded-md border p-2.5 text-sm"><input className="mt-1" type="radio" name={`version-${key}`} checked={choices[key] === side} onChange={() => setChoices({...choices,[key]:side})}/><span className="grid min-w-0 gap-1"><strong>{side === 'local' ? '保留本地' : `采用${incoming}`}</strong>{version(side === 'local' ? local : remote)}</span></label>)}
    </fieldset>)}
    <p className={hint}>{backup ? '仅在本机的作品会保留。确认合并后，选用备份的作品会被替换，包括它的全部记录。' : '确认后会校验快照，再按所选版本更新收藏。取消会保持本地和远端原样。'}</p>
    {busy && backup && <p role="status">正在处理备份…</p>}
    <div className="flex flex-wrap gap-2"><Button disabled={Object.keys(choices).length !== status.conflicts.length} onClick={() => resolve({action:'select',choices})}>确认合并</Button>
      {status.conflicts.length > (backup ? 1 : 0) && <><Button variant="outline" onClick={() => chooseAll('local')}>全部保留本地</Button><Button variant="outline" onClick={() => chooseAll('remote')}>全部采用{incoming}</Button></>}
      <Button variant="ghost" onClick={cancel}>取消</Button></div>
  </fieldset></Dialog>;
}

export function SyncPanel({model,timeZone}: {model:Model; timeZone:string}) {
  if (model.loadError) return <p role="alert">读取同步设置失败。<Button onClick={model.load}>重新读取</Button></p>;
  if (!model.settings || !model.status) return <p role="status">正在读取同步设置…</p>;
  return <SyncForm model={model} saved={model.settings} state={model.status} timeZone={timeZone}/>;
}
function SyncForm({model,saved,state,timeZone}: {model:Model; saved:SyncSettings; state:SyncStatus; timeZone:string}) {
  const [enabled,setEnabled] = useState(saved.enabled);
  const [kind,setKind] = useState<Kind>(saved.target?.kind ?? 'git');
  const [drafts,setDrafts] = useState({...defaults,...(saved.target && {[saved.target.kind]:saved.target})});
  const [secrets,setSecrets] = useState<Partial<Record<Kind,string>>>({});
  const [visible,setVisible] = useState(false);
  const [testing,setTesting] = useState(false);
  useEffect(() => {
    setEnabled(saved.enabled);
    const target = saved.target;
    if (target) {setKind(target.kind); setDrafts(previous => ({...previous,[target.kind]:target}));}
    setSecrets({}); setVisible(false);
  }, [saved]);
  const [notice,setNotice] = useState('');
  const [error,setError] = useState('');
  const [invalid,setInvalid] = useState('');
  const target: SyncTarget = drafts[kind];
  const same = saved.target?.kind === kind && Object.entries(target).every(([field,value]) => Reflect.get(saved.target!,field) === value);
  const reusable = same && saved.hasSecret;
  const secret = secrets[kind] ?? '';
  const needsSecret = target.kind === 'git' ? target.authenticated : target.kind === 's3' || !!target.username.trim();
  const dirty = enabled !== saved.enabled || !!secret || (!same && (!!saved.target || JSON.stringify(target) !== JSON.stringify(defaults[kind])));
  const phase = model.busy ? 'running' : state.phase;
  const locked = testing || model.saving || model.busy || state.phase === 'running';
  function edit(fields: Partial<SyncTarget>) {
    setDrafts({...drafts,[kind]:{...target,...fields}});
    const recipientFields = {git:['url','username','authenticated'], webdav:['url','username'], s3:['endpoint','bucket','accessKeyId']};
    if (recipientFields[kind].some(key => key in fields && Reflect.get(fields,key) !== Reflect.get(target,key))) {
      setSecrets({...secrets,[kind]:''}); setVisible(false);
    }
    setInvalid(''); setError(''); setNotice('');
  }
  function field(key: string, label: string, required = false) {
    return <label className={fieldLabel}>{label}<Input value={Reflect.get(target,key)} required={required} aria-invalid={!!error && invalid === key} aria-describedby={error && invalid === key ? 'sync-error':undefined} onChange={event => edit({[key]:event.target.value})}/></label>;
  }
  async function submit(test: boolean) {
    const invalid = invalidField(target);
    if (invalid) {setInvalid(invalid[0]); setError(invalid[1]); setNotice(''); return;}
    setError(''); setNotice(''); setTesting(test);
    try {
      const args = {target,...(needsSecret && secret ? {secret} : {})};
      if (test) {
        const start = performance.now();
        await command('test_sync_connection', args);
        setNotice(`连接成功 · ${kind === 'git' ? '可读取远端引用' : '已验证读写和条件写'}（${Math.round(performance.now()-start)} ms）`);
      } else {
        if (await model.save({...args,enabled})) setNotice('同步配置已保存');
      }
    } catch (reason) {setError(`${test ? '连接测试' : '保存配置'}失败：${String(reason)}`);} finally {setTesting(false);}
  }
  return <div className="grid gap-5"><section className="grid gap-2 rounded-lg border p-4"><label className="font-medium"><input type="checkbox" role="switch" checked={enabled} disabled={locked} onChange={event => setEnabled(event.target.checked)}/> 启用同步</label>
    <p><strong className="rounded-md bg-muted px-2 py-1 text-sm">{phases[phase]}</strong> · {summary(saved.target)}</p><p>最近成功：{state.lastSuccessMs === null ? '尚未同步' : date(state.lastSuccessMs,timeZone)}</p>
    {state.phase === 'success' && state.message && <p role="status">{state.message}</p>}
    {state.phase === 'error' && <p role="alert">{state.message || '同步未完成，请重试'}</p>}
    <Button className="justify-self-start" disabled={locked || dirty || !saved.enabled || !saved.target || state.phase === 'preview'} onClick={() => void model.synchronize()}>{phase === 'running' ? '同步中…' : state.phase === 'error' ? '重试同步' : '立即同步'}</Button>
    {dirty ? <p className={hint}>请先保存配置后再同步。</p> : !enabled && <p className={hint}>同步已关闭，当前仅在本机保存数据。</p>}</section>
    <form onSubmit={event => {event.preventDefault(); void submit(((event.nativeEvent as SubmitEvent).submitter as HTMLButtonElement)?.value === 'test');}}>
    <fieldset className="grid gap-3" disabled={locked}><legend>连接配置</legend><div className="flex flex-wrap gap-2">{(Object.keys(names) as Kind[]).map(option => <Button type="button" key={option} aria-pressed={kind === option} variant={kind === option ? 'secondary':'outline'} onClick={() => {setKind(option); setVisible(false); setNotice(''); setError('');}}>{names[option]}</Button>)}</div>
    {target.kind === 'git' && <>{field('url','仓库地址',true)}{field('branch','分支名称',true)}{field('path','仓库子路径')}
      <label className={fieldLabel}>认证方式<select className={fieldStyle} value={target.authenticated ? 'https':'none'} onChange={event => edit({authenticated:event.target.value === 'https',username:''})}><option value="none">无认证</option><option value="https">HTTPS 令牌 / 密码</option></select></label>
      {target.authenticated && field('username','用户名')}<p className={hint}>支持 HTTPS 和本地仓库路径，暂不支持 SSH。连接测试验证远端读取，推送权限在同步时验证。</p></>}
    {target.kind === 'webdav' && <>{field('url','服务地址',true)}{field('path','远端路径')}{field('username','用户名')}<p className={hint}>有账号时建议使用应用专用密码。</p></>}
    {target.kind === 's3' && <>{field('endpoint','服务端点',true)}{field('region','区域',true)}{field('bucket','存储桶',true)}{field('prefix','对象前缀')}{field('accessKeyId','Access Key ID',true)}<label><input type="checkbox" checked={target.pathStyle} onChange={event => edit({pathStyle:event.target.checked})}/> 路径风格访问（Path Style）</label></>}
    {needsSecret && <><label className={fieldLabel}>{kind === 's3' ? 'Secret Access Key' : '令牌 / 密码'}<Input autoComplete="new-password" type={visible ? 'text':'password'} required={!reusable} placeholder={reusable ? '已保存凭据（留空保持不变）' : '输入新凭据'} value={secret} onChange={event => setSecrets({...secrets,[kind]:event.target.value})}/></label>
      <Button className="justify-self-start" type="button" variant="ghost" aria-pressed={visible} disabled={!secret} onClick={() => setVisible(!visible)}>{visible ? '隐藏':'显示'}新凭据</Button>{saved.hasSecret && !same && <p className={hint}>目标已变更，请重新输入凭据。</p>}</>}
    <p className="text-sm text-muted-foreground">网络请求使用「系统设置 → 网络代理」。请将凭据填入专用字段。</p>
    <div className="flex flex-wrap gap-2"><Button variant="outline" value="test">{testing ? '正在测试连接…':'测试连接'}</Button><Button disabled={!dirty} value="save">{model.saving ? '正在保存…' : '保存配置'}</Button></div></fieldset></form>
    {notice && <p role="status">{notice}</p>}{error && <p role="alert" id="sync-error">{error}</p>}
    {model.saveError && <p role="alert">{model.saveError}</p>}
    {state.phase === 'preview' && state.preview && <MergePreview key={state.preview} status={state} busy={model.busy} resolve={model.synchronize} timeZone={timeZone}/>}
  </div>;
}
