import { useState, type ReactNode } from 'react';
import { Button } from '../components/ui/button';
import { Input } from '../components/ui/input';
import { ListGroup, ListRow } from '../components/ui/list-group';
import type { Proxy } from '../settings-types';

const proxyModes = {
  system: '使用系统代理',
  direct: '不使用代理',
  custom: '自定义代理',
} as const;

export const proxySummaryLabels: Record<Proxy['mode'], string> = {
  system: '系统代理',
  direct: '直连',
  custom: '自定义代理',
};

function validIp(ip: string) {
  if (ip.includes(':')) {
    if (!/^[a-f\d:.]+$/i.test(ip)) return false;
    try {
      return new URL(`http://[${ip}]/`).hostname.startsWith('[');
    } catch (error) {
      if (error instanceof TypeError) return false;
      throw error;
    }
  }
  const parts = ip.split('.');
  return parts.length === 4 && parts.every(part => /^(0|[1-9]\d{0,2})$/.test(part) && Number(part) <= 255);
}

export function ProxySettingsSubpage({
  value,
  saving,
  save,
  feedback,
}: {
  value: Proxy;
  saving: boolean;
  save: (proxy: Proxy) => void;
  feedback?: ReactNode;
}) {
  const [mode, setMode] = useState(value.mode);
  const [ip, setIp] = useState(value.mode === 'custom' ? value.ip : '');
  const [port, setPort] = useState(value.mode === 'custom' ? String(value.port) : '');
  const unchanged =
    mode === value.mode &&
    (value.mode !== 'custom' || (ip.trim() === value.ip && Number(port) === value.port));

  return (
    <form
      className="settings-groups"
      onSubmit={event => {
        event.preventDefault();
        save(mode === 'custom' ? { mode, ip: ip.trim(), port: Number(port) } : { mode });
      }}
    >
      <fieldset disabled={saving} aria-label="网络与代理" className="settings-groups">
        <ListGroup
          role="group"
          aria-label="网络代理"
          title="网络代理"
          headerAction={<span className="settings-hint">保存后生效</span>}
          footer="软件内的网络代理仅作用于 Bangumi。Windows 检查更新默认沿用系统代理，Android 检查更新与豆瓣、微信读书同步均为直连。读取本机收藏时不会自动联网。"
        >
          {(Object.keys(proxyModes) as Proxy['mode'][]).map(option => (
            <ListRow key={option} interactive className="settings-row-flush">
              <label className="settings-choice">
                {proxyModes[option]}
                <input
                  type="radio"
                  name="proxy-mode"
                  checked={mode === option}
                  onChange={() => setMode(option)}
                />
              </label>
            </ListRow>
          ))}
          {mode === 'custom' && (
            <ListRow className="settings-row-stack">
              <div className="proxy-address">
                <label>
                  IP 地址
                  <Input
                    required
                    spellCheck={false}
                    placeholder="127.0.0.1"
                    value={ip}
                    onChange={event => setIp(event.target.value)}
                    ref={input =>
                      input?.setCustomValidity(
                        ip && !validIp(ip.trim()) ? '请输入有效的 IPv4 或 IPv6 地址' : ''
                      )
                    }
                  />
                </label>
                <label>
                  端口
                  <Input
                    className="tnum"
                    type="number"
                    inputMode="numeric"
                    required
                    min="1"
                    max="65535"
                    placeholder="1–65535"
                    value={port}
                    onChange={event => setPort(event.target.value)}
                  />
                </label>
              </div>
              <p className="settings-hint">使用免认证的 HTTP 代理。</p>
            </ListRow>
          )}
          <ListRow className="settings-row-end">
            <Button type="submit" disabled={saving || unchanged}>
              {saving ? '保存中…' : '保存代理设置'}
            </Button>
          </ListRow>
        </ListGroup>
        {feedback}
      </fieldset>
    </form>
  );
}
