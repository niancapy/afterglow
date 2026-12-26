import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { categories, type Category } from './collect';
import { Button } from './components/ui/button';
import { ListGroup, ListRow } from './components/ui/list-group';
import { Dialog } from './dialog';
import { CredentialHeading, type CredentialStatus } from './plugin-settings';
import type { Preferences } from './settings';

export type Source = {
  id: string;
  name: string;
  description: string;
  version?: string | null;
  auth: 'none' | 'twitch';
  categories: Category[];
  discover?: boolean;
};

export function useSources() {
  const [sources, setSources] = useState<Source[]>();
  const [error, setError] = useState('');
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let active = true;
    invoke<Source[]>('list_sources')
      .then(list => {
        if (active) setSources(list);
      })
      .catch(reason => {
        if (active) setError(`读取数据源失败：${reason}`);
      });
    return () => {
      active = false;
    };
  }, [attempt]);
  const notice = error ? (
    <p role="alert">
      {error}{' '}
      <Button
        variant="outline"
        onClick={() => {
          setError('');
          retry(count => count + 1);
        }}
      >
        重试
      </Button>
    </p>
  ) : (
    !sources && <p role="status">正在读取数据源…</p>
  );
  return { sources, notice };
}

export function SourceManagement({
  enabled = {},
  saving,
  save,
  error,
  onCredentialStatusChange,
}: {
  enabled: Preferences['sourceEnabled'];
  saving: boolean;
  save: (changes: Record<string, boolean>) => void;
  error?: string;
  onCredentialStatusChange?: (pluginId: string, status: CredentialStatus) => void;
}) {
  const { sources, notice } = useSources();
  const [credentialActions, setCredentialActions] = useState<HTMLDivElement | null>(null);
  const [draft, setDraft] = useState<Record<string, boolean>>({});
  const changes = Object.fromEntries(
    Object.entries(draft).filter(([id, checked]) => checked !== (enabled[id] ?? true))
  );
  const hasChanges = Object.keys(changes).length > 0;
  const [submitted, setSubmitted] = useState<Record<string, boolean>>();
  const confirmed =
    submitted &&
    !saving &&
    Object.entries(submitted).every(([id, checked]) => (enabled[id] ?? true) === checked);

  useEffect(() => {
    if (!confirmed) return;
    const timer = setTimeout(() => setSubmitted(undefined), 2500);
    return () => clearTimeout(timer);
  }, [confirmed]);

  const handleCredentialChange = useCallback(
    (pluginId: string) => (status: CredentialStatus) => {
      onCredentialStatusChange?.(pluginId, status);
    },
    [onCredentialStatusChange]
  );

  return (
    <div className="settings-groups">
      <div className="grid gap-2">
        <p className="settings-hint px-1">
          停用后，所有类别都会停止向该来源发起新请求。已收藏的作品仍可查看和续记。
        </p>
        <div ref={setCredentialActions} className="credential-shortcuts" />
        {notice}
      </div>

      {sources && (
        <ListGroup
          role="group"
          aria-label="启用的数据源"
          title="启用的数据源"
          headerAction={<span className="settings-hint">保存后生效</span>}
        >
          {sources.map(source => {
            const saved = enabled[source.id] ?? true;
            const checked = draft[source.id] ?? saved;
            const label =
              checked === saved ? (saved ? '已启用' : '已停用') : `待保存 · ${checked ? '启用' : '停用'}`;
            return (
              <ListRow key={source.id} role="region" aria-label={source.name} className="source-row">
                <h3>{source.name}</h3>
                <label className="source-toggle" data-pending={checked !== saved || undefined}>
                  <span id={`enabled-${source.id}`}>{label}</span>
                  <input
                    className="settings-switch"
                    type="checkbox"
                    disabled={saving}
                    aria-label={source.name}
                    aria-describedby={`enabled-${source.id}`}
                    checked={checked}
                    onChange={event => {
                      setSubmitted(undefined);
                      setDraft({ ...draft, [source.id]: event.target.checked });
                    }}
                  />
                </label>
                <p>{source.description}</p>
                <div className="source-meta settings-hint">
                  <span>支持类别：{source.categories.map(category => categories[category]).join('、')}</span>
                  {source.version && <span className="tnum">版本 {source.version}</span>}
                </div>
                {source.auth === 'twitch' && (
                  <CredentialHeading
                    pluginId={source.id}
                    name={source.name}
                    actions={credentialActions}
                    disabled={saving}
                    onStatusChange={handleCredentialChange(source.id)}
                  />
                )}
              </ListRow>
            );
          })}
        </ListGroup>
      )}

      {sources && (
        <footer className="source-actions">
          {error ? (
            <p role="alert">{error}</p>
          ) : (
            <span role="status">
              {confirmed ? '数据源设置已保存' : hasChanges && '有未保存的更改'}
            </span>
          )}
          <Button
            disabled={!hasChanges}
            aria-disabled={saving || undefined}
            onClick={() => {
              if (saving) return;
              setSubmitted(changes);
              save(changes);
            }}
          >
            {saving ? '保存中…' : '保存'}
          </Button>
        </footer>
      )}
    </div>
  );
}

export function SearchSourceDialog({
  value,
  saved,
  close,
}: {
  value: Preferences;
  saved: (next: Preferences) => void;
  close: () => void;
}) {
  const { sources, notice } = useSources();
  const [disabled, setDisabled] = useState(value.disabledSources ?? {});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  function toggle(category: Category, id: string, enabled: boolean) {
    setDisabled(previous => {
      const ids = previous[category] ?? [];
      return { ...previous, [category]: enabled ? ids.filter(source => source !== id) : [...ids, id] };
    });
  }

  async function save() {
    setSaving(true);
    setError('');
    try {
      const changes = Object.fromEntries(
        (Object.keys(categories) as Category[])
          .filter(
            category =>
              JSON.stringify(disabled[category] ?? []) !== JSON.stringify(value.disabledSources?.[category] ?? [])
          )
          .map(category => [category, disabled[category]])
      );
      if (Object.keys(changes).length) {
        saved(await invoke<Preferences>('save_settings', { value: { disabledSources: changes } }));
      }
      close();
    } catch (reason) {
      setError(`保存数据源失败：${reason}`);
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog
      title="搜索数据源"
      close={() => {
        if (!saving) close();
      }}
    >
      {notice}
      {sources && (
        <div className="source-groups">
          {(Object.keys(categories) as Category[]).map(category => (
            <fieldset key={category} disabled={saving}>
              <legend>{categories[category]}</legend>
              <div className="source-options">
                {sources
                  .filter(source => source.categories.includes(category))
                  .map(source => {
                    const globallyOff = value.sourceEnabled?.[source.id] === false;
                    return (
                      <label key={source.id}>
                        <input
                          type="checkbox"
                          disabled={globallyOff}
                          checked={!globallyOff && !disabled[category]?.includes(source.id)}
                          onChange={event => toggle(category, source.id, event.target.checked)}
                        />
                        {source.name}
                        {globallyOff && '（已在设置中停用）'}
                      </label>
                    );
                  })}
              </div>
            </fieldset>
          ))}
        </div>
      )}
      {error && (
        <p role="alert" className="mt-3 text-[length:var(--text-callout)] text-destructive">
          {error}
        </p>
      )}
      <footer className="mt-6 flex justify-end border-t pt-4">
        <Button disabled={saving || !sources} onClick={() => void save()}>
          {saving ? '保存中…' : '保存'}
        </Button>
      </footer>
    </Dialog>
  );
}
