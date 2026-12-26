import { Button } from '../components/ui/button';
import { Icon } from '../components/ui/icon';
import { ListGroup, ListRow } from '../components/ui/list-group';
import type { AppUpdate } from '../update';
import { version } from '../../package.json';

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1048576).toFixed(1)} MB`;
}

export function UpdatePanel({ update, close }: { update: AppUpdate; close?: () => void }) {
  const { state, check, download, cancel, install, openAndroid } = update;
  const release = 'release' in state ? state.release : null;
  const unavailable = state.status === 'unavailable' ? state.info : null;
  const isAndroidRelease = release?.platform === 'android';
  const progress = state.status === 'downloading' ? state.progress : null;
  const ready = state.status === 'downloaded' || state.status === 'install-error';
  const canDownloadWindows = (state.status === 'available' || state.status === 'download-error') && release?.platform === 'windows';
  const showDetails = Boolean(release || unavailable);

  return (
    <div className="update-panel" data-compact={!showDetails || undefined}>
      {state.status === 'idle' && <span className="tnum">Afterglow v{version}</span>}
      {state.status === 'checking' && <p role="status">正在检查更新…</p>}
      {state.status === 'up-to-date' && (
        <p role="status" className="tnum">当前已是最新版本 v{state.currentVersion}。</p>
      )}
      {state.status === 'check-error' && (
        <p role="alert">更新检查失败：{state.error}</p>
      )}

      {release && (
        <>
          <p className="tnum flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
            <span>
              当前版本 v{release.currentVersion} → <strong>v{release.version}</strong>
            </span>
            {release.publishedAt && (
              <time className="settings-hint" dateTime={release.publishedAt}>
                {new Date(release.publishedAt).toLocaleString('zh-CN', { dateStyle: 'medium', timeStyle: 'short' })} 发布
              </time>
            )}
          </p>
          {isAndroidRelease && (
            <p className="settings-hint tnum mt-1">
              安装包：{release.assetName}（{formatBytes(release.assetSize)}）
            </p>
          )}
          <div className="update-notes" tabIndex={0} role="region" aria-label="改动说明">
            <h4 className="mb-1 font-semibold">改动说明</h4>
            <p>{release.notes.trim() || '本次更新未附带详细说明'}</p>
          </div>
        </>
      )}

      {unavailable && (
        <>
          <p className="tnum flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
            <span>
              当前版本 v{unavailable.currentVersion} → <strong>v{unavailable.version}</strong>
            </span>
            {unavailable.publishedAt && (
              <time className="settings-hint" dateTime={unavailable.publishedAt}>
                {new Date(unavailable.publishedAt).toLocaleString('zh-CN', { dateStyle: 'medium', timeStyle: 'short' })} 发布
              </time>
            )}
          </p>
          <p role="status" className="mt-2 text-[color:var(--semantic-warning)] font-medium">
            {unavailable.reason.trim() || '此版本暂无适用的 Android 安装包'}
          </p>
          <div className="update-notes" tabIndex={0} role="region" aria-label="改动说明">
            <h4 className="mb-1 font-semibold">改动说明</h4>
            <p>{unavailable.notes.trim() || '本次更新未附带详细说明'}</p>
          </div>
        </>
      )}

      {progress && (
        <div className="tnum grid gap-1.5 mt-3">
          <p role="status">
            已下载 {(progress.downloaded / 1048576).toFixed(1)} MB
            {progress.total ? ` · ${Math.floor((progress.downloaded / progress.total) * 100)}%` : null}
          </p>
          <progress
            aria-label="更新下载进度"
            max={progress.total || undefined}
            value={progress.total ? progress.downloaded : undefined}
          />
        </div>
      )}

      {state.status === 'downloading' && state.cancelError && (
        <p role="alert" className="mt-2">取消下载失败：{state.cancelError}</p>
      )}
      {state.status === 'download-error' && (
        <p role="alert" className="mt-2">下载更新失败：{state.error}</p>
      )}
      {state.status === 'available' && state.openError && (
        <p role="alert" className="mt-2">打开浏览器下载失败：{state.openError}</p>
      )}
      {state.status === 'downloaded' && (
        <p role="status" className="mt-2">
          安装包已通过 SHA-256 校验。确认后将自动打开安装程序，若 Afterglow 正在运行，将先自动关闭，安装完成后自动重新打开 Afterglow。
        </p>
      )}
      {state.status === 'install-error' && (
        <p role="alert" className="mt-2">打开安装程序失败：{state.error}</p>
      )}
      {state.status === 'installing' && (
        <p role="status" className="mt-2">
          正在打开安装程序，安装时将自动关闭当前应用并在完成后重新打开…
        </p>
      )}

      {state.status !== 'installing' && (
        <div className="settings-actions mt-3">
          {!close && (!showDetails || canDownloadWindows || isAndroidRelease || Boolean(unavailable)) && (
            <Button
              variant="outline"
              disabled={state.status === 'checking'}
              onClick={() => void check({ manual: true })}
            >
              <Icon name="refresh" />
              {state.status === 'check-error' ? '重新检查' : '检查更新'}
            </Button>
          )}
          {close && (
            <Button variant="outline" data-autofocus onClick={close}>
              {ready ? '稍后安装' : state.status === 'downloading' ? '后台下载' : '稍后'}
            </Button>
          )}
          {canDownloadWindows && (
            <Button onClick={() => void download()}>
              {state.status === 'download-error' ? '重试下载' : '立即下载更新'}
            </Button>
          )}
          {state.status === 'available' && isAndroidRelease && (
            <Button disabled={state.opening} onClick={() => void openAndroid()}>
              <Icon name="download" />
              {state.opening ? '正在打开浏览器…' : '在浏览器下载 APK'}
            </Button>
          )}
          {state.status === 'downloading' && (
            <Button
              variant="outline"
              disabled={!progress || state.cancelling}
              onClick={() => void cancel()}
            >
              {state.cancelling ? '正在取消…' : '取消下载'}
            </Button>
          )}
          {state.status === 'install-error' && (
            <Button variant="outline" onClick={() => void download()}>
              重新下载
            </Button>
          )}
          {ready && (
            <Button onClick={() => void install()}>
              {state.status === 'install-error' ? '重试安装' : '立即安装'}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

export function UpdateSettingsSubpage({ update }: { update: AppUpdate }) {
  return (
    <div className="settings-groups">
      <ListGroup title="应用更新" footer="更新检查仅访问 GitHub Releases 官方发布渠道，校验通过后才允许安装。">
        <ListRow>
          <UpdatePanel update={update} />
        </ListRow>
      </ListGroup>
    </div>
  );
}
