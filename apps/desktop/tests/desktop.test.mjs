import assert from 'node:assert/strict';
import {after, before, test} from 'node:test';
import {chromium} from 'playwright-core';
import {preview} from 'vite';
import {checkCardLayout, checkCollectCandidate, checkImdbSearch, checkQidianSearchAndRefresh, checkSearch, checkSavedSearch, checkWeReadRefresh} from './search-check.mjs';
import {checkStatistics} from './statistics-check.mjs';
import {checkAndroidBackup, checkAndroidCollection, checkAndroidNavigation} from './android-check.mjs';

import {readFileSync} from 'node:fs';
import {defaultPreferences} from '../src/settings-types.ts';

let server, browser, origin;
before(async () => {
  server = await preview({preview:{host:'127.0.0.1',port:0}, logLevel:'error'});
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({channel:'msedge',headless:true});
});
after(async () => {await browser?.close(); await server?.close();});

const android = {
  userAgent:'Mozilla/5.0 (Linux; Android 15) Mobile', isMobile:true, hasTouch:true, viewport:{width:320,height:640},
};

function settingsRow(page,name) {
  return page.locator('.settings-hub-groups').getByRole('button',{name});
}

async function leaveSettings(page) {
  await page.getByRole('button',{name:'返回设置',exact:true}).click();
  await page.getByRole('button',{name:'返回之前页面'}).click();
}

async function checkSettingsLayout(page) {
  const overflow = await page.locator('html, .settings-workspace, .settings-hub, .settings-shell, .settings-switch, [data-slot="list-card"], dialog[open], .import-preview')
    .evaluateAll(nodes => nodes.filter(el => el.scrollWidth > el.clientWidth)
      .map(el => [el.className || el.tagName, el.scrollWidth, el.clientWidth]));
  assert.deepEqual(overflow,[]);
}

async function openPreferences(page) {
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => {
    const rows = ['Book B','Book A','游戏样本'].map((title,index) => ({
      work_id:index+1,title,category:index === 2 ? 'game' : 'book',outcome:'wanted',
      completions:[],position_scaled:'0',version_hint:'初版',latest_note:'读后感',
      latest_note_at_ms:20-index,latest_activity_at_ms:20+index,
    }));
    const summary = {wanted:0,active:0,completed:0,completed_works:0,completed_rounds:0};
    window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
      const prefs = JSON.parse(localStorage.prefs ?? '{}');
      switch (cmd) {
        case 'read_settings': return prefs;
        case 'save_settings':
          Object.assign(prefs,args.value);
          localStorage.prefs = JSON.stringify(prefs);
          return prefs;
        case 'list_library': return {rows,issues:[]};
        case 'list_sources': return [];
        case 'get_statistics': return {summary:{book:summary,screen:summary,game:summary},days:{}};
        default: throw Error(cmd);
      }
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:/Book B/}).waitFor();
}

test('最近记录按最新活动排序，即使感想更早', async () => {
  const page = await browser.newPage();
  try {
    await openPreferences(page);
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await settingsRow(page,'视图与书架').click();
    await page.getByRole('combobox',{name:'默认排序方式'}).selectOption('updatedDesc');
    await page.getByText('默认排序设置已保存').waitFor();
    await leaveSettings(page);
    await page.locator('.shelf-card').first().waitFor();
    assert.deepEqual(await page.locator('.shelf-card strong').allTextContents(),['Book A','Book B']);
  } finally {await page.close();}
});

for (const [platform,options] of [['桌面',{viewport:{width:1440,height:900}}],['Android',android]]) {
  test(`${platform} · 设置目录与三态外观即时生效，重启保留并跟随系统配色`, async () => {
    const page = await browser.newPage({...options,colorScheme:'dark'});
    try {
      await openPreferences(page);
      const button = name => page.getByRole('button',{name,exact:true});
      const open = async () => {
        await button('设置').click();
        await settingsRow(page,'通用与外观').waitFor();
        const groups = page.locator('.settings-hub-groups');
        assert.equal(await groups.getByRole('region').count(),4);
        assert.equal(await groups.getByRole('button').count(),platform === '桌面' ? 9 : 8);
        assert.equal(await page.locator('.settings-sidebar').count(),0);
        await checkSettingsLayout(page);
        await settingsRow(page,'通用与外观').click();
        await checkSettingsLayout(page);
      };
      const colors = () => page.locator('.settings-workspace').evaluate(el => [
        document.documentElement.dataset.theme ?? null,
        getComputedStyle(el).backgroundColor,
        getComputedStyle(el.querySelector('.settings-hub')).color,
      ]);
      const light = ['rgb(252, 252, 251)','rgb(28, 30, 34)'];
      const dark = ['rgb(22, 21, 20)','rgb(243, 241, 237)'];
      await open();
      for (const [label,theme,palette] of [['浅色纸页','light',light],['深色灯影','dark',dark],['跟随系统',null,light]]) {
        if (theme === 'dark') await page.emulateMedia({colorScheme:'light'});
        await button(label).click();
        await page.getByText('外观主题设置已保存').waitFor();
        assert.deepEqual(await colors(),[theme,...palette]);
        await page.reload();
        await open();
        assert.equal(await button(label).getAttribute('aria-pressed'),'true');
        assert.deepEqual(await colors(),[theme,...palette]);
      }
      await page.emulateMedia({colorScheme:'dark'});
      assert.deepEqual(await colors(),[null,...dark]);
    } finally {await page.close();}
  });
}

test('双端浅深态统一色阶、选中态切换与悬停按下冲突标签叠色对比度 ≥ 4.5:1', async () => {
  const measureContrast = async (page, targetSelector, bgSelectors) => {
    await page.waitForFunction(([targetSel, bgSels]) => {
      const nodes = [targetSel, ...bgSels].map(sel => document.querySelector(sel));
      return nodes.every(node => node && node.getAnimations().every(a => a.playState !== 'running'));
    }, [targetSelector, bgSelectors]);
    return page.evaluate(([targetSel, bgSels]) => {
      const canvas = document.createElement('canvas');
      canvas.width = 1;
      canvas.height = 1;
      const ctx = canvas.getContext('2d', {willReadFrequently: true});
      const sample = layers => {
        ctx.clearRect(0, 0, 1, 1);
        for (const [color, alpha] of layers) {
          ctx.globalAlpha = alpha;
          ctx.fillStyle = color;
          ctx.fillRect(0, 0, 1, 1);
        }
        ctx.globalAlpha = 1;
        const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
        return [r / 255, g / 255, b / 255];
      };
      const lum = ([r, g, b]) => {
        const lin = c => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
        return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
      };
      const bgLayers = [
        ['rgb(255, 255, 255)', 1],
        ...bgSels.map(sel => {
          const s = getComputedStyle(document.querySelector(sel));
          return [s.backgroundColor, Number(s.opacity)];
        }),
      ];
      const targetStyle = getComputedStyle(document.querySelector(targetSel));
      const bg = sample(bgLayers);
      const fg = sample([...bgLayers, [targetStyle.color, Number(targetStyle.opacity)]]);
      const l1 = lum(fg), l2 = lum(bg);
      return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    }, [targetSelector, bgSelectors]);
  };

  for (const [platform, options] of [['桌面', {viewport: {width: 1280, height: 800}}], ['Android', android]]) {
    for (const theme of ['light', 'dark']) {
      const page = await browser.newPage({...options, colorScheme: theme});
      try {
        await page.addInitScript(initialTheme => {
          window.isTauri = true;
          const rows = [{
            work_id: 1, identity: 'book-1', title: '对比度样本', category: 'book', outcome: 'open',
            active: true, archived: false, mode: 'fixed', unit: '章', round_id: 11,
            position_scaled: '30', target_scaled: '100', completions: [], version_hint: '初版',
            latest_note: '测试感想', latest_note_at_ms: 20, latest_activity_at_ms: 20, revision: 'rev-1',
          }];
          const summary = {wanted: 0, active: 1, completed: 0, completed_works: 0, completed_rounds: 0};
          window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener: () => {}};
          window.__TAURI_INTERNALS__ = {
            metadata: {currentWindow: {label: 'main'}},
            transformCallback: () => 1,
            invoke: async (cmd, args) => {
              switch (cmd) {
                case 'read_settings': return {theme: initialTheme, layout: 'compact', timeZone: 'Asia/Shanghai', proxy: {mode: 'system'}};
                case 'save_settings': return {};
                case 'list_library': return {rows, issues: []};
                case 'list_sources': return [];
                case 'get_work': return {...rows[0], game: null};
                case 'get_round_timeline': return {events: [], next_before: null};
                case 'get_statistics': return {summary: {book: summary, screen: summary, game: summary}, days: {}};
                case 'get_sync_settings': return {enabled: false, target: null, hasSecret: false, encrypted: false};
                case 'get_sync_status': return {phase: 'disabled', lastSuccessMs: null, message: null, preview: null, conflicts: []};
                case 'weread_key_status': return {status: 'missing'};
                case 'check_app_update': return Promise.reject('模拟网络失败');
                case 'plugin:window|is_maximized': return false;
                case 'plugin:event|listen': return 1;
                case 'plugin:event|unlisten': return null;
                case 'preview_csv': return {
                  token: 'csv-1', total: 1, added: 0, updated: 0, identical: 0, skipped: 0, pending: 1, warnings: [],
                  decisions: [{row: 2, id: '2', title: '冲突样本', reason: '同分类已有同名作品', defaultChoiceId: 'skip',
                    choices: [{id: 'skip', label: '跳过'}, {id: 'apply', label: '按提示导入'}]}],
                };
                case 'preview_external_import': return {
                  jobId: args.jobId, source: args.request.kind, partial: false, token: 'ext-1',
                  expiresAtMs: Date.now() + 60000, warnings: [],
                  counts: {added: 0, updated: 0, unchanged: 0, conflicts: 1, skipped: 0, duplicates: 0},
                  rows: [{rowId: '0', category: 'book', sourceRef: 'douban:book:1', title: '冲突样本', subtitle: null,
                    before: 'wanted', after: 'completed', beforePercent: null, afterPercent: 100, markedOn: null,
                    changes: ['状态冲突'], reasons: ['与本地状态冲突'], result: 'conflict', allowed: ['skip', 'apply'], defaultDecision: 'skip'}],
                };
                case 'cancel_external_import': return {status: 'cancelled'};
                default: return null;
              }
            },
          };
        }, theme);
        await page.goto(origin);
        await page.locator('.shelf-compact .shelf-card').first().waitFor();

        // 1. 紧凑列表书名悬停态（.shelf-compact .shelf-card:hover strong）与 Android 顶栏按下态透明度叠色
        await page.locator('.shelf-compact .shelf-card').first().hover();
        const shelfHoverRatio = await measureContrast(page, '.shelf-compact .shelf-card:hover strong', ['.workspace', '.shelf-compact .shelf-card:hover']);
        assert.ok(shelfHoverRatio >= 4.5, `${platform} ${theme} 紧凑列表书名悬停对比度 ${shelfHoverRatio.toFixed(2)} < 4.5`);
        if (platform === 'Android') {
          const navBtn = page.locator('.android-shell .collection-nav button:not([aria-current="page"])').first();
          const navBox = await navBtn.boundingBox();
          await page.mouse.move(navBox.x + navBox.width / 2, navBox.y + navBox.height / 2);
          await page.mouse.down();
          const navActiveRatio = await measureContrast(
            page,
            '.android-shell .collection-nav button:not([aria-current="page"]):active',
            ['.workspace', '.android-shell .collection-nav button:not([aria-current="page"]):active'],
          );
          await page.mouse.move(0, 0);
          await page.mouse.up();
          assert.ok(navActiveRatio >= 4.5, `Android ${theme} 未选分类按下态叠色对比度 ${navActiveRatio.toFixed(2)} < 4.5`);

          await page.locator('.android-shell .shelf-icon-btn').first().click();
          const cancelBtn = page.locator('.android-shell .shelf-search-cancel');
          await cancelBtn.waitFor();
          const cancelBox = await cancelBtn.boundingBox();
          await page.mouse.move(cancelBox.x + cancelBox.width / 2, cancelBox.y + cancelBox.height / 2);
          await page.mouse.down();
          const cancelActiveRatio = await measureContrast(
            page,
            '.android-shell .shelf-search-cancel:active',
            ['.workspace', '.android-shell .shelf-search-cancel:active'],
          );
          await page.mouse.move(0, 0);
          await page.mouse.up();
          assert.ok(cancelActiveRatio >= 4.5, `Android ${theme} 搜索取消按下态叠色对比度 ${cancelActiveRatio.toFixed(2)} < 4.5`);
          await cancelBtn.click();
        }

        // 2. 作品详情删除条目悬停态（.entry-menu-destructive:hover）
        await page.locator('.shelf-compact .shelf-card').first().click();
        await page.locator('dialog.entry-dialog[open]').waitFor();
        await page.getByRole('button', {name: '记录设置'}).click();
        const delBtn = page.locator('.entry-menu-destructive');
        await delBtn.waitFor();
        await delBtn.hover();
        const delHoverRatio = await measureContrast(page, '.entry-menu-destructive:hover', ['.app-dialog.entry-dialog', '.entry-menu', '.entry-menu-destructive:hover']);
        assert.ok(delHoverRatio >= 4.5, `${platform} ${theme} 删除条目悬停对比度 ${delHoverRatio.toFixed(2)} < 4.5`);
        await page.keyboard.press('Escape');
        await page.keyboard.press('Escape');

        // 3. 设置页错误状态行按下态（:active destructive value）
        await page.getByRole('button', {name: '设置', exact: true}).click();
        const updateRow = settingsRow(page, /检查更新/);
        await updateRow.waitFor();
        if (platform === 'Android') {
          await updateRow.click();
          await page.getByRole('button', {name: '返回设置', exact: true}).click();
        }
        await page.locator('[data-slot="list-value"][data-tone="destructive"]').waitFor();
        const rowBox = await updateRow.boundingBox();
        await page.mouse.move(rowBox.x + rowBox.width / 2, rowBox.y + rowBox.height / 2);
        await page.mouse.down();
        const activeDestrRatio = await measureContrast(
          page,
          '[data-slot="list-link-row"]:active [data-slot="list-value"][data-tone="destructive"]',
          ['.settings-workspace', '[data-slot="list-card"]', '[data-slot="list-link-row"]:active'],
        );
        await page.mouse.move(0, 0);
        await page.mouse.up();
        assert.ok(activeDestrRatio >= 4.5, `${platform} ${theme} 危险状态行按下对比度 ${activeDestrRatio.toFixed(2)} < 4.5`);

        // 4. 双端统一三层表面色阶、豆瓣/CSV 选中态切换与冲突标签对比度
        await settingsRow(page, /导入导出/).click();
        await page.getByRole('button', {name: '选择 CSV 文件'}).waitFor();

        const expectedSurface = theme === 'dark'
          ? {canvas: 'rgb(22, 21, 20)', card: 'rgb(31, 30, 28)', control: 'rgb(40, 38, 35)', tabbar: 'rgba(28, 27, 25, 0.92)'}
          : {canvas: 'rgb(252, 252, 251)', card: 'rgb(246, 246, 245)', control: 'rgb(255, 255, 255)', tabbar: 'rgba(246, 246, 245, 0.92)'};

        const surfaces = await page.evaluate(() => {
          const probe = document.createElement('div');
          probe.style.boxShadow = 'var(--shadow-segmented-active)';
          document.body.append(probe);
          const expectedSegShadow = getComputedStyle(probe).boxShadow;
          probe.remove();
          const ws = document.querySelector('.settings-workspace');
          const card = document.querySelector('[data-slot="list-card"]');
          const seg = document.querySelector('[data-slot="segmented-item"][aria-pressed="true"]');
          const nav = document.querySelector('.app-nav');
          return {
            workspaceBg: getComputedStyle(ws).backgroundColor,
            cardBg: getComputedStyle(card).backgroundColor,
            cardShadow: getComputedStyle(card).boxShadow,
            segBg: getComputedStyle(seg).backgroundColor,
            segShadow: getComputedStyle(seg).boxShadow,
            expectedSegShadow,
            navBg: nav ? getComputedStyle(nav).backgroundColor : null,
          };
        });
        assert.equal(surfaces.workspaceBg, expectedSurface.canvas, `${platform} ${theme} 主画布应为统一素白/深炭`);
        assert.equal(surfaces.cardBg, expectedSurface.card, `${platform} ${theme} 分组卡片应为统一浅石/深炭面板`);
        assert.equal(surfaces.cardShadow, 'none', `${platform} ${theme} 分组卡片应保持零阴影`);
        assert.equal(surfaces.segBg, expectedSurface.control, `${platform} ${theme} 分段激活项应为统一控件表面`);
        assert.equal(surfaces.segShadow, surfaces.expectedSegShadow, `${platform} ${theme} 分段激活项阴影应与 --shadow-segmented-active 一致`);
        if (platform === 'Android') {
          assert.equal(surfaces.navBg, expectedSurface.tabbar, `Android ${theme} 底部 Tab Bar 应使用统一中性毛玻璃色`);
        }

        const readChip = async locator => {
          await locator.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished.catch(() => {}))));
          return locator.evaluate(el => {
            const s = getComputedStyle(el);
            return {bg: s.backgroundColor, border: s.borderColor, pressed: el.getAttribute('aria-pressed')};
          });
        };
        const pressedChip = page.locator('.scope-chip[aria-pressed="true"]').first();
        const idleChip = page.locator('.scope-chip[aria-pressed="false"]').first();
        const beforePressed = await readChip(pressedChip);
        const beforeIdle = await readChip(idleChip);
        assert.equal(beforeIdle.bg, expectedSurface.control, `${platform} ${theme} 未选豆瓣范围芯片应使用控件表面`);
        assert.notEqual(beforePressed.bg, beforeIdle.bg, `${platform} ${theme} 豆瓣范围芯片选中底色应区别于未选中`);
        assert.notEqual(beforePressed.border, beforeIdle.border, `${platform} ${theme} 豆瓣范围芯片选中边框应区别于未选中`);
        await idleChip.click();
        const afterToggled = await readChip(page.locator('.scope-chip[aria-pressed="true"]').last());
        assert.equal(afterToggled.bg, beforePressed.bg, `${platform} ${theme} 切换豆瓣范围芯片后应呈现选中底色`);
        assert.equal(afterToggled.border, beforePressed.border, `${platform} ${theme} 切换豆瓣范围芯片后应呈现选中边框`);

        await page.getByRole('button', {name: '选择 CSV 文件'}).click();
        await page.locator('.import-decision-card').waitFor();
        const readCsvPills = () => page.evaluate(() => {
          const decision = document.querySelector('.import-decision-card');
          const pills = Array.from(document.querySelectorAll('.import-radio-pill')).map(el => {
            const s = getComputedStyle(el);
            return {
              checked: !!el.querySelector(':checked'),
              bg: s.backgroundColor,
              border: s.borderColor,
            };
          });
          return {
            decisionBg: getComputedStyle(decision).backgroundColor,
            pills,
          };
        });
        const csvBefore = await readCsvPills();
        assert.equal(csvBefore.decisionBg, expectedSurface.card, `${platform} ${theme} import-decision-card 应使用统一浅石/深炭内嵌面板`);
        const checkedPill = csvBefore.pills.find(p => p.checked);
        const uncheckedPill = csvBefore.pills.find(p => !p.checked);
        assert.ok(checkedPill && uncheckedPill, `${platform} ${theme} CSV 待决定选项应同时存在选中项与未选中项`);
        assert.equal(uncheckedPill.bg, expectedSurface.control, `${platform} ${theme} 未选中 import-radio-pill 应使用统一控件表面`);
        assert.notEqual(checkedPill.bg, uncheckedPill.bg, `${platform} ${theme} 选中 import-radio-pill 底色应区别于未选中`);
        assert.notEqual(checkedPill.border, uncheckedPill.border, `${platform} ${theme} 选中 import-radio-pill 边框应区别于未选中`);

        await page.locator('.import-radio-pill').filter({hasText: '按提示导入'}).click();
        const csvAfter = await readCsvPills();
        assert.equal(csvAfter.pills[0].checked, false);
        assert.equal(csvAfter.pills[1].checked, true);
        assert.equal(csvAfter.pills[0].bg, expectedSurface.control, `${platform} ${theme} 取消选中后应恢复统一控件表面`);
        assert.equal(csvAfter.pills[1].bg, checkedPill.bg, `${platform} ${theme} 切换选中后应呈现选中底色`);
        assert.equal(csvAfter.pills[1].border, checkedPill.border, `${platform} ${theme} 切换选中后应呈现选中边框`);
        await page.keyboard.press('Escape');

        await page.getByLabel('豆瓣 ID 或个人主页链接').fill('ahbei');
        await page.getByRole('button', {name: '拉取预览', exact: true}).click();
        await page.locator('.import-result-tag[data-result="conflict"]').waitFor();
        const conflictRatio = await measureContrast(
          page,
          '.import-result-tag[data-result="conflict"]',
          ['dialog[open]', '.import-row-item[data-result="conflict"]', '.import-result-tag[data-result="conflict"]'],
        );
        assert.ok(conflictRatio >= 4.5, `${platform} ${theme} 冲突标签对比度 ${conflictRatio.toFixed(2)} < 4.5`);
        const rowBg = await page.locator('.import-row-item[data-result="conflict"]').evaluate(el => getComputedStyle(el).backgroundColor);
        assert.equal(rowBg, expectedSurface.card, `${platform} ${theme} import-row-item 应使用统一浅石/深炭内嵌面板`);
      } finally {
        await page.close();
      }
    }
  }
});

