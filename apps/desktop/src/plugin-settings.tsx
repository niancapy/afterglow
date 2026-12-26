import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { Button } from './components/ui/button';
import { Icon } from './components/ui/icon';
import { Input } from './components/ui/input';
import { Dialog } from './dialog';

export type StoredCredentialStatus = 'missing' | 'configured' | 'corrupt';
export type CredentialStatus = StoredCredentialStatus | 'loading' | 'unknown';

export function CredentialHeading({
  pluginId,
  name,
  actions,
  disabled,
  onStatusChange,
}: {
  pluginId: string;
  name: string;
  actions: HTMLDivElement | null;
  disabled: boolean;
  onStatusChange?: (pluginId: string, status: CredentialStatus) => void;
}) {
  const gear = useRef<HTMLButtonElement>(null);
  const [status, setStatus] = useState<CredentialStatus>('loading');
  const [attempt, setAttempt] = useState(0);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const statusRef = useRef<HTMLParagraphElement>(null);
  const clearRef = useRef<HTMLButtonElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const returnToClear = useRef(false);

  useLayoutEffect(() => {
    if (confirmClear) cancelRef.current?.focus();
    else if (returnToClear.current) {
      clearRef.current?.focus();
      returnToClear.current = false;
    }
  }, [confirmClear]);

  const [feedback, setFeedback] = useState('');
  const [error, setError] = useState('');
  const [clientId, setClientId] = useState('');
  const [clientSecret, setClientSecret] = useState('');

  useEffect(() => {
    let active = true;
    invoke<StoredCredentialStatus>('plugin_credential_status', { pluginId })
      .then(value => {
        if (active) {
          setStatus(value);
          onStatusChange?.(pluginId, value);
        }
      })
      .catch(() => {
        if (active) {
          setStatus('unknown');
          onStatusChange?.(pluginId, 'unknown');
        }
      });
    return () => {
      active = false;
    };
  }, [pluginId, attempt, onStatusChange]);

  function close() {
    if (busy) return;
    setConfirmClear(false);
    setOpen(false);
    setClientId('');
    setClientSecret('');
    setError('');
    setFeedback('');
  }

  const canEdit = status !== 'loading' && status !== 'unknown';
  const needsSetup = status === 'missing' || status === 'corrupt';
  const hasEntry = status === 'configured' || status === 'corrupt';

  async function update(clear: boolean) {
    if (busy || !canEdit || (clear && !hasEntry)) return;
    statusRef.current?.focus();
    setConfirmClear(false);
    setBusy(true);
    setError('');
    setFeedback('');
    try {
      if (clear) await invoke('clear_plugin_credentials', { pluginId });
      else await invoke('save_plugin_credentials', { pluginId, clientId, clientSecret });
      setClientId('');
      setClientSecret('');
      setFeedback(clear ? '凭据已清除' : hasEntry ? '凭据已替换' : '凭据已保存');
      setStatus('loading');
      setAttempt(previous => previous + 1);
    } catch {
      setError(clear ? '清除凭据失败，请重试。' : '保存凭据失败，请检查输入并重试。');
    } finally {
      setBusy(false);
    }
  }

  const statusText = {
    loading: '正在读取凭据状态…',
    unknown: '凭据状态未知',
    missing: '未配置 Twitch 凭据',
    corrupt: 'Twitch 凭据已损坏，无法使用',
    configured: '已配置 · 原凭据已隐藏',
  }[status];

  return (
    <>
      {actions &&
        needsSetup &&
        createPortal(
          <Button variant="outline" disabled={disabled} onClick={() => setOpen(true)}>
            <Icon name="alert-circle" className="credential-warning" />
            {name} · {statusText} · 配置
          </Button>,
          actions
        )}
      <div className="credential-row">
        <span role="status" className={needsSetup ? 'credential-warning' : 'settings-hint'}>
          {status === 'configured' ? 'Twitch 凭据已配置' : statusText}
        </span>
        <Button
          ref={gear}
          size="sm"
          variant="outline"
          disabled={disabled}
          aria-label={`${name} 配置凭据`}
          onClick={() => setOpen(true)}
        >
          <Icon name="settings" />
          配置凭据
        </Button>
      </div>
      {open && (
        <Dialog title={`${name} 配置`} close={close} fallbackFocus={gear}>
          <p className="mb-2 font-medium" role="status" ref={statusRef} tabIndex={-1}>
            {busy ? '正在更新凭据…' : statusText}
          </p>
          {error && <p role="alert">{error}</p>}
          {feedback && (
            <p className="mb-3" role="status">
              {feedback}
            </p>
          )}
          {status === 'unknown' && (
            <p role="alert">
              未能读取 Windows 凭据状态。{' '}
              <Button
                variant="outline"
                onClick={() => {
                  statusRef.current?.focus();
                  setStatus('loading');
                  setAttempt(previous => previous + 1);
                }}
                disabled={busy}
              >
                重试读取
              </Button>
            </p>
          )}
          <p className="settings-hint">
            请填写同一个 Twitch 应用的 Client ID 和 Client Secret，供 {name} 查询游戏资料。
          </p>
          <details className="credential-help">
            <summary className="cursor-pointer font-medium">如何获取 Twitch 应用凭据？</summary>
            <p className="mt-2">
              已有应用？打开 dev.twitch.tv/console/apps，直接选择应用的 Manage，复制 Client ID。已有 Secret
              可直接使用；需要生成时点 New Secret，确认后立即复制。生成新 Secret 会使旧 Secret 失效。
            </p>
            <p className="mt-3 font-medium">首次注册应用</p>
            <ol className="mt-2 grid list-decimal gap-2 pl-6">
              <li>登录 Twitch，在 twitch.tv/settings/security 启用双重验证（2FA）。</li>
              <li>
                打开 dev.twitch.tv/console/apps。选 Register Your Application，填写应用名称，OAuth Redirect URLs 填
                http://localhost 并添加。IGDB 不使用此回调地址。
              </li>
              <li>按用途选择应用类别，Client Type 选 Confidential（机密），完成验证并点 Create。</li>
              <li>回到应用列表，按上面的 Manage 步骤取得 Client ID 和 Secret。</li>
              <li>将这两项分别填入下方对应字段，再保存凭据。</li>
            </ol>
          </details>
          <fieldset
            className="credential-fields grid gap-3"
            aria-busy={busy}
            disabled={!canEdit || busy || confirmClear}
          >
            <legend>Twitch 应用凭据</legend>
            <label>
              Twitch Client ID
              <Input
                type="password"
                autoComplete="off"
                maxLength={256}
                value={clientId}
                onChange={e => setClientId(e.target.value)}
              />
            </label>
            <label>
              Twitch Client Secret
              <Input
                type="password"
                autoComplete="new-password"
                maxLength={256}
                value={clientSecret}
                onChange={e => setClientSecret(e.target.value)}
              />
            </label>
            <div className="settings-actions">
              <Button
                ref={clearRef}
                variant="ghost"
                className="text-destructive mr-auto"
                disabled={!hasEntry}
                onClick={() => setConfirmClear(true)}
              >
                清除凭据
              </Button>
              <Button disabled={!clientId.trim() || !clientSecret.trim()} onClick={() => void update(false)}>
                {hasEntry ? '替换凭据' : '保存凭据'}
              </Button>
            </div>
          </fieldset>
          {confirmClear && (
            <div role="group" aria-label="确认清除凭据" className="mt-3 grid gap-2">
              <p>清除后，需要重新填写 Twitch 凭据才能使用 {name}。</p>
              <div className="flex flex-wrap gap-2">
                <Button
                  ref={cancelRef}
                  variant="outline"
                  onClick={() => {
                    returnToClear.current = true;
                    setConfirmClear(false);
                  }}
                >
                  取消
                </Button>
                <Button variant="destructive" onClick={() => void update(true)}>
                  确认清除
                </Button>
              </div>
            </div>
          )}
        </Dialog>
      )}
    </>
  );
}
