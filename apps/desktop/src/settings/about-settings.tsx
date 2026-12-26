import { useState } from 'react';
import { Button } from '../components/ui/button';
import { Icon } from '../components/ui/icon';
import { ListGroup, ListRow } from '../components/ui/list-group';
import { version } from '../../package.json';

const REPO_URL = 'https://github.com/niancapy/afterglow';

export function AboutSettingsSubpage() {
  const [copied, setCopied] = useState(false);

  async function copyRepo() {
    try {
      await navigator.clipboard.writeText(REPO_URL);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      setCopied(false);
    }
  }

  return (
    <div className="settings-groups">
      <section className="about-hero" aria-label="应用信息">
        <img src="/afterglow.svg" alt="" className="about-emblem" width={56} height={56} />
        <div className="grid gap-1 text-center">
          <h2 className="about-title">Afterglow 余韵</h2>
          <p className="settings-hint">本机离线优先的书影音游记录工具</p>
          <p className="about-version tnum">v{version}</p>
        </div>
      </section>

      <ListGroup title="版本与项目">
        <ListRow
          icon="sparkles"
          title="当前版本"
          trailing={<span className="tnum text-[length:var(--text-footnote)] text-[color:var(--text-secondary)]">v{version}</span>}
        />
        <ListRow
          icon="book-open"
          title="开源协议"
          trailing={<span className="tnum text-[length:var(--text-footnote)] text-[color:var(--text-secondary)]">MITNC-1.1</span>}
        />
        <ListRow
          icon="globe"
          title="项目仓库"
          description="github.com/niancapy/afterglow"
          trailing={
            <Button type="button" variant="ghost" size="sm" onClick={() => void copyRepo()}>
              <Icon name={copied ? 'check' : 'copy'} size={15} />
              {copied ? '已复制' : '复制地址'}
            </Button>
          }
        />
      </ListGroup>

      <ListGroup
        title="离线与隐私承诺"
        footer="无需注册账号，也不收集任何遥测数据；你的阅读、观影与游玩轨迹只属于你。"
      >
        <ListRow
          icon="folder"
          title="纯本机离线优先"
          description="全部作品、进度轮次、私人感想与封面均保存在本机个人库，读取收藏时零自动外联。"
        />
        <ListRow
          icon="shield"
          title="凭据绝不入备份"
          description="Twitch、微信读书与云同步凭据仅存于系统安全凭据库，绝不写入 settings.json、JSON 备份、CSV 导出或日志。"
        />
        <ListRow
          icon="archive"
          title="作品资料与个人经历分离"
          description="公共条目信息与你的状态、时间轴和感想分开存放，随时可通过 JSON 或 CSV 完整导出带走。"
        />
      </ListGroup>
    </div>
  );
}