test('书架密度、版本、感想和排序随设置更新，侧栏保持展开且 Escape 分两次退出', async () => {
  const {sync, ...preferences} = JSON.parse(readFileSync(new URL('../default-settings.json',import.meta.url)));
  assert.deepEqual(defaultPreferences,preferences);
  const page = await browser.newPage({viewport:{width:720,height:480}});
  try {
    await openPreferences(page);
    const button = name => page.getByRole('button',{name,exact:true});
    const cards = page.locator('.shelf-card');
    const gap = () => cards.first().evaluate(el => parseFloat(getComputedStyle(el).rowGap));
    const titles = () => cards.locator('strong').allTextContents();
    const initialGap = await gap();
    assert.deepEqual(await titles(),['Book B','Book A']);
    assert.equal(await cards.locator('.shelf-version').count(),2);
    assert.equal(await cards.locator('.shelf-note').count(),2);
    await button('设置').click();
    await settingsRow(page,'视图与书架').click();
    assert.equal(await button('折叠侧边栏').getAttribute('aria-expanded'),'true');
    await button('紧凑').click();
    await page.getByRole('switch',{name:'显示版本副标题'}).uncheck();
    await page.getByRole('switch',{name:'卡片预览最近感想'}).uncheck();
    await page.getByRole('combobox',{name:'默认排序方式'}).selectOption('titleAsc');
    await page.getByText('默认排序设置已保存').waitFor();
    await page.keyboard.press('Escape');
    await settingsRow(page,'视图与书架').waitFor();
    assert.equal(await button('折叠侧边栏').getAttribute('aria-expanded'),'true');
    await page.keyboard.press('Escape');
    const checkShelf = async () => {
      await cards.first().waitFor();
      assert.equal(await page.locator('.collection-shelf').getAttribute('data-density'),'compact');
      assert.ok(await gap() < initialGap);
      assert.deepEqual(await titles(),['Book A','Book B']);
      assert.equal(await cards.locator('.shelf-version, .shelf-note').count(),0);
    };
    await checkShelf();
    await page.reload();
    await checkShelf();
    await button('设置').click();
    await settingsRow(page,'通用与外观').click();
    await page.getByLabel('默认启动分类').selectOption('game');
    await page.getByText('默认启动分类设置已保存').waitFor();
    await page.reload();
    await page.getByRole('button',{name:/游戏样本/}).waitFor();
    assert.deepEqual(await titles(),['游戏样本']);
  } finally {await page.close();}
});

test('Android · 周日起始时闰月首列为日，星期与日期网格同步移位', async () => {
  const page = await browser.newPage({...android,viewport:{width:400,height:650}});
  try {
    await page.clock.setFixedTime(new Date('2024-02-29T03:00:00Z'));
    await openPreferences(page);
    const button = name => page.getByRole('button',{name,exact:true});
    const checkMonth = async (first,day) => {
      await button('个人统计').tap();
      await button('2024-02-29，0 次活动').waitFor();
      assert.equal(await page.locator('.stats-cell').count(),29);
      const header = page.locator('.weekday-label').first();
      assert.equal(await header.innerText(),first);
      const column = await header.boundingBox();
      const cell = await button(day+'，0 次活动').boundingBox();
      assert.ok(cell.width > 0 && cell.height > 0 && Math.abs(cell.x-column.x) < 1);
    };
    await checkMonth('一','2024-02-05');
    await button('设置').tap();
    await settingsRow(page,'记录与统计').tap();
    assert.equal(await button('周一').getAttribute('aria-pressed'),'true');
    await button('周日').tap();
    await page.getByText('周起始日设置已保存').waitFor();
    await checkMonth('日','2024-02-04');
    await page.reload();
    await checkMonth('日','2024-02-04');
  } finally {await page.close();}
});

async function openImports(page) {
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => {
    window.isTauri = true;
    const rows = [];
    const imported = {work_id:1,title:'新书',category:'book',outcome:'wanted',completions:[],position_scaled:'0'};
    const callbacks = new Map();
    let listener;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener:(_,id) => callbacks.delete(id)};
    window.__TAURI_INTERNALS__ = {
      metadata:{currentWindow:{label:'main'}},
      transformCallback(callback) {
        const id = callbacks.size+1;
        callbacks.set(id,callback);
        return id;
      },
      async invoke(cmd,args) {
        switch (cmd) {
          case 'read_settings': return {layout:'grid5',timeZone:'Asia/Shanghai'};
          case 'list_library': return {rows:[...rows],issues:[]};
          case 'get_work': return {...rows.find(row => row.work_id === args.workId),revision:'1',game:null};
          case 'list_sources': return [];
          case 'plugin:window|is_maximized': return false;
          case 'check_app_update': return {status:'up-to-date',currentVersion:'0.5.0'};
          case 'get_sync_settings': return {enabled:false,target:null,hasSecret:false,encrypted:false};
          case 'get_sync_status': return {phase:'disabled',lastSuccessMs:null,message:null,preview:null,conflicts:[]};
          case 'weread_key_status': return {status:'missing'};
          case 'save_weread_key':
            window.keySaved = args.apiKey === 'wrk-fixture';
            return {status:'configured'};
          case 'export_csv':
            window.csvExport = args;
            return {rows:4,warnings:[]};
          case 'preview_csv':
            return {
              token:'csv-1',total:7,added:2,updated:1,identical:3,skipped:0,pending:1,warnings:[],
              decisions:[{row:8,id:'8',title:'新书',reason:'同分类已有同名作品，确认后另建',defaultChoiceId:'skip',
                choices:[{id:'skip',label:'跳过'},{id:'apply',label:'按提示导入'}]}],
            };
          case 'resolve_csv':
            window.csvResolution = args;
            rows.push({...imported,version_hint:'作者甲 · 出版社乙',summary:'测试简介',
              facts:[{label:'作者',value:'作者甲'},{label:'出版社',value:'出版社乙'},{label:'页数',value:'123'}]});
            return {added:3,updated:1,skipped:3,status:'complete'};
          case 'plugin:event|listen':
            if (args.event !== 'afterglow-import-progress') throw Error(args.event);
            listener = callbacks.get(args.handler);
            return args.handler;
          case 'plugin:event|unlisten':
            window.unlistened = args.event;
            return;
          case 'preview_external_import': {
            const {jobId,request} = args;
            const source = request.kind;
            window.jobId = jobId;
            const partial = source === 'douban';
            window.request = request;
            window.progress = (seq,done) => listener({event:'afterglow-import-progress',payload:{
              jobId,seq,source,phase:partial ? 'pages' : 'progress',done,total:100,received:1,unique:1,cancellable:true,
            }});
            return new Promise((resolve,reject) => {
              window.cancelPreview = () => reject('导入已取消');
              window.finishPreview = () => resolve({
                jobId,source,partial,token:'external-1',expiresAtMs:Date.now()+60000,
                warnings:partial ? ['HTTP 403'] : [],
                counts:{added:1,updated:0,unchanged:0,conflicts:0,skipped:0,duplicates:0},
                rows:[{rowId:'0',category:'book',sourceRef:source+':book:1',title:'新书',subtitle:null,before:null,
                  after:partial ? 'wanted' : 'active',beforePercent:null,afterPercent:partial ? null : 68,
                  markedOn:null,changes:['新增收藏'],reasons:[],result:'added',allowed:['skip','apply'],defaultDecision:'apply'}],
              });
            }).then(preview => {
              delete window.cancelPreview;
              return preview;
            });
          }
          case 'cancel_external_import':
            if (args.jobId !== window.jobId) throw Error('任务标识错误');
            window.cancelledJob = args.jobId;
            delete window.finishPreview;
            if (!window.cancelPreview) return {status:'cancelled'};
            window.cancelPreview();
            return {status:'stopping'};
          case 'confirm_external_import':
            window.confirmation = args;
            rows.push(imported);
            return {jobId:window.jobId,outcome:'complete',partial:window.request.kind === 'douban',added:1,updated:0,unchanged:0,skipped:0,duplicates:0,warnings:[]};
          default: throw Error(cmd);
        }
      },
    };
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'设置',exact:true}).click();
  await settingsRow(page,'导入导出').waitFor();
  await checkSettingsLayout(page);
  await settingsRow(page,'导入导出').click();
  await page.getByText('未配置 API Key',{exact:true}).waitFor();
  await checkSettingsLayout(page);
}

async function deferCommand(page,command) {
  await page.evaluate(command => {
    const invoke = window.__TAURI_INTERNALS__.invoke;
    window.__TAURI_INTERNALS__.invoke = (cmd,args) => cmd === command
      ? new Promise((_,reject) => {window.failCommand = reject;}) : invoke(cmd,args);
  },command);
}

test('慢速检查更新失败时保留正在拉取的导入页面', async () => {
  const page = await browser.newPage(android);
  try {
    await openImports(page);
    await page.getByRole('button',{name:'返回设置',exact:true}).click();
    await deferCommand(page,'check_app_update');
    await settingsRow(page,'检查更新').click();
    await settingsRow(page,'导入导出').click();
    await page.getByLabel('豆瓣 ID 或个人主页链接').fill('reader-42');
    await page.getByRole('button',{name:'拉取预览',exact:true}).click();
    await page.waitForFunction(() => !!window.cancelPreview);
    await page.evaluate(() => window.failCommand('检查失败'));
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await page.getByRole('button',{name:'取消',exact:true}).click();
    await page.getByText('已取消豆瓣拉取。').waitFor();
  } finally {await page.close();}
});

for (const clear of [false,true]) {
  const action = clear ? '清除' : '保存';
  test(`微信读书凭据${action}期间锁定返回并保留错误提示`, async () => {
    const page = await browser.newPage(clear ? android : {});
    const button = name => page.getByRole('button',{name,exact:true});
    try {
      await openImports(page);
      await page.getByLabel('微信读书 Skill API Key',{exact:true}).fill('wrk-fixture');
      if (clear) {
        await button('保存凭据').click();
        await button('清除凭据').click();
      }
      await deferCommand(page,clear ? 'clear_weread_key' : 'save_weread_key');
      await button(clear ? '确认清除' : '保存凭据').click();
      await page.waitForFunction(() => !!window.failCommand);
      assert.ok(await button('返回设置').isDisabled());
      if (clear) await page.evaluate(() => window.dispatchEvent(new Event('afterglow-back',{cancelable:true})));
      else await page.keyboard.press('Escape');
      await page.evaluate(() => window.failCommand('写入失败'));
      await page.getByRole('alert').filter({hasText:action+' API Key 失败：写入失败'}).waitFor();
      assert.ok(await button('返回设置').isEnabled());
    } finally {await page.close();}
  });
}

for (const action of ['取消','改用本地 CSV 导入']) {
  test(`外部预览${action}时按任务标识撤销令牌`, async () => {
    const page = await browser.newPage();
    const button = name => page.getByRole('button',{name,exact:true});
    try {
      await openImports(page);
      if (action === '取消') {
        await page.getByLabel('微信读书 Skill API Key',{exact:true}).fill('wrk-fixture');
        await button('保存凭据').click();
        await button('拉取书架与进度预览').click();
      } else {
        await page.getByLabel('豆瓣 ID 或个人主页链接').fill('reader-42');
        await button('拉取预览').click();
      }
      await page.waitForFunction(() => !!window.finishPreview);
      await page.evaluate(() => window.finishPreview());
      await button(action).click();
      await page.getByRole('dialog').waitFor({state:'hidden'});
      assert.equal(await page.evaluate(() => window.cancelledJob),await page.evaluate(() => window.jobId));
    } finally {await page.close();}
  });
}

test('本地 CSV · 按类别导出，核对预览统计并提交逐行决定后刷新书架 400×650', async () => {
  const page = await browser.newPage({viewport:{width:400,height:650}});
  try {
    await openImports(page);
    const button = name => page.getByRole('button',{name,exact:true});
    await page.getByRole('group',{name:'CSV 导出分类'}).getByRole('button',{name:'书籍'}).click();
    await button('导出 CSV 文件').click();
    await page.getByText('已导出 4 条记录。').waitFor();
    assert.deepEqual(await page.evaluate(() => window.csvExport),{category:'book'});
    await button('选择 CSV 文件').click();
    const dialog = page.getByRole('dialog',{name:'确认 CSV 导入'});
    await dialog.waitFor();
    assert.deepEqual(await dialog.locator('.import-summary-strip span').allTextContents(),
      ['共 7 条','新增 2','更新 1','一致跳过 3','跳过 0','待决定 1']);
    await checkSettingsLayout(page);
    assert.ok(await dialog.getByRole('radio',{name:'跳过'}).isChecked());
    await dialog.getByRole('radio',{name:'按提示导入'}).check();
    assert.equal(await page.evaluate(() => window.csvResolution),undefined);
    await button('确认导入').click();
    await page.getByText('CSV 导入完成：新增 3 部、更新 1 部、跳过 3 部。').waitFor();
    assert.deepEqual(await page.evaluate(() => window.csvResolution),{
      token:'csv-1',resolution:{action:'apply',choices:{'8':'apply'}},
    });
    await leaveSettings(page);
    await page.locator('.shelf-version').filter({hasText:'作者甲 · 出版社乙'}).waitFor();
    await page.getByRole('button',{name:/新书/}).click();
    await page.getByRole('button',{name:'作品资料',exact:true}).click();
    assert.deepEqual(await page.locator('.entry-facts-card dd').allTextContents(),['作者甲','出版社乙','123']);
    assert.equal(await page.locator('.entry-summary-text').textContent(),'测试简介');
  } finally {await page.close();}
});

