import { invoke } from '@tauri-apps/api/core';

/* ==========================================================================
   Section 2: 双端检查更新 IPC 契约（update.rs / update.ts）
   ========================================================================== */

export type UpdateUpToDate = {
  status: 'up-to-date';
  currentVersion: string;
};

export type WindowsUpdateAvailable = {
  status: 'available';
  platform: 'windows';
  currentVersion: string;
  version: string;
  notes: string;
  publishedAt: string | null;
  releaseUrl?: string;
  assetName: string;
  assetSize: number;
  sha256: string;
};

export type AndroidUpdateAvailable = {
  status: 'available';
  platform: 'android';
  currentVersion: string;
  version: string;
  notes: string;
  publishedAt: string | null;
  releaseUrl: string;
  assetName: string;
  assetSize: number;
  downloadUrl: string;
};

export type AndroidUpdateUnavailable = {
  status: 'unavailable';
  platform: 'android';
  currentVersion: string;
  version: string;
  notes: string;
  publishedAt: string | null;
  releaseUrl: string;
  reason: string;
};

export type AppUpdateCheckResult =
  | UpdateUpToDate
  | WindowsUpdateAvailable
  | AndroidUpdateAvailable
  | AndroidUpdateUnavailable;

export function checkAppUpdate(): Promise<AppUpdateCheckResult> {
  return invoke<AppUpdateCheckResult>('check_app_update', {});
}

export function openAndroidUpdate(version: string): Promise<void> {
  return invoke<void>('open_android_update', { version });
}

/* ==========================================================================
   Section 3: 本地 CSV 导入导出 IPC 契约（方案 A · 二酉 24 列兼容）
   ========================================================================== */

export const CSV_HEADERS = [
  '标题',
  '副标题',
  '作者/演员/歌手',
  '出版社/导演/编剧',
  '译者',
  '出版发行日期',
  '类型',
  '状态',
  '评分',
  '开始时间',
  '结束时间',
  '刷数',
  '全部时间段',
  '标签',
  '来源',
  '渠道',
  '封面链接',
  '简介',
  '页数',
  '时长(分钟)',
  '集数',
  '感想条数',
  '创建时间',
  'ID',
] as const;

export type CsvExportCategory = 'all' | 'book' | 'screen' | 'game';

export type CsvIssue = {
  row: number;
  column: string | null;
  code: string;
  message: string;
};

export type CsvChoice = {
  id: string;
  label: string;
};

export type CsvDecision = {
  row: number;
  id: string;
  title: string;
  reason: string;
  choices: CsvChoice[];
  defaultChoiceId: string;
};

export type CsvPreview = {
  token: string;
  total: number;
  added: number;
  updated: number;
  skipped: number;
  identical: number;
  pending: number;
  warnings: CsvIssue[];
  decisions: CsvDecision[];
};

export type CsvResolution =
  | { action: 'cancel' }
  | { action: 'apply'; choices: Record<string, string> };

export type CsvResult = {
  added: number;
  updated: number;
  skipped: number;
  status: 'complete' | 'needsRecovery';
};

export type CsvExport = {
  rows: number;
  warnings: CsvIssue[];
};

export function previewCsv(): Promise<CsvPreview | null> {
  return invoke<CsvPreview | null>('preview_csv', {});
}

export function resolveCsv(token: string, resolution: CsvResolution): Promise<CsvResult | null> {
  return invoke<CsvResult | null>('resolve_csv', { token, resolution });
}

export function exportCsv(category?: CsvExportCategory): Promise<CsvExport | null> {
  return invoke<CsvExport | null>('export_csv', category ? { category } : {});
}

/* ==========================================================================
   Section 4: 微信读书与豆瓣 ID 同步 IPC 契约（双端注册）
   ========================================================================== */

export const EXTERNAL_IMPORT_PROGRESS_EVENT = 'afterglow-import-progress' as const;

export type WereadKeyState = 'missing' | 'configured' | 'corrupt';

export type WereadKeyStatus = {
  status: WereadKeyState;
};

export type ExternalCategory = 'book' | 'screen' | 'game';
export type DoubanAction = 'wish' | 'do' | 'collect';

export type DoubanScope = {
  category: ExternalCategory;
  action: DoubanAction;
};

