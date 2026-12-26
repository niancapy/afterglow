import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import type {
  SyncCommands,
  SyncResolution,
  SyncSettings,
  SyncSide,
  SyncSize,
  SyncStatus,
  SyncTarget,
  SyncWork,
} from '../src-tauri/src/sync/contract';
import { Button } from './components/ui/button';
import { Icon } from './components/ui/icon';
import { Input } from './components/ui/input';
import { ListGroup, ListRow } from './components/ui/list-group';
import { SegmentedControl } from './components/ui/segmented-control';
import { Select } from './components/ui/select';
import { Switch } from './components/ui/switch';
import { Dialog, revealDialogError } from './dialog';
import { isAndroid } from './platform';

function command<Name extends keyof SyncCommands>(name: Name, args: SyncCommands[Name][0]) {
  return invoke<SyncCommands[Name][1]>(name, args);
}

export const phases = {
  disabled: '同步已关闭',
  unconfigured: '未配置',
  ready: '已就绪',
  running: '同步中',
  preview: '等待确认',
  success: '同步成功',
  error: '同步失败',
};

const names = { git: 'Git', webdav: 'WebDAV', s3: 'S3' };
type Kind = keyof typeof names;
const targets = (Object.keys(names) as Kind[]).map(value => ({ value, label: names[value] }));
const defaults: { [Key in Kind]: Extract<SyncTarget, { kind: Key }> } = {
  git: { kind: 'git', url: '', branch: 'main', path: '', username: '', authenticated: false },
  webdav: { kind: 'webdav', url: '', path: '/afterglow', username: '' },
  s3: { kind: 's3', endpoint: '', region: 'auto', bucket: '', prefix: 'afterglow/', accessKeyId: '', pathStyle: false },
};

export function useSync(refresh: () => Promise<void>) {
  const [settings, setSettings] = useState<SyncSettings>();
  const [status, setStatus] = useState<SyncStatus>();
  const [loadError, setLoadError] = useState(false);
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState('');

  async function load() {
    setLoadError(false);
    try {
      const [saved, state] = await Promise.all([
        command('get_sync_settings', {}),
        command('get_sync_status', {}),
      ]);
      setSettings(saved);
      setStatus(state);
    } catch {
      setLoadError(true);
    }
  }

  useEffect(() => {
    if (!isAndroid) void load();
  }, []);

  async function synchronize(resolution?: SyncResolution) {
    if (busy || (resolution && !status?.preview)) return;
    setBusy(true);
    try {
      const next = resolution
        ? await command('resolve_sync', { preview: status!.preview!, resolution })
        : await command('run_sync', {});
      setStatus(next);
      if (next.phase === 'success' || next.localApplied === true) await refresh();
    } catch (reason) {
      setStatus({
        phase: 'error',
        message: String(reason),
        lastSuccessMs: status?.lastSuccessMs ?? null,
        preview: null,
        conflicts: [],
      });
    } finally {
      setBusy(false);
    }
  }

  async function save(args: SyncCommands['save_sync_settings'][0]) {
    setSaving(true);
    setSaveError('');
    try {
      setSettings(await command('save_sync_settings', args));
      try {
        setStatus(await command('get_sync_status', {}));
      } catch {
        setLoadError(true);
      }
      return true;
    } catch (reason) {
      setSaveError(`保存配置失败：${String(reason)}`);
      return false;
    } finally {
      setSaving(false);
    }
  }

  return { settings, status, busy, saving, saveError, loadError, load, save, synchronize };
}

type Model = ReturnType<typeof useSync>;

function date(milliseconds: number | null, timeZone: string) {
  return milliseconds === null
    ? '未知'
    : new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'medium', timeZone }).format(milliseconds);
}

function summary(target: SyncTarget | null) {
  if (!target) return '尚未配置目标';
  let host: string;
  try {
    host = new URL(target.kind === 's3' ? target.endpoint : target.url).host;
  } catch {
    host = '';
  }
  return `${names[target.kind]} · ${host || (target.kind === 'git' ? '本地仓库' : '远端服务')}`;
}