for (const [source,width,height,mobile] of [
  ['微信读书',1440,900,false],['豆瓣',720,480,false],['微信读书',320,640,true],['豆瓣',640,320,true],
]) {
  test(`${source} · 同步范围、进度事件与预览确认后入库 ${width}×${height}`, async () => {
    const page = await browser.newPage({...(mobile ? android : {}),viewport:{width,height}});
    const douban = source === '豆瓣';
    const button = name => page.getByRole('button',{name,exact:true});
    try {
      await openImports(page);
      if (douban) {
        const input = page.getByLabel('豆瓣 ID 或个人主页链接');
        for (const invalid of ['..','https://www.douban.com/people/%E0/']) {
          await input.fill(invalid);
          await page.getByText(/未能识别有效豆瓣 ID/).waitFor();
          assert.ok(await button('拉取预览').isDisabled());
        }
        await input.fill('https://www.douban.com/people/reader-42/?from=profile');
        await page.getByText('已识别豆瓣 ID：reader-42').waitFor();
        await button('书籍（想读/在读/已读）').click();
        await button('拉取预览').click();
        await page.waitForFunction(() => !!window.cancelPreview);
        await button('取消').click();
        await page.getByText('已取消豆瓣拉取。').waitFor();
        await button('拉取预览').click();
      } else {
        const key = page.getByLabel('微信读书 Skill API Key',{exact:true});
        assert.equal(await key.getAttribute('type'),'password');
        await key.fill('wrk-');
        await button('保存凭据').click();
        await page.getByText(/API Key 应以 wrk- 开头/).waitFor();
        assert.equal(await page.evaluate(() => window.keySaved),undefined);
        await key.fill('wrk-fixture');
        if (!mobile) {
          await key.press('Control+a');
          await key.click({button:'right'});
          const menu = page.getByRole('menu',{name:'快捷操作'});
          await menu.waitFor();
          assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['粘贴','全选']);
          await page.keyboard.press('Escape');
          await menu.waitFor({state:'hidden'});
        }
        await button('保存凭据').click();
        await page.getByText('微信读书 API Key 已安全保存。').waitFor();
        assert.equal(await page.evaluate(() => window.keySaved),true);
        assert.equal(await key.inputValue(),'');
        assert.equal(await page.getByRole('switch',{name:'包含私密书籍'}).isChecked(),false);
        await button('拉取书架与进度预览').click();
      }
      await page.waitForFunction(() => !!window.finishPreview);
      assert.deepEqual(await page.evaluate(() => window.request),douban ? {
        kind:'douban',userId:'reader-42',includeFeed:true,
        scopes:['game','book'].flatMap(category => ['wish','do','collect'].map(action => ({category,action}))),
      } : {kind:'weread',includePrivate:false});
      const bar = page.getByRole('progressbar',{name:source+'同步拉取进度'});
      for (const [seq,done] of [[1,12],[2,68]]) {
        await page.evaluate(([seq,done]) => window.progress(seq,done),[seq,done]);
        await page.getByRole('status').filter({hasText:done+'%'}).waitFor();
        assert.equal(await bar.evaluate(el => el.position),done/100);
      }
      await checkSettingsLayout(page);
      await page.evaluate(() => window.finishPreview());
      const dialog = page.getByRole('dialog',{name:douban ? '豆瓣公开记录同步预览' : '微信读书书架同步预览'});
      await dialog.waitFor();
      assert.equal(await page.evaluate(() => window.unlistened),'afterglow-import-progress');
      if (douban) {
        await dialog.getByText(/部分豆瓣页面受限（如 403 或限流）/).waitFor();
        await button('改用本地 CSV 导入').waitFor();
      } else {
        await dialog.getByText(/进度：.*68%/).waitFor();
      }
      await checkSettingsLayout(page);
      const confirm = button('确认合并入库');
      const decision = dialog.getByRole('combobox',{name:'新书 处理方式'});
      assert.equal(await decision.inputValue(),'apply');
      await decision.selectOption('skip');
      assert.ok(await confirm.isDisabled());
      await decision.selectOption('apply');
      await dialog.getByText('预计写入 1 部').waitFor();
      assert.equal(await page.evaluate(() => window.confirmation),undefined);
      await confirm.click();
      await page.getByText('合并完成：新增 1 部、更新 0 部、跳过 0 部'+(douban ? '（部分结果）' : '')+'。').waitFor();
      assert.deepEqual(await page.evaluate(() => window.confirmation),{
        token:'external-1',acceptPartial:douban,selections:[{rowId:'0',decision:'apply'}],
      });
      if (mobile) await button('收藏').tap();
      else await leaveSettings(page);
      await page.getByRole('button',{name:/新书/}).waitFor();
    } finally {await page.close();}
  });
}

for (const [name, check] of [
  ['封面右键保留系统菜单，点按仍能打开作品', async (page, origin) => {
    await page.addInitScript(() => {
      const row = {work_id:1,title:'移动书架',category:'book',outcome:'wanted',completions:[],position_scaled:'0'};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work' && args.workId === row.work_id) return row;
        throw Error(cmd);
      }};
      window.addEventListener('contextmenu', event => {window.handled = event.defaultPrevented;});
    });
    await page.goto(origin);
    const cover = page.locator('.shelf-card .work-cover');
    await cover.click({button:'right'});
    assert.equal(await page.evaluate(() => window.handled),false);
    assert.equal(await page.getByRole('menu').count(),0);
    assert.equal(await page.getByRole('dialog').count(),0);
    await cover.tap();
    await page.getByRole('dialog',{name:'移动书架'}).getByRole('button',{name:'开始阅读'}).waitFor();
  }],
  ['手动收藏、记录进度和返回时保留感想草稿', checkAndroidCollection],
  ['搜索和统计返回原收藏类别，横屏不溢出', checkAndroidNavigation],
  ['导入前可取消或批量选择版本，确认后刷新收藏', checkAndroidBackup],
]) {
  test(`Android · ${name}`, async () => {
    const page = await browser.newPage(android);
    page.setDefaultTimeout(4000);
    try {await check(page, origin);} finally {await page.close();}
  });
}

for (const [width,height] of [[1440,900],[720,480]]) test(`七来源首屏和凭据帮助 ${width}×${height}`, async () => {
  const page = await browser.newPage({viewport:{width,height}});
  page.setDefaultTimeout(4000);
  try {
    const packages = ['steam','igdb'].map(id => ({...JSON.parse(readFileSync(new URL(`../store-packages/${id}.json`,import.meta.url))),categories:['game']}));
    await page.addInitScript(packages => {
      let status = 'missing';
      const sources = [['bangumi','Bangumi',['book','screen','game']],['douban','豆瓣',['book','screen']],['weread','微信读书',['book']],['qidian','起点中文网',['book']],['imdb','IMDb',['screen']]].map(([id,name,categories]) => ({id,name,categories,auth:'none',description:'作品资料'}));
      window.__TAURI_INTERNALS__ = {invoke: async (cmd, args) => {
        if (cmd === 'list_sources') return [...sources,...packages];
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC'};
        if (cmd === 'list_library') return {rows:[],issues:[]};
        if (args?.pluginId === 'igdb' && cmd === 'plugin_credential_status') return window.corrupt ? 'corrupt' : status;
        if (args?.pluginId === 'igdb' && cmd === 'save_plugin_credentials') {status = 'configured'; return;}
        throw Error(`Unexpected command ${cmd}`);
      }};
    },packages);
    await page.goto(origin);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('设置').click(); await settingsRow(page,'数据源管理').click();
    const shortcut = button('IGDB · 未配置 Twitch 凭据 · 配置');
    const gear = button('IGDB 配置凭据');
    const dialog = page.getByRole('dialog');
    const focused = el => el.evaluate(node => node === document.activeElement);
    const point = async el => el.evaluate(node => {
      const {left,top,width,height} = node.getBoundingClientRect();
      const x = left+width/2, y = top+height/2;
      return {x,y,visible:left>=0 && top>=0 && left+width<=innerWidth && top+height<=innerHeight && node.contains(document.elementFromPoint(x,y))};
    });
    await shortcut.waitFor();
    assert.equal(await page.getByRole('group',{name:'启用的数据源'}).getByRole('region').count(),7);
    assert.equal(await page.locator('.settings-workspace').evaluate(el => el.scrollTop),0);
    assert.equal(await page.locator('.settings-hub').evaluate(el => el.scrollTop),0);
    const entry = await point(shortcut); assert.ok(entry.visible);
    await page.mouse.click(entry.x,entry.y); await dialog.waitFor();
    await page.keyboard.press('Escape'); assert.ok(await focused(shortcut));
    await gear.click(); await page.keyboard.press('Escape'); assert.ok(await focused(gear));
    await shortcut.click();
    await dialog.getByLabel('Twitch Client ID').fill('fixtureId');
    await dialog.getByLabel('Twitch Client Secret').fill('fixtureSecret');
    await dialog.locator('summary').click();
    const bounds = await dialog.boundingBox();
    await page.mouse.move(bounds.x+bounds.width/2,bounds.y+bounds.height/2);
    await page.mouse.wheel(0,900);
    const save = button('保存凭据');
    if (height === 480) await page.waitForFunction(() => document.querySelector('dialog').scrollTop > 0);
    const scroll = await dialog.evaluate(el => el.scrollTop);
    const action = await point(save); assert.ok(action.visible);
    await page.mouse.click(action.x,action.y); await dialog.getByText('凭据已保存').waitFor();
    await dialog.getByText('已配置 · 原凭据已隐藏').waitFor();
    await page.mouse.wheel(0,-900); await page.waitForFunction(() => document.querySelector('dialog').scrollTop === 0);
    const close = await point(button('关闭')); assert.ok(close.visible); await page.mouse.click(close.x,close.y);
    assert.equal(await shortcut.count(),0); assert.ok(await focused(gear)); assert.ok((await point(gear)).visible);
    const rows = page.getByRole('group',{name:'启用的数据源'}).getByRole('region');
    const igdb = page.getByRole('region',{name:'IGDB',exact:true});
    await igdb.getByText('Twitch 凭据已配置').waitFor();
    await page.evaluate(() => {window.corrupt = true;});
    await button('返回设置').click(); await settingsRow(page,'数据源管理').click();
    await igdb.getByText('Twitch 凭据已损坏，无法使用',{exact:true}).waitFor();
    await igdb.getByRole('checkbox').uncheck();
    await igdb.getByText('待保存 · 停用').waitFor();
    const geometry = await rows.evaluateAll(elements => elements.map(row => {
      const rect = el => el.getBoundingClientRect();
      const heading = rect(row.querySelector('h3')), description = rect(row.querySelector('p'));
      const metadata = rect(row.querySelector('p + div')), toggle = rect(row.querySelector('label'));
      const state = row.querySelector('[role=status]'), button = row.querySelector('button');
      const bounds = rect(row);
      const inside = [...row.querySelectorAll('*')].every(el => rect(el).left >= bounds.left && rect(el).right <= bounds.right + 1);
      return {name:row.ariaLabel,inside:inside && bounds.right <= innerWidth && bounds.left >= 0,
        separated:heading.right < toggle.left && Math.abs(heading.top-toggle.top)<1 && heading.bottom <= description.top && description.bottom <= metadata.top,
        credentials:!state || (rect(state).top >= metadata.bottom && rect(button).top >= toggle.bottom && (rect(state).right <= rect(button).left || rect(state).bottom <= rect(button).top)),
        infoEnd:heading.right,toggleStart:toggle.left};
    }));
    assert.equal(geometry.length,7);
    for (const row of geometry) assert.ok(row.inside && row.separated && row.credentials,JSON.stringify(row));
    await checkSettingsLayout(page);
    console.log(`Edge ${browser.version()} ${width}×${height} 入口 (${entry.x},${entry.y}), 帮助滚动 ${scroll}px, IGDB 信息右缘/启停左缘 ${geometry.at(-1).infoEnd}/${geometry.at(-1).toggleStart}`);
  } finally {await page.close();}
});

test('数据源管理展示来源、凭据读写失败可重试，发现与搜索共用详情入口', async () => {
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      const packages = [{id:'steam',name:'Steam',version:'1.2.3',description:'Steam 商店资料',auth:'none'}, {id:'igdb',name:'IGDB',version:'2.3.4',description:'IGDB 游戏资料',auth:'twitch'}];
      const card = id => ({category:'game',source_id:id,source_name:id === 'steam' ? 'Steam' : 'IGDB',external_id:'42',source_ref:`${id}:game:42`,title:'游戏样本',has_cover:false});
      let configured = false;
      let settings = {layout:'grid5',timeZone:'UTC',sourceEnabled:{}};
      window.queries = [];
      window.writes = [];
      window.settingsWrites = [];
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return settings;
        if (cmd === 'save_settings') {
          window.settingsWrites.push(args.value);
          if (window.rejectSettings) await new Promise((_,reject) => {
            window.rejectWrite = () => reject(Error('SYNTHETIC_SAVE_SETTINGS_FAILURE'));
          });
          settings = {...settings,sourceEnabled:{...settings.sourceEnabled,...args.value.sourceEnabled}};
          return settings;
        }
        if (cmd === 'list_library') return {rows:[],issues:[]};
        if (cmd === 'list_store_packages') throw Error('不应访问旧入口');
        if (cmd === 'list_sources') return packages.map(plugin => ({...plugin,categories:['game'],discover:true}));
        if (cmd === 'plugin_credential_status') {
          (window.statusIds ??= []).push(args.pluginId);
          if (window.statusIds.length === 2) throw Error('读取失败'); // 首页摘要后，子页首次读取失败。
          return configured ? 'configured' : 'missing';
        }
        if (cmd === 'save_plugin_credentials' || cmd === 'clear_plugin_credentials') {
          window.writes.push([cmd,args.pluginId,Object.keys(args).sort()]);
          if (window.failWrite) {window.failWrite = false; throw Error('写入失败');}
          configured = cmd === 'save_plugin_credentials'; return;
        }
        if (cmd === 'search_page') {
          window.queries.push([args.sourceId,args.keyword]);
          if (args.sourceId === 'igdb' && !configured) throw Error('请在「设置 → 数据源管理 → IGDB 齿轮」保存 Twitch 凭据');
          return {cards:[card(args.sourceId)],next:null,skipped:0};
        }
        if (cmd === 'get_source_detail') return {...card(args.sourceRef.split(':')[0]),summary:'游戏详情样本'};
      }};
    });
    await page.goto(origin);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('设置').click(); await settingsRow(page,'数据源管理').click();
    assert.equal(await button('插件').count(),0);
    const steam = page.getByRole('region',{name:'Steam',exact:true});
    const igdb = page.getByRole('region',{name:'IGDB',exact:true});
    await steam.getByText('Steam 商店资料').waitFor();
    await igdb.getByText('IGDB 游戏资料').waitFor();
    await steam.getByText('版本 1.2.3').waitFor();
    await igdb.getByText('版本 2.3.4').waitFor();
    for (const row of [steam,igdb]) {
      await row.getByText('支持类别：游戏').waitFor();
      assert.ok(await row.getByRole('checkbox').isChecked());
    }
    assert.equal(await steam.getByRole('button').count(),0);
    assert.equal(await steam.getByText(/凭据/).count(),0);
    const gear = igdb.getByRole('button',{name:'IGDB 配置凭据',exact:true});
    const warning = igdb.locator('span[role="status"]').filter({hasText:/^未配置 Twitch 凭据$/});
    await igdb.getByText('凭据状态未知').waitFor();
    assert.equal(await warning.count(),0);
    await gear.click();
    const dialog = page.getByRole('dialog',{name:'IGDB 配置'});
    const clear = dialog.getByRole('button',{name:'清除凭据'});
    assert.ok(await clear.isDisabled());
    const focusInDialog = async () => assert.ok(await dialog.evaluate(el => el.contains(document.activeElement)), '焦点应留在凭据弹窗');
    assert.ok(await dialog.getByLabel('Twitch Client ID').isDisabled());
    assert.ok(await button('保存凭据').isDisabled());
    assert.deepEqual(await page.evaluate(() => window.writes), []);
    assert.deepEqual(await page.evaluate(() => window.statusIds),['igdb','igdb']);
    await button('重试读取').click(); await dialog.getByText('未配置 Twitch 凭据').waitFor(); await focusInDialog();
    await button('关闭').click(); await warning.waitFor();
    // Read the actual painted text color, normalized by Edge to sRGB.
    assert.ok(await warning.evaluate(el => {
      const ctx = document.createElement('canvas').getContext('2d');
      ctx.fillStyle = getComputedStyle(el).color; ctx.fillRect(0,0,1,1);
      const [r,g,b] = ctx.getImageData(0,0,1,1).data;
      return r > g + 60 && r > b + 60 && el.getBoundingClientRect().width > 0;
    }));
    const toggle = igdb.getByRole('checkbox');
    await toggle.uncheck();
    await igdb.getByText('待保存 · 停用').waitFor();
    assert.equal(await igdb.getByText('已停用',{exact:true}).count(),0);
    assert.ok(await button('保存').isEnabled());
    await gear.click();
    const client = dialog.getByLabel('Twitch Client ID');
    const secret = dialog.getByLabel('Twitch Client Secret');
    for (const [action,success] of [['保存凭据','凭据已保存'],['替换凭据','凭据已替换']]) {
      assert.equal(await client.getAttribute('type'),'password');
      assert.equal(await secret.getAttribute('type'),'password');
      await client.fill('fixtureId');
      assert.ok(await button(action).isDisabled());
      await secret.fill('fixtureSecret');
      if (action === '保存凭据') {
        await page.evaluate(() => {window.failWrite = true;}); await button(action).click();
        await dialog.getByRole('alert').getByText(/保存凭据失败/).waitFor();
        assert.ok(await clear.isDisabled()); assert.equal(await warning.count(),1);
      }
      await button(action).click(); await dialog.getByText(success,{exact:true}).waitFor();
      await dialog.getByText('已配置 · 原凭据已隐藏').waitFor();
      await focusInDialog(); assert.equal(await warning.count(),0);
      assert.equal(await client.inputValue(),''); assert.equal(await secret.inputValue(),'');
    }
    await button('关闭').click(); assert.ok(await gear.evaluate(el => document.activeElement === el));
    assert.equal(await toggle.isChecked(),false);
    assert.deepEqual(await page.evaluate(() => window.settingsWrites),[]);
    await button('返回设置').click(); await settingsRow(page,'数据源管理').click();
    assert.ok(await toggle.isChecked());
    await igdb.getByText('已启用',{exact:true}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.settingsWrites),[]);
    assert.ok(await button('保存').isDisabled());
    await gear.click();
    await dialog.getByText('已配置 · 原凭据已隐藏').waitFor();
    await clear.click();
    assert.ok(await button('取消').evaluate(el => document.activeElement === el));
    await button('取消').click(); assert.ok(await clear.evaluate(el => document.activeElement === el));
    assert.equal(await page.evaluate(() => window.writes.filter(([cmd]) => cmd === 'clear_plugin_credentials').length),0);
    await page.evaluate(() => {window.failWrite = true;}); await clear.click(); await button('确认清除').click();
    await dialog.getByText(/清除凭据失败/).waitFor(); assert.equal(await warning.count(),0);
    await focusInDialog(); await clear.click(); await button('确认清除').click();
    await dialog.getByText('未配置 Twitch 凭据').waitFor(); await dialog.getByText('凭据已清除').waitFor(); await focusInDialog(); await button('关闭').click();
    await warning.waitFor();
    assert.deepEqual(await page.evaluate(() => [...new Set(window.statusIds)]),['igdb']);
    assert.deepEqual(await page.evaluate(() => window.writes),[
      ...Array(3).fill(['save_plugin_credentials','igdb',['clientId','clientSecret','pluginId']]),
      ...Array(2).fill(['clear_plugin_credentials','igdb',['pluginId']]),
    ]);
    await leaveSettings(page); await button('搜索').click();
    await page.getByLabel('搜索类别').selectOption('game'); await button('发现游戏').click();
    const results = page.getByRole('region',{name:'Steam 搜索结果'});
    await results.getByRole('button',{name:/游戏样本/}).click();
    await page.getByRole('dialog').getByText('游戏详情样本').waitFor(); await page.keyboard.press('Escape');
    await page.getByLabel('作品关键词').fill('测试'); await button('搜索作品').click();
    const failedGroup = page.getByRole('region',{name:'IGDB 搜索结果'});
    await failedGroup.getByRole('alert').getByText(/设置 → 数据源管理 → IGDB 齿轮/).waitFor();
    await results.getByRole('button',{name:/游戏样本/}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.queries.sort()),[['igdb',''],['igdb','测试'],['steam',''],['steam','测试']]);
    await button('设置').click(); await settingsRow(page,'数据源管理').click(); await gear.click();
    await client.fill('fixtureId'); await secret.fill('fixtureSecret'); await button('保存凭据').click();
    await dialog.getByText('已配置 · 原凭据已隐藏').waitFor(); await button('关闭').click();
    await leaveSettings(page); await failedGroup.getByRole('button',{name:'重试 IGDB'}).click();
    await failedGroup.getByRole('button',{name:/游戏样本/}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.queries.slice(4)),[['igdb','测试']]);
    await button('设置').click(); await settingsRow(page,'数据源管理').click();
    await toggle.uncheck();
    const credentialWrites = await page.evaluate(() => window.writes.length);
    await page.evaluate(() => {window.rejectSettings = true;});
    await gear.focus(); await page.keyboard.press('Tab');
    const save = button('保存');
    const saveFocused = () => save.evaluate(el => el === document.activeElement);
    assert.ok(await saveFocused());
    await page.keyboard.press('Enter');
    await button('保存中…').waitFor();
    await page.keyboard.press('Enter');
    await page.evaluate(() => window.rejectWrite());
    await page.getByRole('alert').waitFor();
    assert.equal((await page.locator('html').textContent()).includes('SYNTHETIC_SAVE_SETTINGS_FAILURE'),false);
    assert.equal(await page.getByRole('alert').innerText(),'数据源启停保存失败。草稿已保留，请再次保存。');
    assert.ok(await saveFocused());
    assert.equal(await toggle.isChecked(),false);
    await igdb.getByText('待保存 · 停用').waitFor();
    assert.equal(await igdb.getByText('已停用',{exact:true}).count(),0);
    await page.evaluate(() => {window.rejectSettings = false;});
    await page.keyboard.press('Enter'); await page.getByText('数据源设置已保存').waitFor();
    assert.equal(await page.getByRole('alert').count(),0);
    await igdb.getByText('已停用',{exact:true}).waitFor();
    assert.equal(await igdb.getByText(/待保存/).count(),0);
    assert.deepEqual(await page.evaluate(() => window.settingsWrites),Array(2).fill({sourceEnabled:{igdb:false}}));
    await button('返回设置').click(); await settingsRow(page,'数据源管理').click();
    assert.equal(await toggle.isChecked(),false);
    await gear.click(); await dialog.getByText('已配置 · 原凭据已隐藏').waitFor();
    assert.equal(await page.evaluate(() => window.writes.length),credentialWrites);
  } finally {await page.close();}
});

