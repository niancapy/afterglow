import assert from 'node:assert/strict';

async function openAndroid(page, origin) {
  await page.addInitScript(() => {
    let work;
    window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke:async (cmd, args) => {
      window.calls.push(cmd);
      switch (cmd) {
        case 'read_settings': return {layout:'grid5',timeZone:'Asia/Shanghai',proxy:{mode:'system'}};
        case 'save_settings': return new Promise((_,reject) => {
          window.rejectSave = () => reject('模拟保存失败');
        });
        case 'list_library': return {rows:work ? [work] : [],issues:[]};
        case 'export_backup': return 3;
        case 'preview_backup': {
          const conflicts = ['月亮', '海边'].map(title => {
            const local = {title:title+'A'.repeat(80),roundCount:1,eventCount:3,latestEventMs:null,lastNote:null};
            return {key:title,local,remote:{...local,eventCount:4}};
          });
          return {token:'file-1',added:1,updated:0,identical:0,conflicts};
        }
        case 'resolve_backup':
          window.resolution = args;
          return args.resolution.action === 'cancel' ? null : '导入完成，当前共 3 部作品。';
        case 'collect':
          if (!args.state.active) throw Error('应以进行中状态收藏');
          work = {work_id:1,identity:'manual-1',category:args.category,title:args.title,outcome:'open',active:true,
            mode:'off',round_id:2,position_scaled:'0',revision:'initial',completions:[]};
          return work.work_id;
        case 'get_work': return {...work};
        case 'get_round_timeline': return {events:[],next_before:null};
        case 'set_initial_goal':
          work = {...work,revision:'goal',unit:args.unit,mode:'fixed',target_scaled:String(Number(args.target)*10)};
          return;
        case 'record_progress':
          work = {...work,revision:'advanced',position_scaled:String(Number(args.position)*10)};
          return;
        case 'add_note':
          work = {...work,revision:'noted',latest_note:args.text};
          return;
        case 'list_sources': return [{id:'bangumi',name:'Bangumi',auth:'none',categories:['screen']}];
        case 'search_page': return {cards:[{title:args.keyword,category:args.category,source_id:args.sourceId,
          source_ref:'fixture-1',external_id:'1',has_cover:false}],skipped:0,next:null};
        case 'get_statistics': {
          const empty = {wanted:0,active:0,completed:0,completed_works:0,completed_rounds:0};
          return {summary:{book:empty,screen:empty,game:empty},days:{}};
        }
        default: throw Error(cmd);
      }
    }};
  });
  await page.goto(origin);
}

async function back(page, returnToSystem = false) {
  const unhandled = await page.evaluate(() => window.dispatchEvent(new Event('afterglow-back',{cancelable:true})));
  assert.equal(unhandled, returnToSystem);
}

async function checkLayout(page) {
  const overflow = await page.locator('html, main, .app-nav, dialog[open], .entry-layout, .entry-footer, .stats-scroll').evaluateAll(elements =>
    elements.filter(el => el.scrollWidth > el.clientWidth + 1).map(el => el.className || el.tagName));
  assert.deepEqual(overflow, []);
}

async function checkAndroidRoot(page) {
  await back(page, true);
  assert.equal(await page.locator('.title-bar').count(),0);
  assert.deepEqual(await page.evaluate(() => window.calls.filter(cmd => cmd.includes('sync'))), []);
}

export async function checkAndroidCollection(page, origin) {
  await openAndroid(page, origin);
  const tap = name => page.getByRole('button',{name,exact:true}).tap();
  await tap('手动收藏');
  const form = page.getByRole('form',{name:'手动收藏'});
  await form.getByLabel('标题').fill('海边的夜读');
  const keepDraft = async field => {
    const value = await field.inputValue();
    await back(page);
    await tap('继续编辑');
    assert.equal(await field.inputValue(),value);
  };
  await keepDraft(form.getByLabel('标题'));
  await form.getByLabel('状态').selectOption('active');
  await tap('保存收藏');
  const card = page.getByRole('button',{name:/海边的夜读/});
  await card.tap();
  await tap('进度模式');
  await page.getByLabel('总量').fill('12');
  await keepDraft(page.getByLabel('总量'));
  await tap('保存进度设置');
  await page.getByLabel('累计到（章）').fill('9');
  await tap('确认进度');
  const detail = page.getByRole('dialog',{name:'海边的夜读'});
  await detail.getByText('累计 9 / 12 章',{exact:true}).waitFor();
  await checkLayout(page);
  await page.setViewportSize({width:640,height:320});
  await checkLayout(page);
  const position = page.getByLabel('累计到（章）');
  await position.fill('10');
  await tap('写感想');
  const draft = page.getByRole('textbox',{name:/写感想/});
  await draft.fill('从这里接着读');
  await back(page);
  await page.getByRole('dialog',{name:'放弃未保存的感想？'}).waitFor();
  await back(page);
  assert.equal(await draft.inputValue(),'从这里接着读');
  await tap('保存感想');
  await detail.getByText('从这里接着读',{exact:true}).waitFor();
  await tap('作品资料');
  await tap('我的记录');
  assert.equal(await position.inputValue(),'10');
  await keepDraft(position);
  await back(page);
  await tap('放弃累计进度');
  await card.getByText('累计 9 / 12 章',{exact:true}).waitFor();
  await card.getByText('从这里接着读',{exact:true}).waitFor();
  await checkLayout(page);
  const findTrigger = page.getByRole('button',{name:'筛选本机收藏',exact:true});
  const findInput = page.getByRole('textbox',{name:'筛选本机收藏'});
  assert.equal(await findInput.count(),0);
  await findTrigger.tap();
  await findInput.waitFor();
  assert.ok(await findInput.evaluate(el => el === document.activeElement));
  await checkLayout(page);
  await findInput.fill('不存在的书名');
  await page.getByRole('heading',{name:'当前筛选下没有匹配的作品'}).waitFor();
  await tap('清空筛选词');
  assert.equal(await findInput.inputValue(),'');
  await findInput.fill('海边');
  await back(page);
  await findInput.waitFor({state:'hidden'});
  await card.waitFor();
  await findTrigger.tap();
  await findInput.waitFor();
  await tap('取消');
  await findInput.waitFor({state:'hidden'});
  await checkLayout(page);
  await checkAndroidRoot(page);
}