export type ExternalImportRequest =
  | { kind: 'weread'; includePrivate: boolean }
  | { kind: 'douban'; userId: string; scopes: DoubanScope[]; includeFeed: boolean };

export type ExternalDecision = 'apply' | 'metadata-only' | 'advance' | 'skip';
export type ExternalWorkState = 'wanted' | 'active' | 'completed';

export type ExternalImportSelection = {
  rowId: string;
  decision: ExternalDecision;
};

export type ExternalPreviewRow = {
  rowId: string;
  sourceRef: string | null;
  category: ExternalCategory | null;
  title: string;
  subtitle: string | null;
  before: ExternalWorkState | null;
  after: ExternalWorkState | null;
  beforePercent: number | null;
  afterPercent: number | null;
  markedOn: string | null;
  changes: string[];
  reasons: string[];
  result: 'added' | 'updated' | 'unchanged' | 'conflict' | 'skipped';
  allowed: ExternalDecision[];
  defaultDecision: ExternalDecision;
};

export type ExternalImportPreview = {
  jobId: string;
  token: string;
  source: 'weread' | 'douban';
  partial: boolean;
  counts: {
    added: number;
    updated: number;
    unchanged: number;
    conflicts: number;
    skipped: number;
    duplicates: number;
  };
  rows: ExternalPreviewRow[];
  warnings: string[];
  expiresAtMs: number;
};

export type ExternalImportSummary = {
  jobId: string;
  outcome: 'complete' | 'needs-recovery';
  partial: boolean;
  added: number;
  updated: number;
  unchanged: number;
  skipped: number;
  duplicates: number;
  warnings: string[];
};

export type ExternalImportProgressPhase =
  | 'shelf'
  | 'pages'
  | 'progress'
  | 'details'
  | 'planning'
  | 'ready'
  | 'committing'
  | 'done'
  | 'cancelled'
  | 'failed';

export type ExternalImportProgress = {
  jobId: string;
  seq: number;
  source: 'weread' | 'douban';
  phase: ExternalImportProgressPhase;
  done: number;
  total: number | null;
  received: number;
  unique: number;
  cancellable: boolean;
};

export type ExternalImportCancelResult = {
  status: 'cancelled' | 'stopping' | 'committing' | 'idle';
};

export type ImportExportCommands = {
  check_app_update: [args: Record<string, never>, result: AppUpdateCheckResult];
  open_android_update: [args: { version: string }, result: void];
  preview_csv: [args: Record<string, never>, result: CsvPreview | null];
  resolve_csv: [args: { token: string; resolution: CsvResolution }, result: CsvResult | null];
  export_csv: [args: { category?: CsvExportCategory }, result: CsvExport | null];
  weread_key_status: [args: Record<string, never>, result: WereadKeyStatus];
  save_weread_key: [args: { apiKey: string }, result: WereadKeyStatus];
  clear_weread_key: [args: Record<string, never>, result: WereadKeyStatus];
  preview_external_import: [
    args: { jobId: string; request: ExternalImportRequest },
    result: ExternalImportPreview,
  ];
  confirm_external_import: [
    args: { token: string; acceptPartial: boolean; selections: ExternalImportSelection[] },
    result: ExternalImportSummary,
  ];
  cancel_external_import: [args: { jobId: string }, result: ExternalImportCancelResult];
};

export function getWereadKeyStatus(): Promise<WereadKeyStatus> {
  return invoke<WereadKeyStatus>('weread_key_status', {});
}

export function saveWereadKey(apiKey: string): Promise<WereadKeyStatus> {
  return invoke<WereadKeyStatus>('save_weread_key', { apiKey });
}

export function clearWereadKey(): Promise<WereadKeyStatus> {
  return invoke<WereadKeyStatus>('clear_weread_key', {});
}

export function previewExternalImport(
  jobId: string,
  request: ExternalImportRequest
): Promise<ExternalImportPreview> {
  return invoke<ExternalImportPreview>('preview_external_import', { jobId, request });
}

export function confirmExternalImport(args: {
  token: string;
  acceptPartial: boolean;
  selections: ExternalImportSelection[];
}): Promise<ExternalImportSummary> {
  return invoke<ExternalImportSummary>('confirm_external_import', args);
}

export function cancelExternalImport(jobId: string): Promise<ExternalImportCancelResult> {
  return invoke<ExternalImportCancelResult>('cancel_external_import', { jobId });
}