test('损坏的 IGDB 凭据可以整对替换或确认清除', async () => {
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      window.vaultState = 'corrupt';
      window.__TAURI_INTERNALS__ = {invoke:async cmd => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC'};
        if (cmd === 'list_library') return {rows:[],issues:[]};
        if (cmd === 'list_sources') return [{id:'igdb',name:'IGDB',categories:['game'],description:'游戏资料',auth:'twitch'}];
        if (cmd === 'plugin_credential_status') return window.vaultState;
        if (cmd === 'save_plugin_credentials') window.vaultState = 'configured';
        if (cmd === 'clear_plugin_credentials') window.vaultState = 'missing';
      }};
    });
    await page.goto(origin);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('设置').click();
    for (const action of ['替换凭据','清除凭据']) {
      await settingsRow(page,'数据源管理').click();
      await page.getByRole('region',{name:'IGDB',exact:true}).getByRole('status').filter({hasText:'已损坏'}).waitFor(); await button('IGDB 配置凭据').click();
      const dialog = page.getByRole('dialog',{name:'IGDB 配置'});
      await dialog.getByText('Twitch 凭据已损坏，无法使用').waitFor();
      if (action === '替换凭据') {
        await dialog.getByLabel('Twitch Client ID').fill('fixtureId');
        await dialog.getByLabel('Twitch Client Secret').fill('fixtureSecret');
        await button(action).click(); await dialog.getByText('凭据已替换').waitFor();
        await dialog.getByText('已配置 · 原凭据已隐藏').waitFor();
      } else {
        await button(action).click(); await button('确认清除').click();
        await dialog.getByText('凭据已清除').waitFor(); await dialog.getByText('未配置 Twitch 凭据').waitFor();
      }
      await button('关闭').click(); await button('返回设置').click();
      await page.evaluate(() => {window.vaultState = 'corrupt';});
    }
  } finally {await page.close();}
});

test('草稿凭据仅发送至输入时的接收方，切区后可查看慢速保存失败原因', async () => {
  const page = await browser.newPage();
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      window.probes = [];
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'list_library') return {rows:[],issues:[]};
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC',proxy:{mode:'system'}};
        if (cmd === 'get_sync_settings') return {enabled:true,hasSecret:false,encrypted:false,target:{kind:'webdav',url:'https://original.example',username:'',path:'/books'}};
        if (cmd === 'get_sync_status') return {phase:'ready',lastSuccessMs:null,preview:null,message:null,conflicts:[]};
         if (cmd === 'get_sync_size') return {recordBytes:1024,assetBytes:0,assetCount:0,largestAssetBytes:0,limitBytes:64*1024*1024,totalAssetLimitBytes:64*1024*1024};
        if (cmd === 'test_sync_connection') {window.probes.push(args); return null;}
        if (cmd === 'save_sync_settings') return new Promise((resolve,reject) => {window.rejectSave = () => reject('系统凭据库写入失败');});
      }};
    });
    await page.goto(origin);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('设置').click(); await settingsRow(page,'云同步设置').click();
    const password = page.getByLabel('令牌 / 密码',{exact:true});
    await page.getByLabel('用户名').fill('reader'); await password.fill('draft-A');
    await password.press('Control+a');
    await password.press('Shift+F10');
    const menu = page.getByRole('menu',{name:'快捷操作'});
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['粘贴','全选']);
    await page.keyboard.press('Escape');
    await menu.waitFor({state:'hidden'});
    assert.ok(await password.evaluate(input => input === document.activeElement));
    await page.getByLabel('远端路径').fill('/shelf'); assert.equal(await password.inputValue(),'draft-A');
    await page.getByLabel('服务地址').fill('https://other.example');
    assert.equal(await password.inputValue(),''); await button('测试连接').click();
    assert.equal(await page.evaluate(() => window.probes.length),0);
    await password.fill('draft-B'); await button('测试连接').click();
    assert.deepEqual(await page.evaluate(() => window.probes),[{target:{kind:'webdav',url:'https://other.example',path:'/shelf',username:'reader'},secret:'draft-B'}]);
    await page.getByLabel('用户名').fill('second'); assert.equal(await password.inputValue(),'');
    await button('Git').click(); await page.getByLabel('认证方式').selectOption('https');
    for (const [label,value] of [['仓库地址','https://git.example'],['用户名','second']]) {
      await password.fill('git-draft'); await page.getByLabel(label).fill(value); assert.equal(await password.inputValue(),'');
    }
    await button('S3').click(); const s3Secret = page.getByLabel('Secret Access Key');
    for (const [label,value] of [['服务端点','https://s3.example'],['存储桶','books'],['Access Key ID','second']]) {
      await s3Secret.fill('s3-draft'); await page.getByLabel(label,{exact:true}).fill(value); assert.equal(await s3Secret.inputValue(),'');
    }
    await s3Secret.fill('new-s3'); await page.getByLabel('区域').fill('us-east-1'); await page.getByLabel('对象前缀').fill('archive');
    assert.equal(await s3Secret.inputValue(),'new-s3'); await button('保存配置').click();
    await button('返回设置').click();
    await settingsRow(page,'网络与代理').click();
    await button('返回设置').click();
    await settingsRow(page,'云同步设置').click();
    assert.ok(await page.getByRole('switch',{name:'启用同步'}).isDisabled());
    await page.evaluate(() => window.rejectSave());
    await page.getByRole('alert').filter({hasText:'系统凭据库写入失败'}).waitFor();
    assert.equal(await page.getByLabel('服务地址').inputValue(),'https://original.example');
    assert.ok(await page.getByRole('button',{name:'立即同步'}).isEnabled());
  } finally {await page.close();}
});

async function openReadySync(page) {
  page.setDefaultTimeout(4000);
  await page.addInitScript(() => {
    const target = {kind:'git',url:'https://git.example/library',branch:'main',path:'',username:'',authenticated:false};
    window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
      switch (cmd) {
        case 'list_library': return {rows:[],issues:[]};
        case 'list_sources': return [];
        case 'read_settings': return {};
        case 'save_settings': return args.value;
        case 'get_sync_settings': return {enabled:true,target,hasSecret:false,encrypted:false};
        case 'get_sync_status': return {phase:'ready',lastSuccessMs:null,message:null,preview:null,conflicts:[]};
        case 'get_sync_size': return {recordBytes:1024,assetBytes:0,assetCount:0,largestAssetBytes:0,limitBytes:65536,totalAssetLimitBytes:65536};
        default: throw Error(cmd);
      }
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'设置',exact:true}).click();
  await settingsRow(page,'云同步设置').click();
}

test('云同步运行时 Escape、返回键、主侧栏与右键菜单均锁定离页', async () => {
  const page = await browser.newPage();
  try {
    await openReadySync(page);
    await deferCommand(page,'run_sync');
    await page.getByRole('button',{name:'立即同步'}).click();
    await page.getByRole('button',{name:'同步中…'}).waitFor();
    await page.keyboard.press('Escape');
    assert.ok(await page.getByRole('button',{name:'返回设置',exact:true}).isDisabled());
    assert.ok(await page.getByRole('button',{name:'书籍',exact:true}).isDisabled());
    assert.ok(await page.getByRole('button',{name:'设置',exact:true}).isDisabled());
    await page.locator('.settings-workspace').click({button:'right'});
    await page.getByRole('menu').waitFor();
    assert.equal(await page.getByRole('menuitem',{name:'返回之前页面'}).getAttribute('aria-disabled'),'true');
    assert.equal(await page.getByRole('menuitem',{name:'设置首页'}).getAttribute('aria-disabled'),'true');
    await page.keyboard.press('Escape');
    await page.getByRole('heading',{name:'云同步设置'}).waitFor();
    await page.evaluate(() => window.failCommand('同步中断'));
    await page.getByRole('button',{name:'重试同步'}).waitFor();
    assert.ok(!(await page.getByRole('button',{name:'返回设置',exact:true}).isDisabled()));
    assert.ok(!(await page.getByRole('button',{name:'书籍',exact:true}).isDisabled()));
  } finally {await page.close();}
});

test('网络与代理及导入导出页准确说明代理作用范围', async () => {
  const page = await browser.newPage();
  try {
    await openPreferences(page);
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await settingsRow(page,'网络与代理').click();
    await page.getByText(/仅作用于 Bangumi.*Windows 检查更新默认沿用系统代理.*Android 检查更新与豆瓣、微信读书同步均为直连/).waitFor();
    await page.getByRole('button',{name:'返回设置',exact:true}).click();
    await settingsRow(page,'导入导出').click();
    await page.getByText(/仅作用于 Bangumi.*豆瓣、微信读书同步与 Android 检查更新均为直连.*Windows 检查更新默认沿用系统代理/).waitFor();
  } finally {await page.close();}
});

test('同步提示偏好保存失败时显示错误并保留开关', async () => {
  const page = await browser.newPage();
  try {
    await openReadySync(page);
    await deferCommand(page,'save_settings');
    const notify = page.getByRole('switch',{name:'同步后结果提示'});
    await notify.click();
    await page.evaluate(() => window.failCommand('写入失败'));
    await page.getByRole('alert').filter({hasText:'保存设置失败：写入失败'}).waitFor();
    assert.ok(await notify.isChecked());
  } finally {await page.close();}
});

test('同步提示关闭后清除旧错误横幅，重新开启也不复现', async () => {
  const page = await browser.newPage();
  try {
    await openReadySync(page);
    await deferCommand(page,'run_sync');
    await page.getByRole('button',{name:'立即同步'}).click();
    await page.getByRole('button',{name:'同步中…'}).waitFor();
    await page.evaluate(() => window.failCommand('同步中断'));
    await page.getByRole('button',{name:'重试同步'}).waitFor();
    await leaveSettings(page);
    const banner = page.locator('.sync-banner');
    await banner.filter({hasText:'同步中断'}).waitFor();
    for (const checked of [false,true]) {
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await settingsRow(page,'云同步设置').click();
      await page.getByRole('switch',{name:'同步后结果提示'}).setChecked(checked);
      await leaveSettings(page);
      assert.equal(await banner.count(),0);
    }
  } finally {await page.close();}
});

test('同步设置从草稿探测到确认合并、过期重试和刷新', async () => {
  const page = await browser.newPage({viewport:{width:480,height:720}});
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      const empty = {message:null,lastSuccessMs:null,conflicts:[],preview:null};
      let state = {...empty,phase:'disabled'};
      let config = {enabled:false,target:null,hasSecret:false,encrypted:false};
      window.reads = 0;
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'list_library') {window.reads++; return {rows:[],issues:[]};}
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC',proxy:{mode:'system'}};
        if (cmd === 'get_sync_settings') return config;
        if (cmd === 'get_sync_status') return sessionStorage.recoverSync ? {...empty,phase:'error',message:'上次同步未完成，请重试'} : state;
         if (cmd === 'get_sync_size') return {recordBytes:1024,assetBytes:0,assetCount:0,largestAssetBytes:0,limitBytes:64*1024*1024,totalAssetLimitBytes:64*1024*1024};
        if (cmd === 'test_sync_connection') {window.probe = args; return null;}
        if (cmd === 'save_sync_settings') {
          await new Promise(resolve => {window.finishSave = resolve;});
          config = {enabled:args.enabled,target:args.target,hasSecret:!!args.secret,encrypted:args.encrypted};
          state = {...empty,phase:args.enabled ? 'ready':'disabled'}; return config;
        }
        if (cmd === 'run_sync') {
          if (window.applied) return {...empty,phase:'error',localApplied:true,message:'本地收藏已更新，请重试以完成记录写入'};
          const work = {title:'作品甲',eventCount:3,roundCount:1,latestEventMs:0,lastNote:'测试记录'};
          return state = {...empty,phase:'preview',preview:'opaque-token',conflicts:window.initial ? [] : [{key:'work-1',local:work,remote:null}]};
        }
        if (cmd === 'resolve_sync') {
          window.resolved = args;
          if (window.expire) {window.expire=false; throw '预览已过期';}
          return state = {...empty,phase:args.resolution.action === 'cancel' ? 'ready':'success',lastSuccessMs:0};
        }
      }};
    });
    await page.goto(origin);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('设置').click(); await settingsRow(page,'云同步设置').click();
    assert.equal(await page.getByRole('button',{name:/同步设置：/}).count(),0);
    await page.getByRole('switch',{name:'启用同步'}).check();
    await page.getByLabel('仓库地址').fill('https://git.example/library');
    await page.getByLabel('认证方式').selectOption('https');
    await page.getByLabel('令牌 / 密码',{exact:true}).fill('new-token');
    await page.getByLabel('分支名称').fill('books');
    assert.equal(await page.getByLabel('令牌 / 密码',{exact:true}).inputValue(),'new-token');
    await page.getByLabel('认证方式').selectOption('none'); await page.getByLabel('认证方式').selectOption('https');
    assert.equal(await page.getByLabel('令牌 / 密码',{exact:true}).inputValue(),'');
    await button('WebDAV').click(); await page.getByLabel('服务地址').fill('https://dav.example');
    await button('Git').click(); assert.equal(await page.getByLabel('仓库地址').inputValue(),'https://git.example/library');
    await button('WebDAV').click(); assert.equal(await page.getByLabel('服务地址').inputValue(),'https://dav.example');
    await button('S3').click(); await page.getByLabel('服务端点').fill('https://s3.example');
    await page.getByLabel('存储桶').fill('my-library'); await page.getByLabel('Access Key ID',{exact:true}).fill('fixture-id');
    await page.getByLabel('Secret Access Key').fill('fixture-secret');
    await page.getByLabel(/Path Style/).check();
    await page.getByLabel('使用数据加密').check();
    await page.getByLabel('数据加密口令').fill('sync-passphrase');
    await button('显示新凭据').click(); assert.equal(await button('隐藏新凭据').getAttribute('aria-pressed'),'true');
    await button('测试连接').click(); await page.getByText(/连接成功 ·/).waitFor();
    assert.deepEqual(await page.evaluate(() => window.probe),{target:{kind:'s3',endpoint:'https://s3.example',region:'auto',bucket:'my-library',prefix:'afterglow/',accessKeyId:'fixture-id',pathStyle:true},secret:'fixture-secret'});
    await button('保存配置').click();
    await button('返回设置').click();
    await settingsRow(page,'视图与书架').click();
    await button('返回设置').click();
    await settingsRow(page,'云同步设置').click();
    assert.ok(await page.getByRole('switch',{name:'启用同步'}).isDisabled());
    await page.evaluate(() => window.finishSave());
    await page.getByLabel('存储桶').waitFor();
    assert.equal(await page.getByLabel('存储桶').inputValue(),'my-library');
    assert.ok(await page.getByRole('switch',{name:'启用同步'}).isChecked());
    assert.equal(await page.getByPlaceholder(/已保存凭据/).inputValue(),'');
    assert.ok(await page.getByLabel('使用数据加密').isChecked());
    assert.equal(await page.getByLabel('数据加密口令').inputValue(),'');
    await page.getByLabel('存储桶').fill('other-bucket'); await page.getByText('目标已变更，请重新输入数据加密口令。').waitFor();
    assert.ok(await button('立即同步').isDisabled());
    await page.keyboard.press('Escape');
    await settingsRow(page,'云同步设置').waitFor();
    await page.keyboard.press('Escape');
    assert.equal(await button('展开侧边栏').getAttribute('aria-expanded'),'false');
    const indicator = button('云同步设置：已就绪');
    await indicator.hover(); await page.getByRole('tooltip',{name:'云同步设置：已就绪'}).waitFor();
    const controls = await Promise.all([button('设置').boundingBox(),indicator.boundingBox()]);
    assert.ok(Math.abs((controls[0].x+controls[0].width/2)-(controls[1].x+controls[1].width/2)) < 1);
    const icon = await button('设置').locator('svg').boundingBox();
    const dot = await indicator.locator('.sync-dot').boundingBox();
    assert.ok(Math.abs(icon.x+icon.width/2-dot.x-dot.width/2) < 1);
    await indicator.click();
    const run = button('立即同步');
    await run.click(); await page.getByRole('dialog').waitFor();
    await page.getByText(/取消会保持本地和远端原样/).waitFor();
    assert.ok(await button('确认合并').isDisabled()); await page.keyboard.press('Escape');
    await page.getByRole('dialog').waitFor({state:'hidden'});
    assert.deepEqual(await page.evaluate(() => window.resolved),{preview:'opaque-token',resolution:{action:'cancel'}});
    await run.click(); await page.getByRole('radio',{name:/采用远端.*此侧缺项/}).check(); await button('确认合并').click();
    await button('云同步设置：同步成功').waitFor();
    assert.deepEqual(await page.evaluate(() => window.resolved.resolution),{action:'select',choices:{'work-1':'remote'}});
    assert.equal(await page.evaluate(() => window.reads),2);
    for (const [label,side] of [['全部保留本地','local'],['全部采用远端','remote']]) {
      await run.click(); await button(label).click();
      assert.deepEqual(await page.evaluate(() => window.resolved.resolution),{action:'all',side});
    }
    await page.evaluate(() => {window.initial=true; window.expire=true;});
    await run.click(); await button('确认合并').click(); await page.getByRole('alert').filter({hasText:'预览已过期'}).waitFor();
    await button('重试同步').click(); await button('确认合并').click();
    assert.deepEqual(await page.evaluate(() => window.resolved.resolution),{action:'select',choices:{}});
    await page.getByText(/最近成功：1970年1月1日/).waitFor();
    const reads = await page.evaluate(() => {window.applied=true; return window.reads;});
    await run.click(); await page.getByRole('alert').filter({hasText:'本地收藏已更新'}).waitFor();
    assert.doesNotMatch(await page.getByRole('alert').innerText(),/本地数据未受影响/);
    assert.equal(await page.evaluate(() => window.reads),reads+1);
    assert.ok(await button('重试同步').isEnabled());
    await page.evaluate(() => {sessionStorage.recoverSync = '1';});
    await page.reload();
    await button('设置').click(); await settingsRow(page,'云同步设置').click();
    assert.equal(await page.getByRole('alert').innerText(),'上次同步未完成，请重试');
  } finally {await page.close();}
});