export async function checkAndroidNavigation(page, origin) {
  await page.clock.setFixedTime(new Date('2024-02-29T03:00:00Z'));
  await openAndroid(page, origin);
  const tap = name => page.getByRole('button',{name,exact:true}).tap();
  await tap('影视');
  const shelf = page.getByRole('heading',{name:'还没有收藏影视'});
  await tap('搜索');
  await page.getByLabel('作品关键词').fill('晚霞');
  await tap('手动收藏');
  const form = page.getByRole('form',{name:'手动收藏'});
  assert.equal(await form.getByLabel('标题').inputValue(),'晚霞');
  assert.equal(await form.getByLabel('类别').inputValue(),'screen');
  await back(page);
  await form.waitFor({state:'hidden'});
  await tap('搜索作品');
  await page.getByRole('button',{name:/晚霞/}).waitFor();
  await tap('查看 Bangumi 全部结果');
  await page.getByRole('button',{name:'返回全部来源'}).waitFor();
  await back(page);
  await page.getByRole('button',{name:'查看 Bangumi 全部结果'}).waitFor();
  await back(page);
  await shelf.waitFor();
  await page.setViewportSize({width:640,height:320});
  await tap('个人统计');
  await tap('2024-02-29，0 次活动');
  await checkLayout(page);
  await back(page);
  await shelf.waitFor();
  await checkAndroidRoot(page);
}

export async function checkAndroidBackup(page, origin) {
  await openAndroid(page, origin);
  const button = name => page.getByRole('button',{name,exact:true});
  await button('设置').tap();
  const row = name => page.locator('.settings-hub-groups').getByRole('button',{name});
  await row('通用与外观').waitFor();
  assert.equal(await row('云同步设置').count(),0);
  await row('通用与外观').tap();
  await page.getByRole('group',{name:'外观主题'}).waitFor();
  await button('设置').tap();
  await row('网络与代理').tap();
  await page.getByLabel('不使用代理').check();
  await button('保存代理设置').tap();
  await back(page);
  for (const name of ['收藏','搜索','个人统计','设置','返回设置']) assert.ok(await button(name).isDisabled());
  await page.evaluate(() => window.rejectSave());
  await page.getByRole('alert').filter({hasText:'模拟保存失败'}).waitFor();
  assert.ok(await page.getByLabel('不使用代理').isChecked());
  await button('返回设置').tap();
  await row('导入导出').tap();
  assert.equal(await page.getByLabel('备份文件夹路径').count(),0);
  await button('导出备份').tap();
  await page.getByText('已导出 3 部作品。').waitFor();
  await button('导入备份').tap();
  await page.getByRole('dialog',{name:'确认导入'}).waitFor();
  await checkLayout(page);
  assert.ok(await button('确认合并').isDisabled());
  await back(page);
  await page.getByRole('dialog').waitFor({state:'hidden'});
  assert.deepEqual(await page.evaluate(() => window.resolution),{token:'file-1',resolution:{action:'cancel'}});
  await button('导入备份').tap();
  await button('全部采用备份').tap();
  assert.equal(await page.getByRole('dialog').getByRole('radio',{checked:true}).count(),2);
  assert.equal(await page.evaluate(() => window.resolution.resolution.action),'cancel');
  await page.getByRole('radio',{name:/保留本地.*海边/}).check();
  const reads = await page.evaluate(() => window.calls.filter(name => name === 'list_library').length);
  await button('确认合并').tap();
  await page.getByText('导入完成，当前共 3 部作品。').waitFor();
  assert.deepEqual(await page.evaluate(() => window.resolution),{
    token:'file-1',resolution:{action:'select',choices:{月亮:'remote',海边:'local'}},
  });
  assert.equal(await page.evaluate(() => window.calls.filter(name => name === 'list_library').length),reads+1);
  await page.locator('.app-nav button:enabled').first().waitFor();
  await back(page);
  await row('导入导出').waitFor();
  await back(page);
  await button('手动收藏').waitFor();
  await checkAndroidRoot(page);
}
