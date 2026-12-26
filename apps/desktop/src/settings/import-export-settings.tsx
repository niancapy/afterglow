import { useEffect, useMemo, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { SyncResolution, SyncStatus } from '../../src-tauri/src/sync/contract';
import { Button } from '../components/ui/button';
import { Icon } from '../components/ui/icon';
import { Input } from '../components/ui/input';
import { ListGroup, ListRow } from '../components/ui/list-group';
import { SegmentedControl } from '../components/ui/segmented-control';
import { Switch } from '../components/ui/switch';
import { Dialog, revealDialogError } from '../dialog';
import {
  cancelExternalImport,
  clearWereadKey,
  confirmExternalImport,
  exportCsv,
  EXTERNAL_IMPORT_PROGRESS_EVENT,
  getWereadKeyStatus,
  previewCsv,
  previewExternalImport,
  resolveCsv,
  saveWereadKey,
  type CsvExportCategory,
  type CsvIssue,
  type CsvPreview,
  type CsvResolution,
  type DoubanScope,
  type ExternalImportPreview,
  type ExternalImportProgress,
  type ExternalImportProgressPhase,
  type ExternalImportSelection,
  type WereadKeyState,
} from '../import-export-contract';
import { isAndroid } from '../platform';
import type { SettingsOperation } from '../settings';
import { MergePreview } from '../sync-settings';
import { CsvImportPreviewDialog, ExternalImportPreviewDialog } from './import-preview-dialog';

const WEREAD_SKILL_URL = 'https://weread.qq.com/r/weread-skills';

type BackupPreview = {
  token: string;
  added: number;
  identical: number;
  updated: number;
  conflicts: SyncStatus['conflicts'];
};

const csvCategories: readonly { value: CsvExportCategory; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'book', label: '书籍' },
  { value: 'screen', label: '影视' },
  { value: 'game', label: '游戏' },
];

const progressPhaseLabels: Record<ExternalImportProgressPhase, string> = {
  shelf: '正在读取书架目录',
  pages: '正在拉取公开页面',
  progress: '正在获取阅读进度',
  details: '正在补充作品资料',
  planning: '正在与本机书架比对',
  ready: '预览已就绪',
  committing: '正在合并入库',
  done: '同步完成',
  cancelled: '已取消',
  failed: '同步失败',
};