test('损坏文件单独提示，感想在冲突后可按新版本重试', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      const row = {work_id:4,identity:'manual-4',category:'book',title:'完整的书',outcome:'wanted',round_id:null,position_scaled:'0',completions:[],revision:'initial'};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid4',timeZone:'UTC',proxy:{mode:'direct'}};
        if (cmd === 'list_library') return {rows:[row],issues:['works/3.json：无效的文件格式']};
        if (cmd === 'get_work') return {...row};
        if (cmd === 'add_note') {
          if (args.revision === 'initial') {row.revision = 'edited'; throw Error('作品文件已改变，请重新载入后再保存');}
          if (args.workId !== 4 || args.revision !== row.revision) throw Error('缺少作品版本');
          row.latest_note = args.text;
        }
      }};
    });
    await page.goto(origin);
    await page.getByRole('alert').filter({hasText:'works/3.json'}).waitFor({timeout:2500});
    await page.getByRole('button',{name:/完整的书/}).click();
    await page.getByText('资料来源：手动录入',{exact:true}).waitFor({timeout:2500});
    await page.getByRole('button',{name:'写感想'}).click();
    const editor = page.getByRole('textbox',{name:/写感想/});
    await editor.fill('  '); await editor.press('Escape');
    await page.getByRole('button',{name:'写感想'}).click();
    await editor.fill('我的未保存感想');
    await editor.press('Escape');
    await page.getByRole('button',{name:'继续编辑'}).click();
    assert.equal(await editor.inputValue(),'我的未保存感想');
    const save = page.getByRole('button',{name:'保存感想'});
    await editor.press('Control+Enter');
    await page.getByRole('alert').filter({hasText:'作品文件已改变'}).waitFor();
    await page.getByRole('button',{name:'重新载入'}).click();
    assert.equal(await editor.inputValue(),'我的未保存感想');
    await save.click();
    await page.getByRole('dialog',{name:'完整的书'}).getByText('我的未保存感想',{exact:true}).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await settingsRow(page,'导入导出').click();
    await page.getByText('从旧版文件夹恢复空库').click();
    await page.getByText(/整份文件夹只能恢复到空库/).waitFor();
  } finally {await page.close();}
});

test('全局停用覆盖分类选择，重启仍生效，重新启用恢复原选择', async () => {
  const page = await browser.newPage({viewport:{width:400,height:650}});
  try {
    await page.addInitScript(() => {
      window.queries = [];
      window.__TAURI_INTERNALS__ = {invoke: async (cmd,args) => {
        const current = JSON.parse(localStorage.settings || '{"layout":"grid5","timeZone":"UTC","proxy":{"mode":"direct"},"disabledSources":{"book":["bangumi"]}}');
        if (cmd === 'list_sources') return [{id:'bangumi',name:'Bangumi',categories:['book','screen','game']},{id:'douban',name:'豆瓣',categories:['book','screen']}];
        if (cmd === 'read_settings') return current;
        if (cmd === 'save_settings') {
          window.patch = args.value;
          const next = {...current, sourceEnabled:{...current.sourceEnabled, ...args.value.sourceEnabled}, disabledSources:{...current.disabledSources, ...args.value.disabledSources}};
          localStorage.settings = JSON.stringify(next);
          return next;
        }
        if (cmd === 'list_library') return {rows:[],issues:[]};
        if (cmd === 'search_page') {
          window.queries.push([args.sourceId,args.category]);
          return new Promise(resolve => {window.finishSearch = () => resolve({cards:[],next:null,skipped:0});});
        }
        throw Error(cmd);
      }};
    });
    await page.goto(origin);
    const open = page.getByRole('button',{name:'数据源设置'});
    const dialog = page.getByRole('dialog',{name:'搜索数据源'});
    const checkbox = (name, source) => dialog.getByRole('group',{name}).getByRole('checkbox',{name:source});
    await page.getByRole('button',{name:'搜索',exact:true}).click();
    await open.click({timeout:3000});
    assert.equal(await dialog.getByRole('checkbox').count(),5);
    assert.equal(await checkbox('书籍','Bangumi').isChecked(),false);
    assert.ok(await checkbox('书籍','豆瓣').isChecked());
    await checkbox('书籍','豆瓣').uncheck();
    await page.keyboard.press('Escape');
    assert.ok(await open.evaluate(button => document.activeElement === button));
    await open.click();
    assert.ok(await checkbox('书籍','豆瓣').isChecked());
    await page.keyboard.press('Escape');
    await page.getByLabel('作品关键词').fill('三体');
    const search = page.getByRole('button',{name:'搜索作品'});
    await search.click();
    const manage = async () => {
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await settingsRow(page,'数据源管理').click({timeout:2500});
    };
    await manage();
    const switches = page.getByRole('main').getByRole('checkbox');
    await switches.first().waitFor();
    assert.equal(await switches.count(),2);
    assert.ok(await page.getByRole('checkbox',{name:'Bangumi'}).isChecked());
    await page.getByRole('checkbox',{name:'豆瓣'}).uncheck();
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.getByRole('status').filter({hasText:'数据源设置已保存'}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.patch),{sourceEnabled:{douban:false}});
    await page.evaluate(() => window.finishSearch());
    await leaveSettings(page);
    assert.ok(await search.isDisabled());
    assert.equal(await page.getByRole('region',{name:/搜索结果/}).count(),0);
    assert.ok(await page.getByRole('button',{name:'手动收藏'}).isEnabled());
    await page.getByLabel('作品关键词').press('Enter');
    assert.deepEqual(await page.evaluate(() => window.queries),[['douban','book']]);
    await page.getByLabel('搜索类别').selectOption('screen');
    await search.click();
    assert.deepEqual(await page.evaluate(() => window.queries),[['douban','book'],['bangumi','screen']]);
    await page.reload();
    await page.getByRole('button',{name:'搜索',exact:true}).click();
    await open.click();
    assert.equal(await checkbox('书籍','豆瓣').isChecked(),false);
    assert.equal(await checkbox('书籍','Bangumi').isChecked(),false);
    assert.ok(await checkbox('书籍','豆瓣').isDisabled());
    assert.ok(await checkbox('影视','豆瓣').isDisabled());
    assert.ok(await checkbox('游戏','Bangumi').isChecked());
    assert.equal(await checkbox('游戏','豆瓣').count(),0);
    await checkbox('影视','Bangumi').uncheck();
    await dialog.getByRole('button',{name:'保存'}).click();
    assert.deepEqual(await page.evaluate(() => window.patch),{disabledSources:{screen:['bangumi']}});
    await manage();
    await page.getByRole('checkbox',{name:'豆瓣'}).check();
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await leaveSettings(page);
    await open.click();
    assert.ok(await checkbox('书籍','豆瓣').isChecked());
    assert.ok(await checkbox('影视','豆瓣').isChecked());
    assert.equal(await checkbox('影视','Bangumi').isChecked(),false);
    assert.equal(await page.evaluate(() => JSON.parse(localStorage.settings).proxy.mode),'direct');
  } finally {await page.close();}
});

test('启动时等待已保存的偏好，再允许编辑数据源勾选', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      const settings = {layout:'grid5',timeZone:'UTC',proxy:{mode:'direct'},sourceEnabled:{bangumi:false}};
      window.__TAURI_INTERNALS__ = {invoke:async command => {
        if (command === 'read_settings') return new Promise(resolve => {window.readPreferences = () => resolve(settings);});
        if (command === 'list_sources') return [{id:'bangumi',name:'Bangumi',categories:['book']}];
        if (command === 'list_library') return {rows:[],issues:[]};
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await page.getByRole('status').filter({hasText:'读取设置'}).waitFor({timeout:2500});
    await page.evaluate(() => window.readPreferences());
    await settingsRow(page,'数据源管理').click({timeout:2500});
    assert.equal(await page.getByRole('checkbox',{name:'Bangumi'}).isChecked(),false);
  } finally {await page.close();}
});

test('重新载入后保留本轮目标和累计草稿，换轮时拦住旧输入', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      const row = {work_id:4,identity:'book-4',category:'book',title:'九章',outcome:'open',active:true,mode:'off',round_id:1,position_scaled:'0',revision:'initial',completions:[]};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid4',timeZone:'UTC',proxy:{mode:'direct'}};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work') return {...row};
        if (cmd === 'get_round_timeline') return {events:[],next_before:null};
        if (cmd === 'set_initial_goal' || cmd === 'record_progress') {
          if (args.revision !== row.revision || args.roundId !== row.round_id) throw Error('作品文件已改变，请重新载入后再保存');
          if (cmd === 'set_initial_goal') Object.assign(row,{revision:'saved',unit:args.unit,mode:'fixed',target_scaled:String(Number(args.target)*10)});
          if (cmd === 'record_progress') Object.assign(row,{revision:'recorded',position_scaled:String(Number(args.position)*10)});
        }
      }};
      window.editDisk = fields => Object.assign(row,fields);
    });
    await page.goto(origin);
    await page.getByRole('button',{name:/九章/}).click();
    await page.getByRole('button',{name:'进度模式'}).click();
    const unit = page.getByRole('textbox',{name:'进度单位'});
    const target = page.getByRole('textbox',{name:'总量'});
    const reload = page.getByRole('button',{name:'重新载入'});
    await unit.fill('节');
    await target.fill('9');
    await page.evaluate(() => window.editDisk({revision:'external-goal',unit:'章',target_scaled:'200',mode:'fixed'}));
    await page.getByRole('button',{name:'保存进度设置'}).click();
    await reload.click();
    assert.equal(await unit.inputValue(),'节');
    assert.equal(await target.inputValue(),'9');
    await page.getByRole('button',{name:'保存进度设置'}).click();
    const position = page.getByRole('textbox',{name:'累计到（节）'});
    const save = page.getByRole('button',{name:'确认进度'});
    await position.fill('7');
    await page.evaluate(() => window.editDisk({revision:'external-3',position_scaled:'30'}));
    await save.click();
    await reload.click();
    assert.equal(await position.inputValue(),'7');
    await save.click();
    await page.getByRole('dialog',{name:'九章'}).getByText('累计 7 / 9 节',{exact:true}).waitFor();
    await position.fill('8');
    await page.evaluate(() => window.editDisk({revision:'external-restart',round_id:2,position_scaled:'0'}));
    await save.click();
    await reload.click();
    await page.getByRole('alert').filter({hasText:'轮次已改变'}).waitFor({timeout:2500});
    assert.equal(await position.inputValue(),'8');
  } finally {await page.close();}
});

test('恢复收藏支持取消，失败保留路径，成功刷新书架', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      let rows = [];
      window.restores = [];
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid4',timeZone:'UTC',proxy:{mode:'direct'}};
        if (cmd === 'list_library') return {rows,issues:[]};
        if (cmd === 'restore_collection') {
          window.restores.push(args.source);
          if (args.source.endsWith('损坏')) throw Error('works/1.json 无效');
          rows = [{work_id:1,title:'恢复的书',category:'book',outcome:'wanted',completions:[]}];
          return rows.length;
        }
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await settingsRow(page,'导入导出').click();
    await page.getByText('从旧版文件夹恢复空库').click();
    const path = page.getByRole('textbox',{name:'备份文件夹路径'});
    const start = page.getByRole('button',{name:'恢复收藏',exact:true});
    const confirm = page.getByRole('button',{name:'确认恢复'});
    await path.fill('~/备份/损坏',{timeout:2500});
    await start.click();
    await page.getByRole('button',{name:'取消',exact:true}).click();
    assert.deepEqual(await page.evaluate(() => window.restores),[]);
    await start.click();
    await confirm.click();
    await page.getByRole('alert').filter({hasText:'works/1.json 无效'}).waitFor();
    assert.equal(await path.inputValue(),'~/备份/损坏');
    await path.fill('~/备份/完整');
    await start.click();
    await confirm.click();
    await page.getByRole('status').filter({hasText:'已恢复 1 部作品'}).waitFor();
    await leaveSettings(page);
    await page.getByRole('button',{name:/恢复的书/}).waitFor();
  } finally {await page.close();}
});

test('桌面右键支持快捷记录、弹窗分层返回、剪贴板和窄窗边界避让', async () => {
  const page = await browser.newPage({viewport:{width:720,height:480}});
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      const row = {work_id:42,title:'右键作品',category:'book',outcome:'open',round_id:3,
        active:true,mode:'fixed',unit:'章',position_scaled:'30',target_scaled:'100',completions:[],revision:'r1'};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work' && args.workId === row.work_id) return row;
        if (cmd === 'get_round_timeline') return {events:[],next_before:null};
        if (cmd === 'add_note' && args.workId === row.work_id && args.revision === row.revision) {
          row.latest_note = args.text;
          return;
        }
        throw Error(cmd);
      }};
      window.addEventListener('contextmenu', event => {window.handled = event.defaultPrevented;});
      Object.defineProperty(navigator,'clipboard',{value:{readText:async () => '右键粘贴'}});
    });
    await page.goto(origin);
    const menu = page.getByRole('menu',{name:'快捷操作'});
    const choose = name => menu.getByRole('menuitem',{name,exact:true}).click();
    const card = page.locator('.shelf-card');
    await card.click({button:'right'});
    await menu.waitFor();
    await page.locator('.page-header h1').click();
    await menu.waitFor({state:'hidden'});
    await card.click({button:'right'});
    await menu.waitFor();
    await page.mouse.move(706,470);
    await page.mouse.wheel(0,120);
    await menu.waitFor({state:'hidden'});
    await card.locator('.work-cover').click({button:'right'});
    await menu.waitFor();
    assert.equal(await page.evaluate(() => window.handled),true);
    assert.equal(await page.getByRole('dialog').count(),0);
    assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['我的记录','作品资料','记录进度','写感想','记录设置']);
    await choose('记录进度');
    const input = page.getByRole('textbox',{name:/累计到/});
    await input.waitFor();
    assert.ok(await input.evaluate(el => document.activeElement === el));
    await page.locator('.entry-identity').click({button:'right'});
    await menu.waitFor();
    await page.keyboard.press('Escape');
    await menu.waitFor({state:'hidden'});
    assert.equal(await page.getByRole('dialog').count(),1);
    await page.keyboard.press('Escape');
    assert.ok(await card.evaluate(el => document.activeElement === el));
    await card.click({button:'right'});
    await choose('写感想');
    const note = page.getByRole('textbox',{name:'给《右键作品》写感想'});
    await note.fill('草稿');
    await note.click({button:'right'});
    await choose('全选');
    await note.press('Shift+F10');
    await choose('粘贴');
    assert.equal(await note.inputValue(),'右键粘贴');
    await page.getByRole('button',{name:'保存感想'}).click();
    await page.getByRole('dialog',{name:'右键作品'}).getByText('右键粘贴',{exact:true}).waitFor();
    await page.keyboard.press('Escape');
    await page.mouse.click(706,470,{button:'right'});
    await menu.waitFor();
    const bounds = await menu.boundingBox();
    assert.ok(bounds.x >= 0 && bounds.y >= 0 && bounds.x + bounds.width <= 720 && bounds.y + bounds.height <= 480);
    await choose('手动收藏');
    await page.getByRole('dialog',{name:'手动收藏'}).waitFor();
  } finally {await page.close();}
});