function invalidField(target: SyncTarget): [string, string] | undefined {
  const address = target.kind === 's3' ? target.endpoint : target.url;
  if (target.kind === 'git' && /^(?:[a-z]:|~)[\\/]/i.test(address)) {
    if (target.authenticated) return ['url', '本地仓库请选择无认证。'];
  } else {
    const url = URL.canParse(address) ? new URL(address) : null;
    const loopback =
      target.kind !== 'git' &&
      url?.protocol === 'http:' &&
      ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
    if (!url || (!loopback && url.protocol !== 'https:') || url.username || url.password || url.search || url.hash) {
      return [target.kind === 's3' ? 'endpoint' : 'url', '请输入不含凭据、查询参数或片段的 HTTPS 地址。'];
    }
  }
  if (target.kind === 'git' && (/\s|\.\.|[~^:?*\[\\]|@\{/.test(target.branch) || !target.branch.trim())) {
    return ['branch', '请输入有效的 Git 分支名称。'];
  }
  const path = target.kind === 's3' ? target.prefix : target.path;
  if (path.split('/').some(part => part === '..' || part === '.' || part.toLowerCase() === '.git') || /[%\\:?#]/.test(path)) {
    return [target.kind === 's3' ? 'prefix' : 'path', '请输入有效的远端目录。'];
  }
  if (target.kind === 's3') {
    if (!/^[a-z0-9.-]{3,63}$/.test(target.bucket)) return ['bucket', '桶名需为 3 至 63 位小写字母、数字、点或连字符。'];
    if (!/^[a-z\d-]+$/i.test(target.region)) return ['region', '请检查区域名称。'];
    if (!target.accessKeyId.trim()) return ['accessKeyId', '请输入 Access Key ID。'];
  }
}

export function MergePreview({
  status,
  busy,
  resolve,
  timeZone,
  backup = false,
}: {
  status: Pick<SyncStatus, 'message' | 'conflicts'>;
  busy: boolean;
  resolve: (choice: SyncResolution) => void;
  timeZone: string;
  backup?: boolean;
}) {
  const [choices, setChoices] = useState<Record<string, SyncSide>>({});
  const incoming = backup ? '备份' : '远端';
  const remaining = status.conflicts.length - Object.keys(choices).length;

  function chooseAll(side: SyncSide) {
    if (backup) setChoices(Object.fromEntries(status.conflicts.map(({ key }) => [key, side])));
    else resolve({ action: 'all', side });
  }

  function version(work: SyncWork | null, sharedTitle: boolean) {
    if (!work) return <span className="settings-hint">此侧缺项</span>;
    return (
      <>
        <span className={sharedTitle ? 'sr-only' : undefined}>{work.title}</span>
        <span className="settings-hint tnum">
          {work.roundCount} 轮 · {work.eventCount} 条记录 · {date(work.latestEventMs, timeZone)}
        </span>
        {work.lastNote && <span className="whitespace-pre-wrap">{work.lastNote}</span>}
      </>
    );
  }

  const cancel = () => {
    if (!busy) resolve({ action: 'cancel' });
  };

  return (
    <Dialog title={backup ? '确认导入' : '确认同步'} close={cancel}>
      <fieldset disabled={busy} aria-busy={busy} className="merge-preview">
        {status.message && <p className="tnum">{status.message}</p>}
        {status.conflicts.map(({ key, local, remote }) => (
          <fieldset key={key} className="merge-work">
            <legend>{local?.title || remote?.title}</legend>
            {(['local', 'remote'] as const).map(side => (
              <label key={side}>
                <input
                  type="radio"
                  name={`version-${key}`}
                  checked={choices[key] === side}
                  onChange={() => setChoices({ ...choices, [key]: side })}
                />
                <span className="grid min-w-0 gap-1">
                  <strong>{side === 'local' ? '保留本地' : `采用${incoming}`}</strong>
                  {version(side === 'local' ? local : remote, local?.title === remote?.title)}
                </span>
              </label>
            ))}
          </fieldset>
        ))}
        <p className="settings-hint">
          {backup
            ? '仅在本机的作品会保留。确认合并后，选用备份的作品会被替换，包括它的全部记录。'
            : '确认后会校验快照，再按所选版本更新收藏。取消会保持本地和远端原样。'}
        </p>
        {status.conflicts.length > (backup ? 1 : 0) && (
          <div className="merge-bulk">
            <p className={backup ? 'settings-hint' : 'merge-warning'}>
              {!backup && <Icon name="alert-circle" size={16} />}
              {backup ? '批量选择后仍可逐项调整，点击「确认合并」后才会导入。' : '以下两项会直接提交全部冲突的选择。'}
            </p>
            <div className="settings-actions">
              <Button variant="outline" onClick={() => chooseAll('local')}>
                全部保留本地
              </Button>
              <Button variant="outline" onClick={() => chooseAll('remote')}>
                全部采用{incoming}
              </Button>
            </div>
          </div>
        )}
        <div className="settings-actions merge-actions">
          <span role="status">
            {busy ? (backup ? '正在处理备份…' : '正在同步…') : remaining > 0 && `还有 ${remaining} 部待选`}
          </span>
          <Button variant="ghost" onClick={cancel}>
            取消
          </Button>
          <Button disabled={remaining !== 0} onClick={() => resolve({ action: 'select', choices })}>
            确认合并
          </Button>
        </div>
      </fieldset>
    </Dialog>
  );
}

export function SyncPanel({
  model,
  timeZone,
  syncNotify = true,
  onSyncNotifyChange,
  savingPrefs = false,
}: {
  model: Model;
  timeZone: string;
  syncNotify?: boolean;
  onSyncNotifyChange?: (checked: boolean) => void;
  savingPrefs?: boolean;
}) {
  if (model.loadError) {
    return (
      <p role="alert">
        读取同步设置失败。<Button onClick={model.load}>重新读取</Button>
      </p>
    );
  }
  if (!model.settings || !model.status) return <p role="status">正在读取同步设置…</p>;
  return (
    <SyncForm
      model={model}
      saved={model.settings}
      state={model.status}
      timeZone={timeZone}
      syncNotify={syncNotify}
      onSyncNotifyChange={onSyncNotifyChange}
      savingPrefs={savingPrefs}
    />
  );
}

function SyncForm({
  model,
  saved,
  state,
  timeZone,
  syncNotify,
  onSyncNotifyChange,
  savingPrefs,
}: {
  model: Model;
  saved: SyncSettings;
  state: SyncStatus;
  timeZone: string;
  syncNotify: boolean;
  onSyncNotifyChange?: (checked: boolean) => void;
  savingPrefs: boolean;
}) {
  const [size, setSize] = useState<SyncSize>();
  const [sizeError, setSizeError] = useState('');
  const [sizeRequest, retrySize] = useState(0);

  useEffect(() => {
    let active = true;
    setSize(undefined);
    setSizeError('');
    command('get_sync_size', {}).then(
      result => {
        if (active) setSize(result);
      },
      reason => {
        if (active) setSizeError(String(reason));
      }
    );
    return () => {
      active = false;
    };
  }, [sizeRequest, state.lastSuccessMs, state.localApplied]);

  const overLimit =
    size &&
    (size.recordBytes > size.limitBytes ||
      size.largestAssetBytes > size.limitBytes ||
      size.assetBytes > size.totalAssetLimitBytes);

  function bytes(value: number) {
    if (value < 1024) return `${value} B`;
    return value < 1024 * 1024
      ? `${(value / 1024).toLocaleString('zh-CN', { maximumFractionDigits: 2 })} KiB`
      : `${(value / (1024 * 1024)).toLocaleString('zh-CN', { maximumFractionDigits: 2 })} MiB`;
  }

  const [enabled, setEnabled] = useState(saved.enabled);
  const [encrypted, setEncrypted] = useState(saved.encrypted);
  const [kind, setKind] = useState<Kind>(saved.target?.kind ?? 'git');
  const [drafts, setDrafts] = useState({ ...defaults, ...(saved.target && { [saved.target.kind]: saved.target }) });
  const [secrets, setSecrets] = useState<Partial<Record<Kind, string>>>({});
  const [encryptionPassphrase, setEncryptionPassphrase] = useState('');
  const [visible, setVisible] = useState(false);
  const [encryptionVisible, setEncryptionVisible] = useState(false);
  const [testing, setTesting] = useState(false);

  useEffect(() => {
    setEnabled(saved.enabled);
    setEncrypted(saved.encrypted);
    const target = saved.target;
    if (target) {
      setKind(target.kind);
      setDrafts(previous => ({ ...previous, [target.kind]: target }));
    }
    setSecrets({});
    setEncryptionPassphrase('');
    setVisible(false);
    setEncryptionVisible(false);
  }, [saved]);

  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const [invalid, setInvalid] = useState('');

  const target: SyncTarget = drafts[kind];
  const same =
    saved.target?.kind === kind &&
    Object.entries(target).every(([fieldName, value]) => Reflect.get(saved.target!, fieldName) === value);
  const reusable = same && saved.hasSecret;
  const reusableEncryption = same && saved.encrypted;
  const secret = secrets[kind] ?? '';
  const needsSecret = target.kind === 'git' ? target.authenticated : target.kind === 's3' || !!target.username.trim();
  const dirty =
    enabled !== saved.enabled ||
    encrypted !== saved.encrypted ||
    !!secret ||
    !!encryptionPassphrase ||
    (!same && (!!saved.target || JSON.stringify(target) !== JSON.stringify(defaults[kind])));
  const phase = model.busy ? 'running' : state.phase;
  const locked = testing || model.saving || model.busy || state.phase === 'running';

  function edit(fields: Partial<SyncTarget>) {
    setDrafts({ ...drafts, [kind]: { ...target, ...fields } });
    const recipientFields = {
      git: ['url', 'username', 'authenticated'],
      webdav: ['url', 'username'],
      s3: ['endpoint', 'bucket', 'accessKeyId'],
    };
    if (recipientFields[kind].some(key => key in fields && Reflect.get(fields, key) !== Reflect.get(target, key))) {
      setSecrets({ ...secrets, [kind]: '' });
      setEncryptionPassphrase('');
      setVisible(false);
      setEncryptionVisible(false);
    }
    setInvalid('');
    setError('');
    setNotice('');
  }

  function field(key: string, label: string, required = false) {
    const hasError = !!error && invalid === key;
    return (
      <ListRow className="settings-row-stack">
        <label className="settings-field">
          {label}
          <Input
            name={key}
            spellCheck={false}
            autoComplete="off"
            value={Reflect.get(target, key)}
            required={required}
            aria-invalid={hasError}
            aria-describedby={hasError ? 'sync-error' : undefined}
            onChange={event => edit({ [key]: event.target.value })}
          />
        </label>
        {hasError && (
          <p role="alert" id="sync-error">
            {error}
          </p>
        )}
      </ListRow>
    );
  }

  async function submit(test: boolean, form: HTMLFormElement) {
    const invalidItem = invalidField(target);
    if (invalidItem) {
      setInvalid(invalidItem[0]);
      setError(invalidItem[1]);
      setNotice('');
      (form.elements.namedItem(invalidItem[0]) as HTMLInputElement).focus();
      return;
    }
    setError('');
    setNotice('');
    setTesting(test);
    try {
      const credentials = {
        ...(needsSecret && secret ? { secret } : {}),
        ...(encrypted && encryptionPassphrase ? { encryptionPassphrase } : {}),
      };
      if (test) {
        const start = performance.now();
        await command('test_sync_connection', { target, ...(needsSecret && secret ? { secret } : {}) });
        setNotice(
          `连接成功 · ${kind === 'git' ? '可读取远端引用' : '已验证读写和条件写'}（${Math.round(performance.now() - start)} ms）`
        );
      } else {
        if (await model.save({ target, encrypted, ...credentials, enabled })) setNotice('同步配置已保存');
      }
    } catch (reason) {
      setError(`${test ? '连接测试' : '保存配置'}失败：${String(reason)}`);
    } finally {
      setTesting(false);
    }
  }

  return (
    <div className="settings-groups">
      <ListGroup title="同步状态">
        <ListRow
          title="启用同步"
          description="开启后可在多台设备间合并收藏清单与图片原件。"
          trailing={
            <Switch
              aria-label="启用同步"
              checked={enabled}
              disabled={locked}
              onCheckedChange={checked => {
                setEnabled(checked);
                setNotice('');
              }}
            />
          }
        />
        {onSyncNotifyChange && (
          <ListRow
            title="同步后结果提示"
            description="同步完成或异常时显示非打扰状态横幅提醒。"
            trailing={
              <Switch
                aria-label="同步后结果提示"
                checked={syncNotify}
                disabled={locked || savingPrefs}
                onCheckedChange={onSyncNotifyChange}
              />
            }
          />
        )}
        <ListRow
          className="flex-wrap"
          icon="cloud"
          title={
            <>
              <strong>{phases[phase]}</strong> · {summary(saved.target)}
            </>
          }
          description={
            <span className="tnum">
              最近成功：{state.lastSuccessMs === null ? '尚未同步' : date(state.lastSuccessMs, timeZone)}
            </span>
          }
          trailing={
            <Button
              variant={dirty ? 'secondary' : 'default'}
              disabled={locked || dirty || !size || overLimit || !saved.enabled || !saved.target || state.phase === 'preview'}
              onClick={() => void model.synchronize()}
            >
              {phase === 'running' ? '同步中…' : state.phase === 'error' ? '重试同步' : '立即同步'}
            </Button>
          }
        >
          {dirty && <p className="settings-hint">保存配置后才能同步。</p>}
        </ListRow>
        {size ? (
          <ListRow
            className="tnum"
            title={`记录清单 ${bytes(size.recordBytes)} · 图片原件 ${bytes(size.assetBytes)}（${size.assetCount} 个，最大 ${bytes(size.largestAssetBytes)}）`}
            description={`图片按内容哈希复用，记录清单和单张图片各限 ${bytes(size.limitBytes)}，图片合计限 ${bytes(size.totalAssetLimitBytes)}。`}
          >
            {overLimit && (
              <p role="alert">
                {size.recordBytes > size.limitBytes
                  ? '记录清单'
                  : size.largestAssetBytes > size.limitBytes
                    ? '单张图片'
                    : '图片原件合计'}
                已超过同步上限。请先导出备份，再检查个人库。
              </p>
            )}
          </ListRow>
        ) : (
          <ListRow>
            {sizeError ? (
              <p role="alert">
                同步大小读取失败：{sizeError}{' '}
                <Button onClick={() => retrySize(previous => previous + 1)}>重新计算</Button>
              </p>
            ) : (
              <p role="status">正在计算本机同步大小…</p>
            )}
          </ListRow>
        )}
      </ListGroup>
      {state.phase === 'success' && state.message && <p role="status">{state.message}</p>}
      {state.phase === 'error' && <p role="alert">{state.message || '同步未完成，请重试'}</p>}

      <form
        onSubmit={event => {
          event.preventDefault();
          const submitter = (event.nativeEvent as SubmitEvent).submitter as HTMLButtonElement;
          void submit(submitter?.value === 'test', event.currentTarget);
        }}
      >
        <fieldset className="settings-groups" disabled={locked} aria-label="连接配置">
          <ListGroup
            title="连接配置"
            headerAction={<span className="settings-hint">保存后生效</span>}
            footer={
              kind === 'git'
                ? '支持 GitHub 和其他 Git 仓库，会同步记录清单与图片原件。连接测试验证远端读取，推送权限在同步时验证。'
                : kind === 'webdav'
                  ? '有账号时建议使用应用专用密码。'
                  : undefined
            }
          >
            <ListRow>
              <SegmentedControl
                ariaLabel="同步目标"
                className="w-full"
                itemClassName="px-1"
                options={targets}
                value={kind}
                disabled={locked}
                onValueChange={option => {
                  setKind(option);
                  setVisible(false);
                  setNotice('');
                  setError('');
                  setInvalid('');
                }}
              />
            </ListRow>
            {target.kind === 'git' && (
              <>
                {field('url', '仓库地址', true)}
                {field('branch', '分支名称', true)}
                {field('path', '仓库文件夹')}
                <ListRow>
                  <label className="settings-field">
                    认证方式
                    <Select
                      value={target.authenticated ? 'https' : 'none'}
                      onChange={event => edit({ authenticated: event.target.value === 'https', username: '' })}
                    >
                      <option value="none">无认证</option>
                      <option value="https">HTTPS 令牌 / 密码</option>
                    </Select>
                  </label>
                </ListRow>
                {target.authenticated && field('username', '用户名')}
              </>
            )}
            {target.kind === 'webdav' && (
              <>
                {field('url', '服务地址', true)}
                {field('path', '远端路径')}
                {field('username', '用户名')}
              </>
            )}
            {target.kind === 's3' && (
              <>
                {field('endpoint', '服务端点', true)}
                {field('region', '区域', true)}
                {field('bucket', '存储桶', true)}
                {field('prefix', '对象前缀')}
                {field('accessKeyId', 'Access Key ID', true)}
                <ListRow
                  title="路径风格访问（Path Style）"
                  trailing={
                    <Switch
                      aria-label="路径风格访问（Path Style）"
                      checked={target.pathStyle}
                      disabled={locked}
                      onCheckedChange={checked => edit({ pathStyle: checked })}
                    />
                  }
                />
              </>
            )}
            {needsSecret && (
              <ListRow className="settings-row-stack">
                <div className="settings-field">
                  <label htmlFor="sync-secret">
                    {kind === 's3'
                      ? 'Secret Access Key'
                      : target.kind === 'git' && /(^|\.)github\.com$/i.test(target.url)
                        ? 'GitHub 令牌'
                        : '令牌 / 密码'}
                  </label>
                  <div className="secret-field">
                    <Input
                      id="sync-secret"
                      autoComplete="new-password"
                      spellCheck={false}
                      type={visible ? 'text' : 'password'}
                      required={!reusable}
                      placeholder={reusable ? '已保存凭据（留空保持不变）' : '输入新凭据'}
                      value={secret}
                      onChange={event => {
                        setSecrets({ ...secrets, [kind]: event.target.value });
                        setNotice('');
                      }}
                    />
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      aria-pressed={visible}
                      disabled={!secret}
                      onClick={() => setVisible(!visible)}
                    >
                      {visible ? '隐藏' : '显示'}新凭据
                    </Button>
                  </div>
                </div>
                {saved.hasSecret && !same && <p className="settings-hint">目标已变更，请重新输入凭据。</p>}
              </ListRow>
            )}
          </ListGroup>

          <ListGroup
            title="端到端加密"
            footer="同步会合并本机和远端改动，冲突时要求确认。网络请求使用「设置 → 网络与代理」。请将凭据填入专用字段。"
          >
            <ListRow
              title="使用数据加密"
              description="口令仅保存在本机凭据库，远端只能看到加密后的记录与图片。"
              trailing={
                <Switch
                  aria-label="使用数据加密"
                  checked={encrypted}
                  disabled={locked}
                  onCheckedChange={checked => {
                    setEncrypted(checked);
                    setNotice('');
                  }}
                />
              }
            />
            {encrypted && (
              <ListRow className="settings-row-stack">
                <div className="settings-field">
                  <label htmlFor="sync-passphrase">数据加密口令</label>
                  <div className="secret-field">
                    <Input
                      id="sync-passphrase"
                      autoComplete="new-password"
                      spellCheck={false}
                      type={encryptionVisible ? 'text' : 'password'}
                      required={!reusableEncryption}
                      placeholder={reusableEncryption ? '已保存口令（留空保持不变）' : '输入加密口令'}
                      value={encryptionPassphrase}
                      onChange={event => {
                        setEncryptionPassphrase(event.target.value);
                        setNotice('');
                      }}
                    />
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      aria-pressed={encryptionVisible}
                      disabled={!encryptionPassphrase}
                      onClick={() => setEncryptionVisible(!encryptionVisible)}
                    >
                      {encryptionVisible ? '隐藏' : '显示'}加密口令
                    </Button>
                  </div>
                </div>
                {saved.encrypted && !same && <p className="settings-hint">目标已变更，请重新输入数据加密口令。</p>}
                <p className="settings-hint">忘记口令后无法读取已加密的同步数据。</p>
              </ListRow>
            )}
          </ListGroup>

          <div className="settings-actions">
            <Button variant="outline" value="test">
              {testing ? '正在测试连接…' : '测试连接'}
            </Button>
            <Button disabled={!dirty} value="save">
              {model.saving ? '正在保存…' : '保存配置'}
            </Button>
          </div>
        </fieldset>
      </form>

      {notice && <p role="status">{notice}</p>}
      {error && !invalid && (
        <p role="alert" ref={revealDialogError}>
          {error}
        </p>
      )}
      {model.saveError && (
        <p role="alert" ref={revealDialogError}>
          {model.saveError}
        </p>
      )}
      {state.phase === 'preview' && state.preview && (
        <MergePreview
          key={state.preview}
          status={state}
          busy={model.busy}
          resolve={model.synchronize}
          timeZone={timeZone}
        />
      )}
    </div>
  );
}