export function extractDoubanUserId(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const urlMatch = trimmed.match(/^(?:https?:\/\/)?(?:www\.|m\.)?douban\.com\/people\/([^/?#\s]+)/i);
  let candidate = trimmed;
  if (urlMatch) {
    try {
      candidate = decodeURIComponent(urlMatch[1]);
    } catch (error) {
      if (error instanceof URIError) return null;
      throw error;
    }
  }
  return candidate !== '.' && candidate !== '..' && /^[a-zA-Z0-9._-]{1,64}$/.test(candidate) ? candidate : null;
}

function validWereadKey(raw: string): string | null {
  const value = raw.trim();
  if (!value) return '请输入微信读书 Skill API Key。';
  if (!value.startsWith('wrk-') || value.length < 5) return 'API Key 应以 wrk- 开头，请检查是否复制完整。';
  if (value.length > 1024) return 'API Key 长度超出限制（最多 1024 字符）。';
  if (!/^[\x21-\x7e]+$/.test(value)) return 'API Key 只能包含可见 ASCII 字符，不能包含空格或换行。';
  return null;
}

function createJobId(prefix: 'douban' | 'weread') {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return `${prefix}-${crypto.randomUUID()}`;
  }
  return `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function isRateLimitedError(message: string) {
  return /(403|429|限流|受限|forbidden|rate[\s-]?limit)/i.test(message);
}

function RestoreCollection({ refresh }: { refresh: () => Promise<void> }) {
  const [source, setSource] = useState('');
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [count, setCount] = useState<number>();

  async function restore() {
    if (busy) return;
    setBusy(true);
    try {
      setCount(await invoke<number>('restore_collection', { source: source.trim() }));
      await refresh();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
      setConfirm(false);
    }
  }

  return (
    <div className="grid gap-3 pt-2">
      <p className="settings-hint">
        整份文件夹只能恢复到空库，请填写含 <code>library.json</code> 的文件夹路径。已有收藏时，请使用上方 JSON 备份导入。
      </p>
      <form
        className="flex flex-wrap items-end gap-2.5"
        onSubmit={event => {
          event.preventDefault();
          setError('');
          setCount(undefined);
          setConfirm(true);
        }}
      >
        <label className="grid min-w-0 flex-1 basis-56 gap-1.5 text-[length:var(--text-callout)] font-medium">
          备份文件夹路径
          <Input
            required
            spellCheck={false}
            placeholder="~/Backups/Afterglow"
            value={source}
            onChange={event => setSource(event.target.value)}
          />
        </label>
        <Button variant="outline" disabled={busy || !source.trim()}>
          恢复收藏
        </Button>
      </form>
      {error && (
        <p role="alert" ref={revealDialogError}>
          恢复失败：{error}
        </p>
      )}
      {count !== undefined && <p role="status">已恢复 {count} 部作品。</p>}
      {confirm && (
        <Dialog
          title="恢复收藏"
          close={() => {
            if (!busy) setConfirm(false);
          }}
        >
          <p>
            从 <strong className="break-all">{source.trim()}</strong> 恢复所有作品、记录和图片？
          </p>
          <div className="mt-4 flex flex-wrap justify-end gap-2">
            <Button data-autofocus variant="outline" disabled={busy} onClick={() => setConfirm(false)}>
              取消
            </Button>
            <Button disabled={busy} onClick={() => void restore()}>
              {busy ? '正在恢复…' : '确认恢复'}
            </Button>
          </div>
        </Dialog>
      )}
    </div>
  );
}

export function ImportExportSettingsSubpage({
  refresh,
  timeZone,
  operation,
  setOperation,
}: {
  refresh: () => Promise<void>;
  timeZone: string;
  operation: SettingsOperation;
  setOperation: (value: SettingsOperation) => void;
}) {
  const locked = operation !== null;
  const csvSectionRef = useRef<HTMLDivElement>(null);

  // --- 1. JSON 备份状态 ---
  const [backupPreview, setBackupPreview] = useState<BackupPreview | null>(null);
  const [backupNotice, setBackupNotice] = useState('');
  const [backupError, setBackupError] = useState('');

  async function transferBackup(action: 'export' | 'preview' | SyncResolution) {
    if (operation) return;
    setBackupError('');
    setBackupNotice('');
    setOperation('backup');
    try {
      if (action === 'export') {
        const count = await invoke<number | null>('export_backup');
        if (count !== null) setBackupNotice(`已导出 ${count} 部作品。`);
      } else if (action === 'preview') {
        setBackupPreview(await invoke<BackupPreview | null>('preview_backup'));
      } else if (backupPreview) {
        const result = await invoke<string | null>('resolve_backup', {
          token: backupPreview.token,
          resolution: action,
        });
        setBackupPreview(null);
        if (result) {
          setBackupNotice(result);
          await refresh();
        }
      }
    } catch (reason) {
      setBackupPreview(null);
      setBackupError(String(reason));
    } finally {
      setOperation(null);
    }
  }

  // --- 2. 本地 CSV 导入导出状态 ---
  const [csvCategory, setCsvCategory] = useState<CsvExportCategory>('all');
  const [csvPreview, setCsvPreview] = useState<CsvPreview | null>(null);
  const [csvNotice, setCsvNotice] = useState('');
  const [csvWarnings, setCsvWarnings] = useState<CsvIssue[]>([]);
  const [csvError, setCsvError] = useState('');
  const [csvBusy, setCsvBusy] = useState(false);

  async function handleExportCsv() {
    if (operation) return;
    setCsvError('');
    setCsvNotice('');
    setCsvWarnings([]);
    setCsvBusy(true);
    setOperation('import');
    try {
      const result = await exportCsv(csvCategory);
      if (result) {
        setCsvNotice(`已导出 ${result.rows} 条记录。`);
        setCsvWarnings(result.warnings);
      }
    } catch (reason) {
      setCsvError(`导出 CSV 失败：${String(reason)}`);
    } finally {
      setCsvBusy(false);
      setOperation(null);
    }
  }

  async function handlePreviewCsv() {
    if (operation) return;
    setCsvError('');
    setCsvNotice('');
    setCsvWarnings([]);
    setCsvBusy(true);
    setOperation('import');
    try {
      const result = await previewCsv();
      if (result) setCsvPreview(result);
    } catch (reason) {
      setCsvError(`解析 CSV 失败：${String(reason)}`);
    } finally {
      setCsvBusy(false);
      setOperation(null);
    }
  }

  async function handleResolveCsv(resolution: CsvResolution) {
    if (!csvPreview || operation) return;
    setCsvError('');
    setCsvBusy(true);
    setOperation('import');
    try {
      const result = await resolveCsv(csvPreview.token, resolution);
      setCsvPreview(null);
      if (result) {
        setCsvNotice(
          `CSV 导入完成：新增 ${result.added} 部、更新 ${result.updated} 部、跳过 ${result.skipped} 部。`
        );
        if (result.status === 'needsRecovery') {
          setCsvError('部分条目写入后需要检查恢复状态，请刷新收藏核对。');
        }
        await refresh();
      }
    } catch (reason) {
      setCsvPreview(null);
      setCsvError(`CSV 导入失败：${String(reason)}`);
    } finally {
      setCsvBusy(false);
      setOperation(null);
    }
  }

  // --- 3 & 4 公共外部同步进度与预览状态 ---
  const [externalPreview, setExternalPreview] = useState<ExternalImportPreview | null>(null);
  const [externalCommitting, setExternalCommitting] = useState(false);
  const [activeJob, setActiveJob] = useState<{
    jobId: string;
    source: 'douban' | 'weread';
    cancelling: boolean;
  } | null>(null);
  const [progress, setProgress] = useState<ExternalImportProgress | null>(null);
  const unlistenRef = useRef<UnlistenFn | null>(null);
  const seqRef = useRef(-1);

  useEffect(() => {
    return () => {
      unlistenRef.current?.();
      unlistenRef.current = null;
    };
  }, []);

  // --- 3. 豆瓣 ID 同步状态 ---
  const [doubanInput, setDoubanInput] = useState('');
  const [doubanScopes, setDoubanScopes] = useState({
    game: true,
    feed: true,
    book: false,
    screen: false,
  });
  const [doubanNotice, setDoubanNotice] = useState('');
  const [doubanError, setDoubanError] = useState('');

  const parsedDoubanId = useMemo(() => extractDoubanUserId(doubanInput), [doubanInput]);
  const doubanHasScope =
    doubanScopes.game || doubanScopes.feed || doubanScopes.book || doubanScopes.screen;

  function buildDoubanScopes(): DoubanScope[] {
    const actions = ['wish', 'do', 'collect'] as const;
    const list: DoubanScope[] = [];
    if (doubanScopes.game) {
      for (const action of actions) list.push({ category: 'game', action });
    }
    if (doubanScopes.book) {
      for (const action of actions) list.push({ category: 'book', action });
    }
    if (doubanScopes.screen) {
      for (const action of actions) list.push({ category: 'screen', action });
    }
    return list;
  }

  // --- 4. 微信读书同步状态 ---
  const [wereadStatus, setWereadStatus] = useState<WereadKeyState | 'loading' | 'unknown'>('loading');
  const [wereadStatusAttempt, setWereadStatusAttempt] = useState(0);
  const [wereadKeyInput, setWereadKeyInput] = useState('');
  const [confirmClearWeread, setConfirmClearWeread] = useState(false);
  const [wereadKeyNotice, setWereadKeyNotice] = useState('');
  const [wereadKeyError, setWereadKeyError] = useState('');
  const [copiedWereadUrl, setCopiedWereadUrl] = useState(false);
  const [includePrivate, setIncludePrivate] = useState(false);
  const [wereadNotice, setWereadNotice] = useState('');
  const [wereadError, setWereadError] = useState('');

  useEffect(() => {
    let active = true;
    getWereadKeyStatus()
      .then(result => {
        if (active) setWereadStatus(result.status);
      })
      .catch(() => {
        if (active) setWereadStatus('unknown');
      });
    return () => {
      active = false;
    };
  }, [wereadStatusAttempt]);

  async function handleSaveWereadKey() {
    if (locked) return;
    const validation = validWereadKey(wereadKeyInput);
    if (validation) {
      setWereadKeyError(validation);
      setWereadKeyNotice('');
      return;
    }
    const apiKey = wereadKeyInput.trim();
    setOperation('save');
    setWereadKeyError('');
    setWereadKeyNotice('');
    try {
      const next = await saveWereadKey(apiKey);
      setWereadKeyInput('');
      setWereadStatus(next.status);
      setWereadKeyNotice('微信读书 API Key 已安全保存。');
    } catch (reason) {
      setWereadKeyError(`保存 API Key 失败：${String(reason)}`);
    } finally {
      setOperation(null);
    }
  }

  async function handleClearWereadKey() {
    if (locked) return;
    setOperation('save');
    setWereadKeyError('');
    setWereadKeyNotice('');
    try {
      const next = await clearWereadKey();
      setWereadKeyInput('');
      setConfirmClearWeread(false);
      setWereadStatus(next.status);
      setWereadKeyNotice('微信读书 API Key 已清除。');
    } catch (reason) {
      setWereadKeyError(`清除 API Key 失败：${String(reason)}`);
    } finally {
      setOperation(null);
    }
  }

  async function copyWereadLink() {
    try {
      await navigator.clipboard.writeText(WEREAD_SKILL_URL);
      setCopiedWereadUrl(true);
      setTimeout(() => setCopiedWereadUrl(false), 2000);
    } catch {
      setCopiedWereadUrl(false);
    }
  }

  async function startExternalPreview(source: 'douban' | 'weread') {
    if (operation || activeJob) return;
    const jobId = createJobId(source);

    if (source === 'douban') {
      if (!parsedDoubanId || !doubanHasScope) return;
      setDoubanError('');
      setDoubanNotice('');
    } else {
      if (wereadStatus !== 'configured') return;
      setWereadError('');
      setWereadNotice('');
    }

    setProgress(null);
    seqRef.current = -1;
    setActiveJob({ jobId, source, cancelling: false });
    setOperation('import');

    let unlisten: UnlistenFn | undefined;
    try {
      // 必须先订阅进度事件，再发起预览拉取。
      if (isTauri()) {
        unlisten = await listen<ExternalImportProgress>(EXTERNAL_IMPORT_PROGRESS_EVENT, ({ payload }) => {
          if (payload.jobId !== jobId) return;
          if (payload.seq <= seqRef.current) return;
          seqRef.current = payload.seq;
          setProgress(payload);
        });
        unlistenRef.current = unlisten;
      }

      const request =
        source === 'douban'
          ? {
              kind: 'douban' as const,
              userId: parsedDoubanId!,
              scopes: buildDoubanScopes(),
              includeFeed: doubanScopes.feed,
            }
          : {
              kind: 'weread' as const,
              includePrivate,
            };

      const preview = await previewExternalImport(jobId, request);
      setExternalPreview(preview);
    } catch (reason) {
      const message = String(reason);
      if (message === '导入已取消') {
        if (source === 'douban') setDoubanNotice('已取消豆瓣拉取。');
        else setWereadNotice('已取消微信读书拉取。');
      } else if (source === 'douban') {
        setDoubanError(
          isRateLimitedError(message)
            ? `豆瓣请求受限（${message}）。你可以稍后重试，或使用上方「本地 CSV 导入」导入导出档案。`
            : `豆瓣拉取失败：${message}`
        );
      } else {
        setWereadError(`微信读书拉取失败：${message}`);
      }
    } finally {
      unlisten?.();
      unlistenRef.current = null;
      setActiveJob(null);
      setProgress(null);
      setOperation(null);
    }
  }

  async function handleCancelExternal() {
    if (!activeJob || activeJob.cancelling) return;
    setActiveJob(current => (current ? { ...current, cancelling: true } : null));
    try {
      const { status } = await cancelExternalImport(activeJob.jobId);
      if (status === 'stopping') return;
      if (status === 'cancelled') {
        setExternalPreview(current => current?.jobId === activeJob.jobId ? null : current);
      }
    } catch (reason) {
      const message = `取消拉取失败：${String(reason)}`;
      if (activeJob.source === 'douban') setDoubanError(message);
      else setWereadError(message);
    }
    setActiveJob(current => current?.jobId === activeJob.jobId ? { ...current, cancelling: false } : current);
  }

  async function dismissExternalPreview(preview: ExternalImportPreview) {
    setExternalPreview(null);
    setOperation('import');
    try {
      await cancelExternalImport(preview.jobId);
    } catch (reason) {
      const message = `撤销预览失败：${String(reason)}`;
      if (preview.source === 'douban') setDoubanError(message);
      else setWereadError(message);
    } finally {
      setOperation(null);
    }
  }

  async function handleConfirmExternal(
    selections: ExternalImportSelection[],
    acceptPartial: boolean
  ) {
    if (!externalPreview || operation) return;
    const source = externalPreview.source;
    setExternalCommitting(true);
    setOperation('import');
    try {
      const summary = await confirmExternalImport({
        token: externalPreview.token,
        acceptPartial,
        selections,
      });
      setExternalPreview(null);
      const text = `合并完成：新增 ${summary.added} 部、更新 ${summary.updated} 部、跳过 ${summary.skipped} 部${
        summary.partial ? '（部分结果）' : ''
      }。`;
      if (source === 'douban') {
        setDoubanNotice(text);
        if (summary.outcome === 'needs-recovery') {
          setDoubanError('部分条目写入后需要核对恢复状态，请检查书架。');
        }
      } else {
        setWereadNotice(text);
        if (summary.outcome === 'needs-recovery') {
          setWereadError('部分条目写入后需要核对恢复状态，请检查书架。');
        }
      }
      await refresh();
    } catch (reason) {
      setExternalPreview(null);
      const message = `合并入库失败：${String(reason)}`;
      if (source === 'douban') setDoubanError(message);
      else setWereadError(message);
    } finally {
      setExternalCommitting(false);
      setOperation(null);
    }
  }

  function renderExternalProgress(source: 'douban' | 'weread') {
    if (!activeJob || activeJob.source !== source) return null;
    const phaseText = progress ? progressPhaseLabels[progress.phase] : '正在连接并准备拉取…';
    const hasTotal = progress && progress.total !== null && progress.total > 0;
    const percent = hasTotal
      ? Math.min(100, Math.floor((progress.done / progress.total!) * 100))
      : null;

    return (
      <ListRow className="settings-row-stack">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span role="status" className="tnum text-[length:var(--text-callout)] font-medium">
            {phaseText}
            {hasTotal ? `（${progress.done}/${progress.total} · ${percent}%）` : ''}
            {progress && progress.unique > 0 ? ` · 已获取 ${progress.unique} 部` : ''}
          </span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={activeJob.cancelling || (progress !== null && !progress.cancellable)}
            onClick={() => void handleCancelExternal()}
          >
            {activeJob.cancelling ? '正在取消…' : '取消'}
          </Button>
        </div>
        <progress
          className="import-progress"
          aria-label={source === 'douban' ? '豆瓣同步拉取进度' : '微信读书同步拉取进度'}
          max={hasTotal ? progress.total! : undefined}
          value={hasTotal ? progress.done : undefined}
        />
      </ListRow>
    );
  }

  const wereadStatusLabel = {
    loading: '正在读取 API Key 状态…',
    unknown: '未能读取安全凭据库状态',
    missing: '未配置 API Key',
    configured: '已保存（原凭据已隐藏）',
    corrupt: '凭据已损坏，请重新保存或清除',
  }[wereadStatus];

  const hasWereadEntry = wereadStatus === 'configured' || wereadStatus === 'corrupt';

  return (
    <div className="settings-groups">
      {/* 卡片 1：本机 JSON 备份与恢复 */}
      <ListGroup
        title="本机 JSON 备份与恢复"
        footer="包含作品、进度、私人感想和封面图片，不含设置与凭据。手机和电脑通用，单文件上限 64 MiB。"
      >
        <ListRow
          icon="archive"
          title="JSON 备份"
          description="导出完整离线快照，或预览变更与冲突后合并恢复。"
        />
        <ListRow className="settings-actions">
          <Button
            type="button"
            variant="outline"
            disabled={locked}
            onClick={() => void transferBackup('preview')}
          >
            <Icon name="upload" size={16} />
            导入备份
          </Button>
          <Button
            type="button"
            variant="secondary"
            disabled={locked}
            onClick={() => void transferBackup('export')}
          >
            <Icon name="download" size={16} />
            导出备份
          </Button>
        </ListRow>
        {!isAndroid && (
          <ListRow>
            <details className="w-full">
              <summary>从旧版文件夹恢复空库</summary>
              <RestoreCollection refresh={refresh} />
            </details>
          </ListRow>
        )}
      </ListGroup>
      {operation === 'backup' && !backupPreview && <p role="status">正在处理备份…</p>}
      {backupNotice && <p role="status">{backupNotice}</p>}
      {backupError && (
        <p role="alert" ref={revealDialogError}>
          {backupError}
        </p>
      )}
      {backupPreview && (
        <MergePreview
          backup
          busy={operation === 'backup'}
          timeZone={timeZone}
          resolve={transferBackup}
          status={{
            conflicts: backupPreview.conflicts,
            message: `新增 ${backupPreview.added} 部，合并感想 ${backupPreview.updated} 部，重复 ${backupPreview.identical} 部，需选择版本 ${backupPreview.conflicts.length} 部。`,
          }}
        />
      )}

      {/* 卡片 2：本地 CSV 导入与导出（兼容二酉格式） */}
      <div ref={csvSectionRef} className="grid gap-2">
        <ListGroup
          title="本地 CSV 导入与导出（兼容二酉格式）"
          footer="导出为 UTF-8 BOM 格式，可直接用 Excel 打开；导入自动识别 UTF-8 / UTF-16 与二酉 24 列标准表头。"
        >
          <ListRow className="settings-row-stack">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="grid gap-0.5">
                <span className="font-medium text-foreground">导出 CSV 表格</span>
                <span className="settings-hint">按分类导出本机收藏记录。</span>
              </div>
              <SegmentedControl
                ariaLabel="CSV 导出分类"
                size="sm"
                options={csvCategories}
                value={csvCategory}
                disabled={locked}
                onValueChange={setCsvCategory}
              />
            </div>
            <div className="settings-actions">
              <Button
                type="button"
                variant="secondary"
                disabled={locked}
                onClick={() => void handleExportCsv()}
              >
                <Icon name="file-spreadsheet" size={16} />
                {csvBusy ? '正在处理…' : '导出 CSV 文件'}
              </Button>
            </div>
          </ListRow>
          <ListRow
            icon="upload"
            title="从 CSV 导入收藏"
            description="先解析预览新增、更新与待决定项，确认后再写入个人库。"
            trailing={
              <Button
                type="button"
                variant="outline"
                disabled={locked}
                onClick={() => void handlePreviewCsv()}
              >
                选择 CSV 文件
              </Button>
            }
          />
        </ListGroup>
        {csvNotice && <p role="status">{csvNotice}</p>}
        {csvError && (
          <p role="alert" ref={revealDialogError}>
            {csvError}
          </p>
        )}
        {csvWarnings.length > 0 && (
          <details className="import-warnings">
            <summary>查看 {csvWarnings.length} 条导出提醒</summary>
            <ul className="import-warning-list tnum">
              {csvWarnings.map((issue, index) => (
                <li key={`${issue.row}-${issue.code}-${index}`}>
                  第 {issue.row} 行{issue.column ? `（${issue.column}）` : ''}：{issue.message}
                </li>
              ))}
            </ul>
          </details>
        )}
      </div>

      {/* 卡片 3：豆瓣 ID 同步（公开主页拉取） */}
      <ListGroup
        title="豆瓣 ID 同步"
        footer="仅读取豆瓣公开主页与 RSS 动态，无需登录密码或 Cookie。软件内的网络代理仅作用于 Bangumi，豆瓣、微信读书同步与 Android 检查更新均为直连，Windows 检查更新默认沿用系统代理。"
      >
        <ListRow className="settings-row-stack">
          <label className="grid gap-1.5 font-medium text-foreground">
            豆瓣 ID 或个人主页链接
            <Input
              spellCheck={false}
              disabled={locked}
              placeholder="输入数字 ID、个性域名或 https://www.douban.com/people/..."
              value={doubanInput}
              onChange={event => {
                setDoubanInput(event.target.value);
                setDoubanError('');
              }}
            />
          </label>
          {doubanInput.trim() && (
            <p className={parsedDoubanId ? 'settings-hint tnum' : 'credential-warning text-[length:var(--text-footnote)]'}>
              {parsedDoubanId
                ? `已识别豆瓣 ID：${parsedDoubanId}`
                : '未能识别有效豆瓣 ID，请填写数字 ID、个性域名或完整主页链接。'}
            </p>
          )}
          <details className="credential-help m-0">
            <summary>如何找到我的豆瓣 ID？</summary>
            <ol className="mt-2 grid list-decimal gap-1.5 pl-5 text-[length:var(--text-footnote)]">
              <li>打开豆瓣网页版个人主页，地址栏中 <code>douban.com/people/</code> 后面的字段就是你的 ID（可直接整条粘贴）。</li>
              <li>或在豆瓣 App「我」页面头像下方查看个人 ID，确保想要同步的书影音游记录为公开可见。</li>
            </ol>
          </details>
        </ListRow>

        <ListRow className="settings-row-stack">
          <span className="font-medium text-foreground">拉取范围</span>
          <div className="scope-chips" role="group" aria-label="豆瓣拉取范围">
            <button
              type="button"
              className="scope-chip"
              aria-pressed={doubanScopes.game}
              disabled={locked}
              onClick={() => setDoubanScopes(current => ({ ...current, game: !current.game }))}
            >
              游戏（想玩/在玩/玩过）
            </button>
            <button
              type="button"
              className="scope-chip"
              aria-pressed={doubanScopes.feed}
              disabled={locked}
              onClick={() => setDoubanScopes(current => ({ ...current, feed: !current.feed }))}
            >
              近期公开动态（RSS）
            </button>
            <button
              type="button"
              className="scope-chip"
              aria-pressed={doubanScopes.book}
              disabled={locked}
              onClick={() => setDoubanScopes(current => ({ ...current, book: !current.book }))}
            >
              书籍（想读/在读/已读）
            </button>
            <button
              type="button"
              className="scope-chip"
              aria-pressed={doubanScopes.screen}
              disabled={locked}
              onClick={() => setDoubanScopes(current => ({ ...current, screen: !current.screen }))}
            >
              影视（想看/在看/看过）
            </button>
          </div>
          <div className="settings-actions">
            <Button
              type="button"
              disabled={locked || !parsedDoubanId || !doubanHasScope}
              onClick={() => void startExternalPreview('douban')}
            >
              <Icon name="refresh" size={16} />
              拉取预览
            </Button>
          </div>
        </ListRow>

        {renderExternalProgress('douban')}
      </ListGroup>
      {doubanNotice && <p role="status">{doubanNotice}</p>}
      {doubanError && (
        <p role="alert" ref={revealDialogError}>
          {doubanError}
        </p>
      )}

      {/* 卡片 4：微信读书同步（官方 Skill API Key） */}
      <ListGroup
        title="微信读书同步（官方 Skill API Key）"
        footer="API Key 仅存入系统安全凭据库，绝不写入 settings.json、备份文件或日志。"
      >
        <ListRow
          icon="shield"
          title="凭据状态"
          description={
            <span
              role="status"
              className={
                wereadStatus === 'corrupt'
                  ? 'credential-warning'
                  : wereadStatus === 'configured'
                    ? 'text-[color:var(--semantic-success)]'
                    : undefined
              }
            >
              {wereadStatusLabel}
            </span>
          }
          trailing={
            wereadStatus === 'unknown' ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={locked}
                onClick={() => {
                  setWereadStatus('loading');
                  setWereadStatusAttempt(count => count + 1);
                }}
              >
                重试读取
              </Button>
            ) : undefined
          }
        />

        <ListRow className="settings-row-stack">
          <label className="grid gap-1.5 font-medium text-foreground">
            微信读书 Skill API Key
            <Input
              type="password"
              autoComplete="new-password"
              spellCheck={false}
              disabled={locked || wereadStatus === 'loading' || wereadStatus === 'unknown'}
              placeholder={hasWereadEntry ? '输入新密钥以替换（wrk-...）' : 'wrk-...'}
              value={wereadKeyInput}
              onChange={event => {
                setWereadKeyInput(event.target.value);
                setWereadKeyError('');
              }}
            />
          </label>
          <div className="settings-actions">
            {hasWereadEntry && !confirmClearWeread && (
              <Button
                type="button"
                variant="ghost"
                className="mr-auto text-destructive"
                disabled={locked}
                onClick={() => setConfirmClearWeread(true)}
              >
                清除凭据
              </Button>
            )}
            {confirmClearWeread && (
              <div className="mr-auto flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={locked}
                  onClick={() => setConfirmClearWeread(false)}
                >
                  取消
                </Button>
                <Button
                  type="button"
                  variant="destructive"
                  size="sm"
                  disabled={locked}
                  onClick={() => void handleClearWereadKey()}
                >
                  确认清除
                </Button>
              </div>
            )}
            <Button
              type="button"
              variant="outline"
              disabled={
                locked ||
                !wereadKeyInput.trim() ||
                wereadStatus === 'loading' ||
                wereadStatus === 'unknown'
              }
              onClick={() => void handleSaveWereadKey()}
            >
              {operation === 'save' ? '处理中…' : hasWereadEntry ? '替换凭据' : '保存凭据'}
            </Button>
          </div>
          {wereadKeyNotice && <p role="status">{wereadKeyNotice}</p>}
          {wereadKeyError && (
            <p role="alert" ref={revealDialogError}>
              {wereadKeyError}
            </p>
          )}

          <details className="credential-help m-0">
            <summary>如何获取微信读书 API Key？</summary>
            <p className="mt-2 text-[length:var(--text-footnote)]">
              打开微信读书 App → 我 → 设置 → 微信读书 Skill，或在浏览器访问{' '}
              <code>{WEREAD_SKILL_URL}</code> 扫码生成以 <code>wrk-</code> 开头的密钥，复制后粘贴到上方输入框保存。
            </p>
            <div className="mt-2">
              <Button type="button" variant="outline" size="sm" onClick={() => void copyWereadLink()}>
                <Icon name={copiedWereadUrl ? 'check' : 'copy'} size={14} />
                {copiedWereadUrl ? '已复制链接' : '一键复制链接'}
              </Button>
            </div>
          </details>
        </ListRow>

        <ListRow
          title="包含私密书籍"
          description="默认关闭；开启后将一并拉取你在微信读书中设为私密的书架条目。"
          trailing={
            <Switch
              aria-label="包含私密书籍"
              checked={includePrivate}
              disabled={locked}
              onCheckedChange={setIncludePrivate}
            />
          }
        />

        <ListRow className="settings-row-end">
          <Button
            type="button"
            disabled={locked || wereadStatus !== 'configured'}
            onClick={() => void startExternalPreview('weread')}
          >
            <Icon name="book-open" size={16} />
            拉取书架与进度预览
          </Button>
        </ListRow>

        {renderExternalProgress('weread')}
      </ListGroup>
      {wereadNotice && <p role="status">{wereadNotice}</p>}
      {wereadError && (
        <p role="alert" ref={revealDialogError}>
          {wereadError}
        </p>
      )}

      {csvPreview && (
        <CsvImportPreviewDialog
          preview={csvPreview}
          busy={csvBusy}
          resolve={resolution => void handleResolveCsv(resolution)}
        />
      )}

      {externalPreview && (
        <ExternalImportPreviewDialog
          preview={externalPreview}
          busy={externalCommitting}
          onCancel={() => void dismissExternalPreview(externalPreview)}
          onConfirm={(selections, acceptPartial) =>
            void handleConfirmExternal(selections, acceptPartial)
          }
          onSwitchToCsv={
            externalPreview.source === 'douban'
              ? () => {
                  void dismissExternalPreview(externalPreview);
                  csvSectionRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' });
                }
              : undefined
          }
        />
      )}
    </div>
  );
}
