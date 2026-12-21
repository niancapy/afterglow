export type SyncTarget =
  | { kind: 'git'; url: string; branch: string; path: string; username: string; authenticated: boolean }
  | { kind: 'webdav'; url: string; path: string; username: string }
  | { kind: 's3'; endpoint: string; region: string; bucket: string; prefix: string; accessKeyId: string; pathStyle: boolean };

export type SyncSettings = { enabled: boolean; target: SyncTarget | null; hasSecret: boolean; encrypted: boolean };
export type SyncSize = {recordBytes:number; assetBytes:number; assetCount:number; largestAssetBytes:number; limitBytes:number; totalAssetLimitBytes:number};
export type SyncSide = 'local' | 'remote';
export type SyncResolution =
  | { action: 'select'; choices: Record<string, SyncSide> }
  | { action: 'all'; side: SyncSide }
  | { action: 'cancel' };

export type SyncWork = {
  title: string;
  eventCount: number;
  roundCount: number;
  latestEventMs: number | null;
  lastNote: string | null;
};

export type SyncStatus = {
  phase: 'disabled' | 'unconfigured' | 'ready' | 'running' | 'preview' | 'success' | 'error';
  localApplied?: boolean;
  lastSuccessMs: number | null;
  message: string | null;
  preview: string | null;
  conflicts: { key: string; label:string; localValue:string; remoteValue:string; local: SyncWork | null; remote: SyncWork | null }[];
};

export type SyncCommands = {
  get_sync_settings: [args: {}, result: SyncSettings];
  get_sync_size: [args: {}, result: SyncSize];
  save_sync_settings: [args: { enabled: boolean; target: SyncTarget | null; encrypted: boolean; secret?: string | null; encryptionPassphrase?: string | null }, result: SyncSettings];
  test_sync_connection: [args: { target: SyncTarget; secret?: string | null }, result: null];
  get_sync_status: [args: {}, result: SyncStatus];
  run_sync: [args: {}, result: SyncStatus];
  resolve_sync: [args: { preview: string; resolution: SyncResolution }, result: SyncStatus];
};