test('全部与已读展示同一条逐刷时间轴，点击旧月份打开当轮记录', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      const base = {category:'book',outcome:'wanted',round_id:null,active:false,position_scaled:'0',completions:[]};
      const rows = [{...base,work_id:1,title:'想读的书'}, {...base,work_id:2,title:'归档的书',archived:true},
        {...base,work_id:3,title:'反复读的书',outcome:'open',round_id:13,pass_number:3,active:true,latest_note:'第三刷的感想',completions:[
          {round_id:11,pass_number:1,day:'2023-07-01',unit:'章'}, {round_id:12,pass_number:2,day:'2025-06-02',unit:'章'}]}];
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'list_library') return {rows,issues:[]};
        if (cmd === 'read_settings') return {layout:'grid4',timeZone:'Asia/Shanghai'};
        if (cmd === 'get_work') return rows.find(row => row.work_id === args.workId);
        if (cmd === 'shelf_action' && args.action === 'archive' && args.previous === 13) Object.assign(rows[2], {archived:true,active:false});
        if (cmd === 'delete_work') rows.splice(rows.findIndex(row => row.work_id === args.workId),1);
        if (cmd === 'get_round_timeline') return {events:[{event_id:'note',kind:'note',note_text:`轮次 ${args.roundId} 的感想`,position_scaled:null,occurred_at_ms:null,occurred_on:null}],next_before:null};
      }};
    });
    await page.goto(origin);
    const history = page.getByRole('region',{name:'已读',exact:true});
    await history.waitFor();
    await page.getByRole('region',{name:'在读'}).getByText('第三刷的感想').waitFor();
    const localFilter = page.getByRole('textbox',{name:'筛选本机收藏'});
    await page.keyboard.press('Control+f');
    assert.ok(await localFilter.evaluate(input => input === document.activeElement));
    await localFilter.fill('第三刷');
    assert.equal(await page.getByRole('group',{name:'收藏状态'}).getByRole('textbox').count(),0);
    await page.getByRole('status').filter({hasText:'匹配 1 部作品'}).waitFor();
    await localFilter.press('Enter');
    await page.getByRole('dialog').getByText('轮次 13 的感想').waitFor();
    await page.keyboard.press('Escape');
    assert.ok(await localFilter.evaluate(input => input === document.activeElement));
    await localFilter.press('Escape');
    assert.equal(await localFilter.inputValue(),'');
    await localFilter.fill('不存在的作品');
    await page.getByRole('heading',{name:'当前筛选下没有匹配的作品'}).waitFor();
    await page.getByRole('button',{name:'清空筛选',exact:true}).click();
    assert.equal(await localFilter.inputValue(),'');
    assert.equal(await history.getByText('第三刷的感想').count(),0);
    assert.deepEqual(await page.locator('.shelf-section h2').allTextContents(),['想读','在读','已读']);
    assert.deepEqual(await history.locator('h3').allTextContents(),['2025 年 6 月','2023 年 7 月']);
    assert.deepEqual(await history.locator('.pass-label').allTextContents(),['二刷','一刷']);
    const all = await history.innerText();
    await page.getByRole('button',{name:/^已读\s*1$/}).click();
    assert.equal(await history.innerText(),all);
    const firstPass = history.getByRole('button',{name:/一刷/});
    await firstPass.click();
    await page.getByText('轮次 11 的感想').waitFor();
    await page.keyboard.press('Escape');
    await firstPass.click({button:'right'});
    const menu = page.getByRole('menu',{name:'快捷操作'});
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['查看一刷记录','作品资料','查看当前状态']);
    await menu.getByRole('menuitem',{name:'查看一刷记录'}).click();
    await page.getByText('轮次 11 的感想').waitFor();
    await page.getByRole('button',{name:'查看当前状态'}).click();
    await page.getByText('轮次 13 的感想').waitFor();
    assert.ok(await page.getByRole('button',{name:'结束阅读'}).isVisible());
    await page.getByRole('button',{name:'记录设置'}).click();
    await page.getByRole('button',{name:'归档',exact:true}).click();
    await page.getByRole('button',{name:'继续本轮'}).waitFor();
    await page.keyboard.press('Escape');
    assert.equal(await history.innerText(),all);
    await page.getByRole('button',{name:/^全部\s*2$/}).click();
    assert.equal(await history.innerText(),all);
    assert.equal(await page.getByRole('region',{name:'在读'}).count(),0);
    await page.getByRole('button',{name:/^归档\s*2$/}).click();
    assert.equal(await history.count(),0);
    await page.getByRole('region',{name:'在读'}).getByText('三刷',{exact:true}).waitFor();
    await page.getByRole('region',{name:'想读'}).getByRole('button',{name:/归档的书/}).click();
    await page.getByRole('button',{name:'开始阅读'}).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('region',{name:'在读'}).getByRole('button',{name:/反复读的书/}).click();
    await page.getByRole('button',{name:'记录设置'}).click();
    await page.getByRole('button',{name:'删除条目'}).click();
    await page.getByRole('button',{name:'取消',exact:true}).click();
    await page.getByRole('button',{name:'继续本轮'}).waitFor();
    await page.getByRole('button',{name:'记录设置'}).click();
    await page.getByRole('button',{name:'删除条目'}).click();
    await page.getByRole('button',{name:'确认删除'}).click();
    await page.getByRole('dialog').waitFor({state:'hidden'});
    await page.getByRole('button',{name:/^归档\s*1$/}).waitFor();
    assert.equal(await page.getByText('反复读的书',{exact:true}).count(),0);
  } finally {await page.close();}
});

test('侧栏折叠后悬停半秒提示全名，自绘标题栏控制窗口、同步失焦态与窄窗零重叠', async () => {
  const page = await browser.newPage({viewport:{width:720,height:480}});
  try {
    await page.addInitScript(() => {
      window.isTauri = true;
      window.actions = [];
      let maximized = false;
      const callbacks = new Map();
      const listeners = new Map();
      let callbackId = 0;
      window.emitTauriEvent = (event, payload) => {
        for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({event, id, payload});
      };
      window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
        unregisterListener: (event, id) => {
          callbacks.delete(id);
          listeners.get(event)?.delete(id);
        },
      };
      window.__TAURI_INTERNALS__ = {
        metadata:{currentWindow:{label:'main'}},
        transformCallback(callback) {
          callbacks.set(++callbackId, callback);
          return callbackId;
        },
        invoke: async (command, args) => {
          if (command === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
          if (command === 'list_library') return {rows:[],issues:[]};
          if (command === 'list_sources') return [];
          if (command === 'plugin:window|is_maximized') return maximized;
          if (command === 'plugin:event|listen') {
            if (!listeners.has(args.event)) listeners.set(args.event, new Set());
            listeners.get(args.event).add(args.handler);
            return args.handler;
          }
          if (command === 'plugin:event|unlisten') return;
          if (command === 'check_app_update') return {status:'up-to-date',currentVersion:'0.4.1'};
          if (command === 'get_sync_settings') return {enabled:false,target:null,hasSecret:false,encrypted:false};
          if (command === 'get_sync_status') return {phase:'disabled',lastSuccessMs:null,message:null,preview:null,conflicts:[]};
          window.actions.push(command);
          if (command === 'plugin:window|toggle_maximize') {
            maximized = !maximized;
            window.emitTauriEvent('tauri://resize', {width:maximized ? 1440 : 720, height:maximized ? 900 : 480});
          }
        },
      };
    });
    await page.goto(origin);
    const checkTitleBarGeometry = async (label, expectBrandVisible) => {
      await page.waitForFunction(() =>
        Array.from(document.querySelectorAll('.title-bar, .title-bar *'))
          .every(el => el.getAnimations().every(a => a.playState !== 'running'))
      );
      const metrics = await page.evaluate(expectBrand => {
        const header = document.querySelector('.title-bar');
        const head = document.querySelector('.title-sidebar-head');
        const brand = document.querySelector('.title-sidebar-head .brand');
        const toggle = document.querySelector('.title-sidebar-head .sidebar-toggle');
        const drag = document.querySelector('.title-drag');
        const controls = document.querySelector('.window-controls');
        const buttons = [...document.querySelectorAll('.window-controls button')];
        const headerRect = header.getBoundingClientRect();
        const rects = [toggle, ...buttons].map(el => el.getBoundingClientRect());
        const overlaps = rects.some((a, i) => rects.slice(i + 1).some(b =>
          a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
        ));
        const withinHeader = rects.every(r =>
          r.left >= headerRect.left - 0.5 && r.right <= headerRect.right + 0.5 &&
          r.top >= headerRect.top - 0.5 && r.bottom <= headerRect.bottom + 0.5
        );
        const buttonStyles = buttons.map(btn => {
          const s = getComputedStyle(btn);
          return {radius:parseFloat(s.borderRadius), height:btn.getBoundingClientRect().height};
        });
        const dragSafe = head.hasAttribute('data-tauri-drag-region') &&
          brand.hasAttribute('data-tauri-drag-region') &&
          drag.hasAttribute('data-tauri-drag-region') &&
          !toggle.hasAttribute('data-tauri-drag-region') &&
          !controls.hasAttribute('data-tauri-drag-region') &&
          buttons.every(btn => !btn.hasAttribute('data-tauri-drag-region'));
        return {
          brandFits: !expectBrand || (brand.scrollWidth <= brand.clientWidth && brand.getBoundingClientRect().right <= toggle.getBoundingClientRect().left + 0.5),
          overlaps,
          withinHeader,
          dragSafe,
          overflowX: header.scrollWidth > header.clientWidth,
          roundedControls: buttonStyles.every(s => s.radius >= 6 && s.height < headerRect.height - 4),
          dragWidth: drag.getBoundingClientRect().width,
        };
      }, expectBrandVisible);
      assert.ok(metrics.brandFits, `${label} 品牌字标不应截断或与折叠键重叠`);
      assert.ok(!metrics.overlaps, `${label} 折叠键与窗口三键不应重叠`);
      assert.ok(metrics.withinHeader, `${label} 标题栏控件应全部落在标题栏边界内`);
      assert.ok(metrics.dragSafe, `${label} data-tauri-drag-region 边界应与按钮严格隔离`);
      assert.ok(!metrics.overflowX, `${label} 标题栏不应横向溢出`);
      assert.ok(metrics.roundedControls, `${label} 窗口三键应为独立圆角轻按钮`);
      assert.ok(metrics.dragWidth >= 12, `${label} 应保留可用空白拖拽区`);
    };

    await checkTitleBarGeometry('720x480 展开态', true);

    // 核对书架（Canvas）与设置（Grouped）下标题栏右段背景无缝衔接
    const shelfBg = await page.evaluate(() => ({
      drag: getComputedStyle(document.querySelector('.title-drag')).backgroundColor,
      controls: getComputedStyle(document.querySelector('.window-controls')).backgroundColor,
      workspace: getComputedStyle(document.querySelector('.workspace')).backgroundColor,
    }));
    assert.equal(shelfBg.drag, shelfBg.workspace);
    assert.equal(shelfBg.controls, shelfBg.workspace);
    await page.getByRole('button',{name:'设置',exact:true}).click();
    const settingsBg = await page.evaluate(() => ({
      drag: getComputedStyle(document.querySelector('.title-drag')).backgroundColor,
      controls: getComputedStyle(document.querySelector('.window-controls')).backgroundColor,
      workspace: getComputedStyle(document.querySelector('.settings-workspace')).backgroundColor,
    }));
    assert.equal(settingsBg.drag, settingsBg.workspace);
    assert.equal(settingsBg.controls, settingsBg.workspace);
    await page.getByRole('button',{name:'返回之前页面',exact:true}).click();

    // 验证窗口失焦降噪态（blur / focus 与 Tauri onFocusChanged 均生效）
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    assert.equal(await page.locator('.title-bar').getAttribute('data-focused'),'false');
    await page.waitForFunction(() => Number(getComputedStyle(document.querySelector('.title-bar .brand')).opacity) < 0.7);
    await page.evaluate(() => window.emitTauriEvent('tauri://focus', null));
    assert.equal(await page.locator('.title-bar').getAttribute('data-focused'),'true');
    await page.waitForFunction(() => Number(getComputedStyle(document.querySelector('.title-bar .brand')).opacity) > 0.95);

    await page.getByRole('button',{name:'折叠侧边栏'}).click();
    const statistics = page.getByRole('button',{name:'个人统计'});
    assert.equal(await statistics.innerText(),'');
    await page.clock.install();
    await statistics.hover();
    await page.clock.fastForward(300);
    assert.equal(await page.getByRole('tooltip').count(),0);
    await page.clock.fastForward(200);
    await page.getByRole('tooltip',{name:'个人统计'}).waitFor();
    assert.ok((await page.locator('.sidebar-tooltip').boundingBox()).y < (await statistics.boundingBox()).y);
    await page.getByRole('button',{name:'展开侧边栏'}).click();
    assert.equal(await statistics.innerText(),'个人统计');
    for (const name of ['最小化','最大化','恢复','关闭窗口']) await page.getByRole('button',{name,exact:true}).click();
    assert.deepEqual(await page.evaluate(() => window.actions),['plugin:window|minimize','plugin:window|toggle_maximize','plugin:window|toggle_maximize','plugin:window|close']);

    // 400x650 窄窗下（折叠态与展开态）均保证零挤压零重叠零溢出
    await page.setViewportSize({width:400,height:650});
    await checkTitleBarGeometry('400x650 展开态', true);
    await page.getByRole('button',{name:'折叠侧边栏'}).click();
    await checkTitleBarGeometry('400x650 折叠态', false);
  } finally { await page.close(); }
});

async function openUpdatePage(page, checkError = '') {
  page.setDefaultTimeout(5000);
  await page.addInitScript(error => {
    window.isTauri = true;
    const release = {
      status:'available', platform:'windows', currentVersion:'0.4.1', version:'0.5.0', notes:'修复书架滚动\n新增导入预览',
      publishedAt:'2026-12-21T08:00:00Z', releaseUrl:'https://github.com/niancapy/afterglow/releases/tag/v0.5.0',
      assetName:'Afterglow_0.5.0_windows_x64-standard-setup.exe', assetSize:4194304, sha256:'a'.repeat(64),
    };
    const callbacks = new Map();
    let id = 0;
    const mock = window.updates = {
      checks:0, downloads:[], installs:[], checkError:error, result:release,
      progress(payload) {
        callbacks.get(mock.listener)({event:'afterglow-update-progress', id:mock.listener, payload});
      },
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener:(_, listener) => callbacks.delete(listener),
    };
    window.__TAURI_INTERNALS__ = {
      metadata:{currentWindow:{label:'main'}},
      transformCallback(callback) {
        callbacks.set(++id,callback);
        return id;
      },
      async invoke(command,args) {
        if (command === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai',proxy:{mode:'system'}};
        if (command === 'list_library') return {rows:[],issues:[]};
        if (command === 'plugin:window|is_maximized') return false;
        if (command === 'get_sync_settings') return {enabled:false,target:null,hasSecret:false,encrypted:false};
        if (command === 'get_sync_status') return {phase:'disabled',lastSuccessMs:null,message:null,preview:null,conflicts:[]};
        if (command === 'check_app_update') {
          mock.checks++;
          if (mock.checkError) throw mock.checkError;
          return mock.result;
        }
        if (command === 'open_android_update') {
          mock.opened = args;
          return;
        }
        if (command === 'plugin:event|listen' && args.event === 'afterglow-update-progress') {
          mock.listener = args.handler;
          return args.handler;
        }
        if (command === 'plugin:event|unlisten') {
          mock.unlistened = args.event;
          return;
        }
        if (command === 'download_app_update') {
          mock.downloads.push(args);
          return new Promise((resolve,reject) => {
            mock.complete = () => resolve({
              version:'0.5.0',assetName:release.assetName,filePath:'C:/Temp/update.exe',sha256:release.sha256,size:4194304,
            });
            mock.fail = reject;
          });
        }
        if (command === 'cancel_app_update_download') {
          if (mock.finishOnCancel) return mock.complete();
          return mock.fail('cancelled');
        }
        if (command === 'install_app_update') {
          mock.installs.push(args);
          if (mock.installError) throw mock.installError;
          return;
        }
        throw Error(`Unexpected command ${command}`);
      },
    };
  },checkError);
  await page.goto(origin);
}

test('Windows 启动提醒展示版本与改动，下载后确认才启动安装程序', async () => {
  const page = await browser.newPage({viewport:{width:720,height:480}});
  try {
    await openUpdatePage(page);
    const trigger = page.getByRole('button',{name:'发现新版本 v0.5.0'});
    const dialog = page.getByRole('dialog');
    await trigger.click();
    await dialog.getByText('当前版本 v0.4.1 → v0.5.0').waitFor();
    assert.equal(await dialog.locator('time').getAttribute('datetime'),'2026-12-21T08:00:00Z');
    assert.match(await dialog.getByRole('region',{name:'改动说明'}).innerText(),/修复书架滚动\n新增导入预览/);
    await page.keyboard.press('Escape');
    assert.ok(await trigger.evaluate(button => button === document.activeElement));
    await trigger.click();
    await dialog.getByRole('button',{name:'稍后'}).click();
    await trigger.click();
    await dialog.getByRole('button',{name:'立即下载更新'}).click();
    await page.evaluate(() => {
      window.updates.progress({version:'0.5.0',downloaded:1048576,total:4194304});
      window.updates.progress({version:'0.6.0',downloaded:4194304,total:4194304});
    });
    await dialog.getByText('已下载 1.0 MB · 25%').waitFor();
    assert.equal(await dialog.getByRole('progressbar').evaluate(bar => bar.position),0.25);
    assert.deepEqual(await page.evaluate(() => window.updates.downloads),[{version:'0.5.0'}]);
    await page.evaluate(() => window.updates.complete());
    await page.getByRole('dialog',{name:'安装包已下载完成，是否立即安装？'}).waitFor();
    await dialog.getByText(/SHA-256.*自动关闭.*自动重新打开 Afterglow/).waitFor();
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[]);
    assert.equal(await page.evaluate(() => window.updates.unlistened),'afterglow-update-progress');
    await dialog.getByRole('button',{name:'立即安装'}).click();
    await dialog.getByText(/正在打开安装程序，安装时将自动关闭当前应用并在完成后重新打开/).waitFor();
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[{version:'0.5.0'}]);
  } finally { await page.close(); }
});

