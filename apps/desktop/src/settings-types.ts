export const layouts = {
  compact: '紧凑列表',
  detail: '详细列表',
  grid4: '大卡片',
  grid5: '小卡片',
} as const;

export type Layout = keyof typeof layouts;

export type TimeZone = 'Asia/Shanghai' | 'UTC' | 'Asia/Tokyo';
export type ThemeMode = 'system' | 'light' | 'dark';
export type DefaultCategory = 'book' | 'screen' | 'game' | 'last';
export type ShelfDensity = 'comfortable' | 'compact';
export type ShelfSort = 'createdDesc' | 'updatedDesc' | 'titleAsc';
export type DefaultProgressMode = 'ask' | 'ongoing';
export type WeekStart = 'monday' | 'sunday';
export type StatsDefaultCategory = 'all' | 'book' | 'screen' | 'game';

export type Proxy =
  | { mode: 'system' | 'direct' }
  | { mode: 'custom'; ip: string; port: number };

export type DisabledSources = Partial<Record<'book' | 'screen' | 'game', string[]>>;

export type PreferencesSync = {
  enabled: boolean;
  target: unknown | null;
};

export type Preferences = {
  layout: Layout;
  timeZone: TimeZone;
  theme: ThemeMode;
  defaultCategory: DefaultCategory;
  shelfDensity: ShelfDensity;
  showVersionHint: boolean;
  showNotePreview: boolean;
  shelfSort: ShelfSort;
  defaultProgressMode: DefaultProgressMode;
  weekStart: WeekStart;
  statsDefaultCategory: StatsDefaultCategory;
  rememberSidebar: boolean;
  syncNotify: boolean;
  proxy: Proxy;
  sync?: PreferencesSync;
  sourceEnabled?: Record<string, boolean>;
  disabledSources?: DisabledSources;
};

export const defaultPreferences: Preferences = {
  layout: 'grid5',
  timeZone: 'Asia/Shanghai',
  theme: 'system',
  defaultCategory: 'book',
  shelfDensity: 'comfortable',
  showVersionHint: true,
  showNotePreview: true,
  shelfSort: 'createdDesc',
  defaultProgressMode: 'ask',
  weekStart: 'monday',
  statsDefaultCategory: 'all',
  rememberSidebar: true,
  syncNotify: true,
  proxy: { mode: 'system' },
  sync: { enabled: false, target: null },
  sourceEnabled: {},
  disabledSources: {},
};

export function normalizePreferences(raw?: Partial<Preferences> | null): Preferences {
  return {
    ...defaultPreferences,
    ...raw,
    proxy: raw?.proxy ?? defaultPreferences.proxy,
    sync: raw?.sync ?? defaultPreferences.sync,
    sourceEnabled: raw?.sourceEnabled ?? defaultPreferences.sourceEnabled,
    disabledSources: raw?.disabledSources ?? defaultPreferences.disabledSources,
  };
}

export function applyTheme(theme: ThemeMode): void {
  if (typeof document === 'undefined') return;
  const root = document.documentElement;
  if (theme === 'light' || theme === 'dark') {
    root.dataset.theme = theme;
  } else {
    delete root.dataset.theme;
  }
}
