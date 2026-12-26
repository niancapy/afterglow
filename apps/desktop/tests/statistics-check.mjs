import assert from 'node:assert/strict';

export async function checkStatistics(page, origin) {
  await page.clock.setFixedTime(new Date('2024-02-29T03:00:00Z'));
  await page.addInitScript(() => {
    const work = {work_id:18, title:'跨年感想', category:'screen', outcome:'wanted', position_scaled:'0', latest_note:'本地感想'};
    const summary = {wanted:0, active:0, completed:0, completed_rounds:0, completed_works:0};
    window.__TAURI_INTERNALS__ = {invoke: async (cmd, args) => {
      if (cmd === 'read_settings') return {layout:'grid5', timeZone:'Asia/Shanghai'};
      if (cmd === 'list_library') return {rows:[work],issues:[]};
      if (cmd === 'get_work' && args.workId === 18) return work;
      if (cmd === 'get_statistics' && args.timeZone === 'Asia/Shanghai') return {
        summary: {book:summary, screen:{...summary,wanted:1}, game:summary},
        days: args.year === 2024 && args.category !== 'book' ? {'2024-02-29':[{work_id:18,title:work.title,action:'感想',note:'本地感想'}]} : {},
      };
      throw Error(cmd);
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'个人统计',exact:true}).click();
  await page.getByText('全年 1 次活动',{exact:true}).waitFor();
  assert.ok(await page.getByRole('group',{name:'收藏概览'}).getByText('玩过',{exact:true}).isVisible());
  assert.equal(await page.locator('.stats-cell').count(), 366);
  await page.getByRole('button',{name:'2024-02-28，0 次活动'}).click();
  await page.keyboard.press('ArrowDown');
  const leap = page.getByRole('button',{name:'2024-02-29，1 次活动'});
  assert.ok(await leap.evaluate(el => el === document.activeElement && el.getAttribute('aria-pressed') === 'true'));
  await page.keyboard.press('Tab');
  const trigger = page.getByRole('button',{name:'跨年感想',exact:true});
  assert.ok(await trigger.evaluate(el => el === document.activeElement));
  await page.keyboard.press('Enter');
  await page.getByRole('dialog',{name:'跨年感想'}).getByRole('button',{name:'开始观看',exact:true}).waitFor();
  await page.keyboard.press('Escape');
  assert.ok(await trigger.evaluate(el => el === document.activeElement));
  assert.equal(await leap.getAttribute('aria-pressed'),'true');
  // 统计页当日活动作品标题右键菜单（仅传 work_id，无进度项，记录设置前带分割线）
  await trigger.click({button:'right'});
  const menu = page.getByRole('menu',{name:'快捷操作'});
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['我的记录','作品资料','写感想','记录设置']);
  assert.equal(await menu.locator('.app-menu-separator').count(), 1);
  await menu.getByRole('menuitem',{name:'我的记录',exact:true}).click();
  const detail = page.getByRole('dialog',{name:'跨年感想'});
  await detail.getByRole('button',{name:'我的记录',pressed:true}).waitFor();
  // 详情区右键菜单支持切换视图，首次 Esc 仅收起菜单保留弹窗
  await detail.locator('.entry-identity').click({button:'right'});
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['作品资料','写感想','记录设置']);
  assert.equal(await menu.locator('.app-menu-separator').count(), 1);
  await page.keyboard.press('Escape');
  await menu.waitFor({state:'hidden'});
  assert.ok(await detail.isVisible());
  await detail.locator('.entry-identity').click({button:'right'});
  await menu.getByRole('menuitem',{name:'作品资料',exact:true}).click();
  await detail.getByRole('button',{name:'作品资料',pressed:true}).waitFor();
  await detail.locator('.entry-identity').click({button:'right'});
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(), ['我的记录','写感想','记录设置']);
  await page.keyboard.press('Escape');
  await menu.waitFor({state:'hidden'});
  await page.keyboard.press('Escape');
  assert.ok(await trigger.evaluate(el => el === document.activeElement));
  await page.getByRole('combobox',{name:'统计类别'}).selectOption('book');
  await page.getByText('全年 0 次活动',{exact:true}).waitFor();
  await page.getByText('这一天没有活动。',{exact:true}).waitFor();
  await page.getByRole('button',{name:'下一年'}).click();
  await page.getByRole('button',{name:'2025-01-01，0 次活动'}).waitFor();
  assert.equal(await page.locator('.stats-cell').count(),365);
  await page.setViewportSize({width:420,height:820});
  await page.getByRole('button',{name:'上一年'}).click();
  await page.getByRole('button',{name:'2024-02-29，0 次活动'}).focus();
  await page.keyboard.press('End');
  const lastDay = page.getByRole('button',{name:'2024-12-31，0 次活动'});
  const selectedBounds = await lastDay.evaluate(cell => {
    const viewport = cell.closest('.stats-scroll').getBoundingClientRect();
    const day = cell.getBoundingClientRect();
    return {pressed:cell.getAttribute('aria-pressed'), left:day.left-viewport.left, right:viewport.right-day.right};
  });
  assert.equal(selectedBounds.pressed,'true');
  assert.ok(selectedBounds.left >= 0 && selectedBounds.right >= -1, JSON.stringify(selectedBounds));
}