test('后台下载完成时等待手动收藏弹窗关闭再询问安装', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('发现新版本 v0.5.0').click();
    await button('立即下载更新').click();
    await button('后台下载').click();
    await button('手动收藏').click();
    await page.evaluate(() => window.updates.complete());
    await page.locator('button[aria-label="等待安装 v0.5.0"]').waitFor();
    assert.equal(await page.locator('dialog[open]').count(),1);
    await page.getByRole('dialog',{name:'手动收藏'}).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('dialog',{name:'安装包已下载完成，是否立即安装？'}).waitFor();
    await page.keyboard.press('Escape');
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[]);
  } finally { await page.close(); }
});

test('设置与弹窗共享下载进度，取消、校验失败、稍后安装和安装失败均可独立恢复', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('发现新版本 v0.5.0').click();
    await button('立即下载更新').click();
    await button('后台下载').click();
    await button('设置').click();
    await settingsRow(page,'检查更新').click();
    await page.evaluate(() => window.updates.progress({version:'0.5.0',downloaded:1572864,total:null}));
    await page.getByText('已下载 1.5 MB',{exact:true}).waitFor();
    await button('取消下载').click();
    await button('立即下载更新').waitFor();
    assert.equal(await page.getByRole('alert').count(),0);
    await button('立即下载更新').click();
    await page.evaluate(() => window.updates.fail('SHA-256 校验不一致'));
    assert.equal(await page.getByRole('alert').innerText(),'下载更新失败：SHA-256 校验不一致');
    assert.equal(await page.getByText(/更新检查失败/).count(),0);
    await page.getByText(/修复书架滚动/).waitFor();
    await button('重试下载').click();
    await page.evaluate(() => window.updates.complete());
    const dialog = page.getByRole('dialog',{name:'安装包已下载完成，是否立即安装？'});
    await dialog.getByRole('button',{name:'稍后安装'}).click();
    assert.ok(await button('等待安装 v0.5.0').evaluate(element => element === document.activeElement));
    await button('等待安装 v0.5.0').click();
    await dialog.getByRole('button',{name:'稍后安装'}).click();
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[]);
    await page.evaluate(() => { window.updates.installError = '拒绝访问'; });
    await button('立即安装').click();
    await page.getByText('打开安装程序失败：拒绝访问').waitFor();
    await page.evaluate(() => { window.updates.installError = ''; });
    await button('重试安装').click();
    await page.getByText(/正在打开安装程序/).waitFor();
    assert.equal(await page.evaluate(() => window.updates.checks),1);
    assert.deepEqual(await page.evaluate(() => window.updates.downloads),[{version:'0.5.0'},{version:'0.5.0'},{version:'0.5.0'}]);
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[{version:'0.5.0'},{version:'0.5.0'}]);
  } finally { await page.close(); }
});

test('安装前复验失败可直接重新下载并再次确认', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page);
    const button = name => page.getByRole('button',{name,exact:true});
    await button('发现新版本 v0.5.0').click();
    await button('立即下载更新').click();
    await page.evaluate(() => {
      window.updates.installError = '安装包 SHA-256 已变化，请重新下载';
      window.updates.complete();
    });
    await button('立即安装').click();
    await page.getByRole('alert').filter({hasText:'安装包 SHA-256 已变化'}).waitFor();
    assert.equal(await button('重新下载').count(),1);
    assert.equal(await page.getByText(/安装包已通过/).count(),0);
    await button('重新下载').click();
    await page.evaluate(() => window.updates.complete());
    await page.getByRole('dialog',{name:'安装包已下载完成，是否立即安装？'}).waitFor();
    assert.deepEqual(await page.evaluate(() => window.updates.installs),[{version:'0.5.0'}]);
    assert.equal(await page.evaluate(() => window.updates.checks),1);
  } finally { await page.close(); }
});

test('点击取消与下载完成交错时回到可下载态', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page);
    await page.getByRole('button',{name:'发现新版本 v0.5.0'}).click();
    await page.getByRole('button',{name:'立即下载更新'}).click();
    await page.evaluate(() => { window.updates.finishOnCancel = true; });
    await page.getByRole('button',{name:'取消下载'}).click();
    await page.getByRole('progressbar').waitFor({state:'hidden'});
    assert.equal(await page.getByRole('button',{name:'立即下载更新'}).count(),1);
    assert.equal(await page.getByRole('alert').count(),0);
  } finally { await page.close(); }
});

test('取消时清理临时文件失败仍须显示错误', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page);
    await page.getByRole('button',{name:'发现新版本 v0.5.0'}).click();
    await page.getByRole('button',{name:'立即下载更新'}).click();
    await page.evaluate(() => window.updates.fail('cancelled，清理临时文件失败：拒绝访问'));
    await page.getByRole('progressbar').waitFor({state:'hidden'});
    assert.match(await page.getByRole('dialog').innerText(),/清理临时文件失败：拒绝访问/);
    await page.getByRole('button',{name:'重试下载'}).waitFor();
  } finally { await page.close(); }
});

test('检查失败可重新检查，手动检查支持无改动说明的版本', async () => {
  const page = await browser.newPage();
  try {
    await openUpdatePage(page,'连接超时');
    await page.getByRole('button',{name:'设置',exact:true}).click();
    await settingsRow(page,'检查更新').click();
    await page.getByText('更新检查失败：连接超时').waitFor();
    await page.evaluate(() => {
      window.updates.checkError = '';
      window.release = {...window.updates.result,notes:''};
      window.updates.result = {status:'up-to-date',currentVersion:'0.4.1'};
    });
    await page.getByRole('button',{name:'重新检查'}).click();
    await page.getByText('当前已是最新版本 v0.4.1。').waitFor();
    await page.evaluate(() => { window.updates.result = window.release; });
    await page.getByRole('button',{name:'检查更新'}).click();
    await page.getByText('本次更新未附带详细说明').waitFor();
    await page.getByRole('button',{name:'立即下载更新'}).waitFor();
  } finally { await page.close(); }
});

test('Android 启动零检查，手动检查一次并通过浏览器打开对应架构 APK', async () => {
  const page = await browser.newPage(android);
  try {
    await openUpdatePage(page);
    await page.getByRole('button',{name:'手动收藏'}).waitFor();
    assert.equal(await page.evaluate(() => window.updates.checks),0);
    const version = JSON.parse(readFileSync(new URL('../package.json',import.meta.url))).version;
    await page.evaluate(currentVersion => {
      const {sha256, ...release} = window.updates.result;
      const assetName = 'Afterglow_0.5.0_android_arm64.apk';
      window.updates.result = {...release,platform:'android',currentVersion,assetName,
        downloadUrl:release.releaseUrl.replace('/tag/','/download/')+'/'+assetName};
    },version);
    await page.getByRole('button',{name:'设置',exact:true}).tap();
    const update = settingsRow(page,'检查更新');
    await update.getByText('v'+version,{exact:true}).waitFor();
    assert.equal(await page.evaluate(() => window.updates.checks),0);
    await update.tap();
    await page.getByRole('region',{name:'改动说明'}).getByText(/修复书架滚动\s*新增导入预览/).waitFor();
    await page.getByText(/安装包：Afterglow_0\.5\.0_android_arm64\.apk/).waitFor();
    assert.equal(await page.evaluate(() => window.updates.checks),1);
    assert.equal(await page.getByRole('button',{name:/立即下载更新|立即安装/}).count(),0);
    await page.getByRole('button',{name:'在浏览器下载 APK'}).tap();
    assert.deepEqual(await page.evaluate(() => {
      const {checks,opened,downloads,installs} = window.updates;
      return {checks,opened,downloads,installs};
    }),{checks:1,opened:{version:'0.5.0'},downloads:[],installs:[]});
  } finally { await page.close(); }
});

for (const [name, check] of [['搜索结果按收藏身份加载详情与封面',checkSavedSearch],['IMDb 仅在影视并发搜索，单源失败可重试并查看详情',checkImdbSearch],['微信读书收藏从本机打开并显式刷新资料',checkWeReadRefresh],['起点中文网仅在书籍搜索，单源失败可重试并显式刷新已收藏资料',checkQidianSearchAndRefresh],['搜索忽略过期响应并重试原页',checkSearch],['热力图日期与弹窗焦点',checkStatistics]]) {
  test(name, async () => {
    const page = await browser.newPage();
    try {await check(page, origin);} finally {await page.close();}
  });
}

for (const [category,collection,labels,chosen,status] of [
  ['book','书架',['想读','在读','已读'],'想读','wanted'],
  ['screen','片单',['想看','在看','已看'],'在看','active'],
  ['game','游戏库',['想玩','在玩','玩过'],'玩过','completed'],
]) {
  test(`未收藏条目展开资料并加入${chosen}后切到我的记录`, async () => {
    const page = await browser.newPage();
    try {await checkCollectCandidate(page, origin, category, collection, labels, chosen, status);} finally {await page.close();}
  });
}

test('想玩的游戏恢复到游戏库，开始游玩后按成就数量显示进度', async () => {
  const page = await browser.newPage();
  try {
    await page.addInitScript(() => {
      const row = {work_id:1,category:'game',title:'测试游戏',outcome:'wanted',archived:true,round_id:null,position_scaled:'0',completions:[],game:{hours_scaled:'0',platforms:[],rounds:{}}};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC'};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work') return row;
        if (cmd === 'shelf_action' && args.action === 'restore') {row.archived = false; return;}
        if (cmd === 'start_round' && !row.archived) {Object.assign(row,{active:true,outcome:'open',round_id:2,mode:'off'}); return;}
        if (cmd === 'set_initial_goal') {Object.assign(row,{unit:args.unit,mode:'ongoing'}); return;}
        if (cmd === 'record_progress' && args.position === '3') {Object.assign(row,{position_scaled:'30',revision:'advanced'}); return;}
        if (cmd === 'get_round_timeline') return {events:row.position_scaled === '0' ? [] : [{event_id:'advance',kind:'progress',previous_scaled:'0',position_scaled:row.position_scaled,note_text:null,occurred_at_ms:null,occurred_on:null}],next_before:null};
        throw Error(cmd);
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'游戏',exact:true}).click();
    assert.equal(await page.getByRole('heading',{name:'收藏的游戏均已归档'}).count(),1);
    await page.getByRole('button',{name:'查看归档',exact:true}).click();
    await page.getByRole('button',{name:/测试游戏/}).click();
    await page.getByRole('button',{name:'记录设置'}).click();
    await page.getByRole('button',{name:'恢复到游戏库'}).click({timeout:2500});
    await page.getByRole('button',{name:'开始游玩'}).click();
    await page.getByRole('button',{name:'结束本轮'}).waitFor();
    await page.getByRole('button',{name:'设置成就进度'}).click({timeout:2500});
    await page.getByRole('dialog',{name:'成就进度'}).getByLabel('记录成就进度').check();
    await page.getByLabel('已解锁',{exact:true}).fill('4');
    await page.getByLabel('成就总数').fill('4');
    await page.getByText('保存后将同时记录本轮全成就。').waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('button',{name:'记录设置'}).click();
    await page.getByRole('button',{name:'自定义进度'}).click();
    const unit = page.getByRole('textbox',{name:'进度单位'});
    assert.equal(await unit.inputValue(),'小时');
    await unit.fill('成就');
    await page.getByRole('button',{name:'保存进度设置'}).click();
    await page.getByRole('textbox',{name:'累计到（成就）'}).fill('3');
    await page.getByRole('button',{name:'确认进度'}).click();
    await page.getByRole('list',{name:'本轮记录'}).getByText('游玩进度 0 → 3 成就',{exact:true}).waitFor();
  } finally {await page.close();}
});

test('零进度游戏结束有目标的本轮，确认前保留原进度', async () => {
  const page = await browser.newPage();
  page.setDefaultTimeout(3500);
  try {
    await page.addInitScript(() => {
      const row = {work_id:5,category:'game',title:'固定目标游戏',active:true,outcome:'open',round_id:3,mode:'fixed',unit:'关',position_scaled:'0',target_scaled:'90',revision:'v1',completions:[],game:{platforms:[],rounds:{}}};
      window.finishes = [];
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC'};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work') return row;
        if (cmd === 'get_round_timeline') return {events:[],next_before:null};
        if (cmd === 'shelf_action') {window.finishes.push(args.action.finish);return;}
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'游戏',exact:true}).click();
    await page.getByRole('button',{name:/固定目标游戏/}).click();
    for (const choice of ['取消','确认完成']) {
      await page.getByRole('button',{name:'记录设置'}).click();
      await page.getByRole('button',{name:'结束本轮'}).click();
      await page.getByText('将剩余 9 关 补足并完成本轮。').waitFor();
      assert.equal(await page.evaluate(() => window.finishes.length),0);
      await page.getByRole('button',{name:choice,exact:true}).click();
    }
    assert.deepEqual(await page.evaluate(() => window.finishes),[{position:'0',target:'90'}]);
  } finally {await page.close();}
});

test('游戏累计时长冲突后保留输入，平台多选，里程碑补足可取消', async () => {
  const page = await browser.newPage();
  page.setDefaultTimeout(3500);
  try {
    await page.addInitScript(() => {
      const game = {hours_scaled:'485',needs_initial_hours:false,platforms:['PC'],rounds:{2:{enabled:true,unlocked:28,total:40,cleared:false,perfected:false}}};
      const row = {work_id:1,category:'game',title:'游玩档案',active:true,outcome:'open',round_id:2,position_scaled:'0',completions:[],revision:'first',facts:[{label:'平台',value:'掌机、PC'}],game};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'UTC'};
        if (cmd === 'list_library') return {rows:[row],issues:[]};
        if (cmd === 'get_work') return row;
        if (cmd === 'get_round_timeline') return {events:game.rounds[2].perfected ? [{event_id:'game',kind:'game',game_description:'全成就',occurred_at_ms:1700000000000,note_text:null}] : [],next_before:null};
        if (cmd === 'save_game_record') {
          if (args.revision !== row.revision || !args.eventId || args.workId !== 1) throw Error('无效的写入');
          if (args.change.add_hours === '2') {
            if (row.revision === 'first') {game.hours_scaled = '500';row.revision='external';throw Error('磁盘版本已改变');}
            game.hours_scaled='520';
          } else if (args.change.add_hours === '1.5' && args.change.round.unlocked === 42 && args.change.round.total === 42) {
            game.hours_scaled='535';Object.assign(game.rounds[2],args.change.round);
          } else if (args.change.platforms) game.platforms=args.change.platforms;
          else if (args.change.round?.confirm_fill && args.change.round.round_id === 2 && args.change.round.perfected) {
            Object.assign(game.rounds[2],{unlocked:40,perfected:true});
          } else throw Error('意外的游戏动作');
          row.revision=crypto.randomUUID(); return;
        }
        throw Error(cmd);
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'游戏',exact:true}).click();
    await page.getByRole('button',{name:/游玩档案/}).click();
    await page.getByRole('button',{name:'添加时长'}).click();
    const hours = page.getByLabel('本次新增小时数');
    await hours.fill('0');
    await hours.press('Tab');
    assert.match(await hours.getAttribute('aria-invalid') ?? '',/true/);
    await page.getByText('新增时长须大于 0，最多保留一位小数。').waitFor();
    await hours.fill('2');
    await page.getByText('保存后共 50.5 小时').waitFor();
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.getByRole('button',{name:'重新载入'}).click();
    await page.getByText('保存后共 52 小时').waitFor();
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.getByText('52 小时',{exact:true}).waitFor();
    await page.getByRole('button',{name:'编辑游玩平台'}).click();
    assert.ok(await page.getByRole('button',{name:'保存',exact:true}).isDisabled());
    await page.getByLabel('Nintendo Switch').check();
    await page.getByLabel('掌机').check();
    await page.getByLabel('PC',{exact:true}).uncheck();
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.getByRole('checkbox',{name:'全成就',exact:true}).check();
    await page.getByText('将已解锁成就从 28 补到 40').waitFor();
    await page.getByRole('button',{name:'取消',exact:true}).click();
    assert.equal(await page.getByRole('checkbox',{name:'全成就',exact:true}).isChecked(),false);
    await page.getByRole('checkbox',{name:'全成就',exact:true}).check();
    await page.getByRole('button',{name:'确认补足'}).click();
    await page.getByText('已解锁 40 / 40').waitFor();
    await page.getByRole('list',{name:'本轮记录'}).getByText('全成就').waitFor();
    assert.equal(await page.getByRole('checkbox',{name:'已通关',exact:true}).isChecked(),false);
    await page.getByRole('button',{name:'更新成就进度'}).click();
    await page.getByLabel('已解锁',{exact:true}).fill('42');
    await page.getByLabel('成就总数').fill('42');
    await page.getByLabel('同时追加小时数').fill('1.5');
    await page.getByRole('button',{name:'保存',exact:true}).click();
    await page.getByText('53.5 小时',{exact:true}).waitFor();
    await page.getByText('已解锁 42 / 42').waitFor();
  } finally {await page.close();}
});

test('游戏草稿重载时保留新增平台、显示最新成就并保护原轮次', async () => {
  const page = await browser.newPage({viewport:{width:400,height:650}});
  page.setDefaultTimeout(3500);
  try {
    await page.addInitScript(() => {
      const round = {enabled:true,unlocked:28,total:40,cleared:false,perfected:false};
      const game = {hours_scaled:'485',needs_initial_hours:false,platforms:['PC','Xbox'],rounds:{2:round}};
      const row = {work_id:1,identity:'game-1',category:'game',title:'游玩草稿',active:true,outcome:'open',round_id:2,position_scaled:'0',completions:[],revision:'v1',game};
      window.__TAURI_INTERNALS__ = {invoke:async (cmd,args) => {
        if (cmd === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
        if (cmd === 'list_library') return {rows:[structuredClone(row)],issues:[]};
        if (cmd === 'get_work') return structuredClone(row);
        if (cmd === 'get_round_timeline') return {events:[],next_before:null};
        if (cmd !== 'save_game_record') throw Error(cmd);
        if (args.change.platforms && row.revision === 'v1') {
          game.platforms = ['PC','PlayStation']; row.revision = 'v2';
        } else if (args.change.round && row.revision === 'v3') {
          Object.assign(round,{unlocked:32,total:45}); row.revision = 'v4';
        } else if (row.revision === 'v5') {
          row.round_id = 3; row.revision = 'v6';
        }
        if (args.revision !== row.revision) throw Error('磁盘版本已改变');
        if (args.change.platforms) {game.platforms=args.change.platforms; row.revision='v3';}
        else {Object.assign(round,args.change.round); row.revision='v5';}
      }};
    });
    await page.goto(origin);
    await page.getByRole('button',{name:'游戏',exact:true}).click();
    await page.getByRole('button',{name:/游玩草稿/}).click();
    await page.getByRole('button',{name:'编辑游玩平台'}).click();
    const save = page.getByRole('button',{name:'保存',exact:true});
    const reload = page.getByRole('button',{name:'重新载入'});
    await page.getByLabel('PC',{exact:true}).uncheck();
    await page.getByLabel('Nintendo Switch').check();
    await save.click();
    await reload.click();
    assert.ok(await page.getByLabel('PlayStation').isChecked());
    assert.ok(!await page.getByLabel('Xbox').isChecked());
    assert.ok(!await page.getByLabel('PC',{exact:true}).isChecked());
    assert.ok(await page.getByLabel('Nintendo Switch').isChecked());
    await save.click();
    await page.getByText('PlayStation、Nintendo Switch',{exact:true}).waitFor();
    await page.getByRole('button',{name:'更新成就进度'}).click();
    await page.getByLabel('已解锁',{exact:true}).fill('30');
    await save.click();
    await reload.click();
    await page.getByRole('status').filter({hasText:'已解锁 32 / 45'}).waitFor();
    assert.equal(await page.getByLabel('已解锁',{exact:true}).inputValue(),'30');
    assert.equal(await page.getByLabel('成就总数').inputValue(),'45');
    await page.getByLabel('已解锁',{exact:true}).fill('33');
    await page.getByRole('button',{name:'确认保存'}).click();
    await page.getByText('已解锁 33 / 45',{exact:true}).waitFor();
    await page.getByRole('button',{name:'更新成就进度'}).click();
    await page.getByLabel('已解锁',{exact:true}).fill('34');
    await save.click();
    await reload.click();
    await page.getByRole('alert').filter({hasText:'本轮已改变'}).waitFor();
    assert.equal(await page.getByLabel('已解锁',{exact:true}).inputValue(),'34');
  } finally {await page.close();}
});

test('书架直接换布局，跨类别保留筛选和位置，转到搜索后等用户提交', async () => {
  const page = await browser.newPage({viewport:{width:720,height:480}});
  page.setDefaultTimeout(4000);
  try {
    await page.addInitScript(() => {
      const rows = Array.from({length:36}, (_,index) => ({work_id:index+1,title:'长篇小说 '+index,category:'book',
        outcome:'open',unit:'章',position_scaled:'10',completions:[]}));
      window.lookups = 0;
      window.layouts = [];
      window.__TAURI_INTERNALS__ = {invoke:async (command,args) => {
        if (command === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
        if (command === 'list_library') return {rows,issues:[]};
        if (command === 'save_settings') {
          window.layouts.push(args.value);
          if (window.layouts.length === 1) throw Error('写入失败');
          return {...args.value,timeZone:'Asia/Shanghai'};
        }
        if (command === 'list_sources') return [{id:'bangumi',name:'Bangumi',categories:['book']}];
        if (command === 'search_page') {window.lookups++; return {cards:[],next:null,skipped:0};}
      }};
    });
    await page.goto(origin);
    const layout = page.getByRole('combobox',{name:'收藏布局'});
    const button = name => page.getByRole('button',{name,exact:true});
    const input = page.getByRole('textbox',{name:'筛选本机收藏'});
    const first = page.locator('.shelf-caption strong').first();
    await first.waitFor();
    assert.equal(await page.getByRole('button',{name:/^长篇小说 0\s*累计/}).count(),1);
    assert.ok(await first.evaluate(el => el.getBoundingClientRect().bottom <= innerHeight));
    await layout.selectOption('detail');
    await page.getByRole('alert').filter({hasText:'写入失败'}).waitFor();
    assert.equal(await layout.inputValue(),'grid5');
    await layout.selectOption('detail');
    await page.locator('.shelf-detail').waitFor();
    assert.deepEqual(await page.evaluate(() => window.layouts),[{layout:'detail'},{layout:'detail'}]);
    await page.getByRole('button',{name:/^在读/}).click();
    await input.fill('小说');
    await page.locator('main').evaluate(el => el.scrollTop = 850);
    await button('影视').click();
    await page.getByText('还没有收藏影视').waitFor();
    await button('书籍').click();
    assert.equal(await input.inputValue(),'小说');
    assert.equal(await page.locator('main').evaluate(el => el.scrollTop),850);
    assert.ok(await page.getByRole('button',{name:/^在读/,pressed:true}).isVisible());
    await input.press('Escape');
    for (const height of [480,660]) {
      await page.setViewportSize({width:720,height});
      await button('书籍').focus();
      await page.locator('main').evaluate(el => el.scrollTop = 620);
      await page.keyboard.press('Control+f');
      assert.ok(await input.evaluate(el => el.getBoundingClientRect().top >= 0));
      await input.fill('小说 23');
      assert.equal(await page.locator('.shelf-card').count(),1);
      await input.press('Escape');
      assert.equal(await page.locator('main').evaluate(el => el.scrollTop),620);
    }
    await input.fill('星际旅行');
    await button('去数据源搜索').click();
    assert.equal(await page.getByRole('textbox',{name:'作品关键词'}).inputValue(),'星际旅行');
    assert.equal(await page.evaluate(() => window.lookups),0);
    await button('搜索作品').click();
    await page.getByText('没有找到作品，可以换个关键词或手动收藏。').waitFor();
    assert.equal(await page.evaluate(() => window.lookups),1);
    await button('书籍').click();
    assert.equal(await input.inputValue(),'星际旅行');
  } finally {await page.close();}
});

for (const [width, scale] of [[1180, 1], [400, 2]]) {
  test(`窗口宽 ${width}、显示缩放 ${scale * 100}%，切布局、离线复读、关闭详情回原卡片`, async () => {
    const page = await browser.newPage({viewport:{width,height:650}, deviceScaleFactor:scale});
    try {
      await page.addInitScript(() => {
        const rows = Array.from({length:45}, (_, index) => ({work_id:index + 1,category:'book',title:`收藏 ${index + 1}`,
          outcome:'open',round_id:index + 1,mode:'fixed',active:true,unit:'章',target_scaled:'90',position_scaled:'30',
          cover_key:index + 1 === 37 ? 'cover' : null,latest_note:null}));
        Object.assign(rows[0], {title:'很长的收藏名'.repeat(30), version_hint:'Version'.repeat(40)});
        Object.assign(rows[36], {source_id:'retired',source_name:'旧版书库',round_order:2,pass_number:2,facts:[{label:'作者',value:'离线作者'}],summary:'本机保存的简介。'.repeat(200)});
        window.calls = [];
        window.__TAURI_INTERNALS__ = {invoke: async (cmd, args) => {
          window.calls.push(cmd);
          const current = localStorage.prefs ? JSON.parse(localStorage.prefs) : {layout:innerWidth > 650 ? 'grid4' : 'grid5',timeZone:'Asia/Shanghai',proxy:{mode:'system'}};
          switch(cmd) {
            case 'list_sources': return [];
            case 'list_library': return {rows,issues:[]};
            case 'get_work': return {...rows.find(row => row.work_id === args.workId),latest_note:localStorage.note ?? null};
            case 'add_note': localStorage.note=args.text; return 37;
            case 'get_round_timeline':
              if (args.workId !== 37 || args.roundId !== 37 || args.before != null) throw Error('请求的作品、轮次或游标不符');
              return {events:[{event_id:'earlier-note',kind:'note',occurred_at_ms:1709175600000,occurred_on:null,
                note_text:'仅在本轮出现的旧感想',position_scaled:null,completion_kind:null},
                ...Array.from({length:18}, (_, index) => ({event_id:`progress-${index}`,kind:'progress',occurred_at_ms:null,
                  occurred_on:'2024-02-28',note_text:null,position_scaled:String((19-index)*10),previous_scaled:String((18-index)*10),elapsed_days:2,completion_kind:index === 0 ? 'reached' : null}))],next_before:null};
            case 'read_local_cover': return Array.from(Uint8Array.fromBase64('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aTp8AAAAASUVORK5CYII='));
            case 'read_settings': return current;
            case 'save_settings': {
              if (Object.keys(args.value).length !== 1) throw Error('只应提交本次更改的设置项');
              const next = {...current, ...args.value};
              localStorage.prefs = JSON.stringify(next);
              return next;
            }
            default: throw Error(`离线测试不允许 ${cmd}`);
          }
        }};
      });
      await page.goto(origin);
      assert.equal(await page.evaluate(() => devicePixelRatio),scale);
      const trigger = page.locator('.shelf-card').filter({has:page.locator('strong',{hasText:/^收藏 37$/})});
      await trigger.waitFor();
      await checkCardLayout(page.locator('.shelf-card'));
      assert.equal(await page.evaluate(() => window.calls.includes('read_local_cover')), false);
      await trigger.scrollIntoViewIfNeeded();
      await trigger.locator('img').waitFor();
      assert.equal(await trigger.locator('progress').evaluate(bar => bar.position), 1/3);
      await trigger.click();
      const savedTop = await page.locator('main').evaluate(el => el.scrollTop);
      assert.ok(savedTop > 0);
      const dialog = page.getByRole('dialog',{name:'收藏 37'});
      await dialog.waitFor();
      assert.ok(await dialog.getByRole('button',{name:'我的记录',pressed:true}).isVisible(),'已收藏条目默认显示我的记录');
      assert.equal(await dialog.getByRole('button',{name:'本轮记录',exact:true}).count(),0);
      const history = dialog.getByRole('list',{name:'本轮记录'});
      await history.getByText('仅在本轮出现的旧感想',{exact:true}).waitFor();
      assert.equal(await history.getByText('完成阅读（用时 2 天）',{exact:true}).count(),1);
      await history.getByText('读完第 18 章',{exact:true}).waitFor();
      await history.getByRole('listitem').last().scrollIntoViewIfNeeded();
      assert.ok(await dialog.locator('.entry-reading').evaluate(element => element.scrollTop > 0 && element.scrollWidth <= element.clientWidth));
      const progress = dialog.getByRole('textbox',{name:/累计到/});
      assert.equal(await progress.inputValue(),'3');
      assert.equal(await dialog.getByRole('button',{name:'结束阅读'}).count(),0);
      assert.equal(await dialog.getByRole('button',{name:'进度设置',exact:true}).count(),0);
      await dialog.getByRole('button',{name:'记录设置'}).click();
      await page.getByRole('dialog',{name:'记录设置'}).getByRole('button',{name:'进度设置'}).click();
      await page.getByRole('dialog',{name:'进度设置'}).getByRole('button',{name:'关闭进度'}).waitFor();
      await page.keyboard.press('Escape');
      await progress.fill('2');
      assert.ok(await dialog.getByRole('button',{name:'确认进度'}).isDisabled());
      await progress.fill('3');
      await dialog.getByRole('button',{name:'增加进度'}).click();
      assert.equal(await progress.inputValue(),'4');
      await dialog.getByRole('button',{name:'减少进度'}).click();
      assert.equal(await progress.inputValue(),'3');
      await dialog.getByRole('button',{name:'写感想',exact:true}).click();
      const note = page.getByRole('dialog',{name:'写感想'}).getByRole('textbox',{name:'给《收藏 37》写感想'});
      await note.fill('现场记录');
      await page.getByRole('button',{name:'保存感想'}).click();
      await dialog.getByText('现场记录',{exact:true}).waitFor();
      await dialog.getByRole('button',{name:'作品资料',exact:true}).click();
      await dialog.getByRole('definition').filter({hasText:'离线作者'}).waitFor();
      const expand = dialog.getByRole('button',{name:'展开全文'});
      await expand.waitFor();
      const compactHeight = (await dialog.boundingBox()).height;
      await expand.click();
      assert.equal((await dialog.boundingBox()).height,compactHeight,'展开简介应保持卡片高度');
      const reading = dialog.locator('.entry-reading');
      assert.ok(await reading.evaluate(element => {
        element.scrollTop = element.scrollHeight;
        return element.scrollTop > 0;
      }),'长简介应能在资料区内滚动到底');
      await dialog.getByRole('button',{name:'收起全文'}).click();
      await expand.waitFor();
      await dialog.getByRole('button',{name:'我的记录',exact:true}).click();
      await dialog.getByText('仅在本轮出现的旧感想',{exact:true}).waitFor();
      await page.keyboard.press('Escape');
      assert.ok(await trigger.evaluate(el => el === document.activeElement));
      assert.equal(await page.locator('main').evaluate(el => el.scrollTop),savedTop);
      await trigger.getByText('现场记录',{exact:true}).waitFor();
      assert.equal(await page.evaluate(() => window.calls.filter(cmd => cmd === 'list_library').length), 1);
      const settings = page.getByRole('button',{name:'设置',exact:true});
      await settings.click();
      await settingsRow(page,'视图与书架').click();
      assert.equal(await page.getByRole('dialog').count(),0);
      assert.equal(await page.getByRole('combobox',{name:'时区'}).count(),0);
      assert.equal(await page.getByRole('radio',{name:width > 650 ? '大卡片' : '小卡片'}).count(),1);
      assert.ok(await page.getByRole('radio',{name:width > 650 ? '大卡片' : '小卡片'}).isChecked());
      const cardWidths = [];
      for (const label of ['紧凑列表','大卡片','小卡片','详细列表']) {
        await page.getByText(label,{exact:true}).click();
        assert.ok(await page.getByRole('radio',{name:label}).isChecked());
        await page.getByText('布局设置已保存').waitFor();
        if (label.endsWith('卡片')) {
          await leaveSettings(page);
          cardWidths.push((await trigger.boundingBox()).width);
          await settings.click();
          await settingsRow(page,'视图与书架').click();
        }
      }
      assert.ok(cardWidths[0] >= cardWidths[1] * 1.25, '同一窗口的大卡片应明显宽于小卡片');
      assert.ok(cardWidths[0] <= 160 && cardWidths[1] <= 112, `大小卡片宽度 ${cardWidths}`);
      await page.getByRole('button',{name:'返回设置'}).click();
      await settingsRow(page,'通用与外观').click();
      assert.equal(await page.getByRole('combobox',{name:'时区'}).inputValue(),'Asia/Shanghai');
      await page.getByLabel('时区').selectOption('Asia/Tokyo');
      await page.getByText('时区设置已保存').waitFor();
      await page.getByLabel('时区').selectOption('Asia/Shanghai');
      await page.getByRole('button',{name:'返回设置'}).click();
      await settingsRow(page,'网络与代理').click();
      const modes = page.getByRole('group',{name:'网络代理'}).getByRole('radio');
      assert.deepEqual(await modes.evaluateAll(inputs => inputs.map(input => input.labels[0].textContent)),['使用系统代理','不使用代理','自定义代理']);
      assert.ok(await modes.nth(0).isChecked());
      const apply = page.getByRole('button',{name:'保存代理设置'});
      await modes.nth(1).check();
      await apply.click();
      await page.getByText('代理设置已保存').waitFor();
      await modes.nth(2).check();
      const ip = page.getByLabel('IP 地址');
      const port = page.getByLabel('端口');
      await ip.fill('localhost');
      await port.fill('7890');
      assert.equal(await port.getAttribute('type'),'number');
      const menu = page.getByRole('menu',{name:'快捷操作'});
      for (const [key,disabled] of [['End',true],['Control+a',false]]) {
        await port.press(key);
        await port.press('Shift+F10');
        await menu.waitFor();
        for (const name of ['剪切','复制']) {
          assert.equal(await menu.getByRole('menuitem',{name,exact:true}).isDisabled(),disabled,`端口输入框 ${key} 后的${name}禁用状态`);
        }
        await page.keyboard.press('Escape');
        await menu.waitFor({state:'hidden'});
      }
      await apply.click();
      assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.prefs).proxy),{mode:'direct'});
      await ip.fill('127.0.0.1');
      await port.fill('65536');
      await apply.click();
      assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.prefs).proxy),{mode:'direct'});
      await port.fill('7890');
      await apply.click();
      assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.prefs).proxy),{mode:'custom',ip:'127.0.0.1',port:7890});
      await leaveSettings(page);
      assert.ok(await settings.evaluate(el => el === document.activeElement));
      const external = [];
      await page.route('**/*', route => {
        if (route.request().url().startsWith(origin)) return route.continue();
        external.push(route.request().url());
        return route.abort();
      });
      await page.reload();
      await page.locator('.shelf-detail').waitFor();
      const sourceCalls = () => page.evaluate(() => window.calls.filter(cmd => /source|search/.test(cmd)));
      assert.deepEqual(await sourceCalls(),[]);
      await settings.click();
      await settingsRow(page,'网络与代理').click();
      assert.ok(await modes.nth(2).isChecked());
      assert.equal(await ip.inputValue(),'127.0.0.1');
      assert.equal(await port.inputValue(),'7890');
      await leaveSettings(page);
      assert.deepEqual(await sourceCalls(),['list_sources']);
      await trigger.click();
      await page.getByText('现场记录',{exact:true}).waitFor();
      await page.getByText('资料来源：旧版书库',{exact:true}).waitFor();
      await page.waitForFunction(() => document.querySelector('dialog img')?.naturalWidth === 1);
      assert.deepEqual(await sourceCalls(),['list_sources']);
      assert.deepEqual(external,[]);
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    } finally {await page.close();}
  });
}
