import assert from 'node:assert/strict';

export async function checkCardLayout(cards) {
  const boxes = await cards.evaluateAll(elements => elements.map(element => {
    const card = element.getBoundingClientRect();
    const cover = element.querySelector('.work-cover').getBoundingClientRect();
    return {height:card.height, width:card.width, coverOffset:cover.top - card.top, coverHeight:cover.height};
  }));
  assert.ok(boxes.length > 1);
  for (const box of boxes) {
    assert.ok(Math.abs(box.height - boxes[0].height) <= 1, '不同文字长度的卡片应等高');
    assert.ok(Math.abs(box.width - boxes[0].width) <= 1, '不同文字长度的卡片应等宽');
    assert.equal(box.coverOffset, 0, '封面应贴齐卡片顶部');
    assert.ok(Math.abs(box.coverHeight - box.width * 1.5) <= 1, '封面应保持 2:3');
  }
}

export async function checkSavedSearch(page, origin) {
  await page.addInitScript(() => {
    const row = {work_id:42, category:'book', source_id:'bangumi', external_id:'1', title:'本机书名', outcome:'wanted', cover_key:'cover', latest_note:'我的感想'};
    const sources = [{id:'bangumi',name:'Bangumi',categories:['book','screen','game']},{id:'douban',name:'豆瓣',categories:['book','screen']},{id:'weread',name:'微信读书',categories:['book']}];
    const card = (source,id) => ({category:'book', source_id:source, source_name:sources.find(item => item.id === source).name, external_id:id, title:'同名作品', source_ref:`${source}:book:${id}`, has_cover:true, summary:'', version_hint:'出版社线索'});
    const serial = {...card('weread','1'), title:'连载样本', has_cover:false, version_hint:'作者线索'};
    let firstWeRead = true;
    window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke: async (command, args) => {
      window.calls.push([command,args]);
      switch (command) {
        case 'list_library': return new Promise(resolve => {window.finishLibrary = () => resolve({rows:[row,
          {...row, work_id:43, external_id:'2', cover_key:null, outcome:'open', active:true, unit:'页', mode:'fixed', target_scaled:'100'}],issues:[]});});
        case 'read_settings': return {layout:'grid5', timeZone:'Asia/Shanghai'};
        case 'list_sources': return sources;
        case 'search_page':
          if (args.category !== 'book') return {cards:[],next:null,skipped:0};
          if (args.sourceId === 'weread') {
            if (firstWeRead) {firstWeRead = false; throw Error('微信读书暂不可用');}
            return {cards:[serial],next:null,skipped:0};
          }
          return {cards:(args.sourceId === 'bangumi' ? ['1','2','3'] : ['1']).map(id => card(args.sourceId,id)), next:null, skipped:0};
        case 'get_work': return args.workId === 42 ? row : Promise.reject('作品不存在');
        case 'get_source_detail': return args.sourceRef === serial.source_ref ? {...serial,facts:[{label:'作者',value:'样本作者'},{label:'连载状态',value:'连载中'},{label:'当前目录',value:'56'},{label:'字数',value:'123456'}]} : {...card('douban','1'), summary:'联网详情'};
        case 'read_source_cover': case 'read_local_cover': return [];
        default: throw Error(command);
      }
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'搜索',exact:true}).click();
  await page.getByRole('button',{name:'数据源设置'}).click();
  const settings = page.getByRole('dialog',{name:'搜索数据源'});
  assert.ok(await settings.getByRole('group',{name:'书籍'}).getByRole('checkbox',{name:'微信读书'}).isChecked());
  assert.equal(await settings.getByRole('checkbox',{name:'微信读书'}).count(),1);
  await page.keyboard.press('Escape');
  await page.getByRole('textbox',{name:'作品关键词'}).fill('同名作品');
  await page.getByRole('button',{name:'搜索作品'}).click();
  const results = page.getByRole('button',{name:/同名作品/});
  await results.first().waitFor();
  const weread = page.getByRole('region',{name:'微信读书 搜索结果'});
  await weread.getByRole('alert').filter({hasText:'微信读书暂不可用'}).waitFor();
  assert.ok(await results.first().isDisabled());
  await page.evaluate(() => window.finishLibrary());
  const joined = results.filter({hasText:'已收藏'});
  await joined.first().waitFor();
  assert.equal(await joined.count(),2);
  const menu = page.getByRole('menu',{name:'快捷操作'});
  await joined.last().click({button:'right'});
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['我的记录','作品资料','记录进度','写感想','记录设置','查看此来源']);
  assert.equal(await menu.getByRole('separator').count(),2);
  await page.keyboard.press('Escape');
  await joined.first().click();
  await page.getByRole('dialog',{name:'本机书名'}).getByText('我的感想').waitFor();
  await page.getByRole('dialog').getByText('资料来源：Bangumi',{exact:true}).waitFor();
  await page.keyboard.press('Escape');
  const douban = page.getByRole('region',{name:'豆瓣 搜索结果'});
  const otherEdition = douban.getByRole('button',{name:/同名作品/});
  assert.equal(await otherEdition.getByText('已收藏').count(),0);
  await otherEdition.click({button:'right',timeout:2500});
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['查看资料并收藏','查看此来源']);
  assert.equal(await menu.getByRole('separator').count(),1);
  await menu.getByRole('menuitem',{name:'查看此来源'}).click();
  await page.getByRole('button',{name:'返回全部来源'}).waitFor();
  await otherEdition.click({button:'right'});
  await menu.waitFor();
  assert.deepEqual(await menu.getByRole('menuitem').allTextContents(),['查看资料并收藏']);
  await menu.getByRole('menuitem',{name:'查看资料并收藏'}).click();
  await page.getByRole('dialog').getByText('联网详情').waitFor();
  await page.getByRole('dialog').getByText('资料来源：豆瓣',{exact:true}).waitFor();
  const calls = await page.evaluate(() => window.calls);
  assert.deepEqual(calls.filter(([cmd]) => cmd === 'get_work').map(([,args]) => args.workId),[42]);
  assert.deepEqual(calls.filter(([cmd]) => cmd === 'get_source_detail').map(([,args]) => args.sourceRef),['douban:book:1']);
  assert.deepEqual([...new Set(calls.filter(([cmd]) => cmd === 'read_source_cover').map(([,args]) => args.sourceRef))].sort(),['bangumi:book:3','douban:book:1']);
  assert.deepEqual([...new Set(calls.filter(([cmd]) => cmd === 'read_local_cover').map(([,args]) => args.workId))],[42]);
  await page.keyboard.press('Escape');
  await page.getByRole('button',{name:'返回全部来源'}).click();
  await weread.getByRole('button',{name:'重试 微信读书'}).click();
  await weread.getByRole('button',{name:/连载样本/}).click();
  const detail = page.getByRole('dialog');
  await detail.getByText('资料来源：微信读书',{exact:true}).waitFor();
  const facts = detail.locator('dl');
  await facts.waitFor();
  assert.deepEqual(await facts.locator('dt').allTextContents(),['作者','连载状态','当前目录','字数']);
  assert.deepEqual(await facts.locator('dd').allTextContents(),['样本作者','连载中','56','123456']);
  await page.keyboard.press('Escape');
  for (const category of ['screen','game']) {
    await page.getByLabel('搜索类别').selectOption(category);
    await page.getByRole('button',{name:'搜索作品'}).click();
    await page.getByRole('region',{name:'Bangumi 搜索结果'}).getByText('没有找到作品', {exact:false}).waitFor();
    const queried = await page.evaluate(category => window.calls.filter(([command,args]) => command === 'search_page' && args.category === category).map(([,args]) => args.sourceId).sort(), category);
    assert.deepEqual(queried, category === 'screen' ? ['bangumi','douban'] : ['bangumi']);
  }
}

export async function checkImdbSearch(page, origin) {
  await page.addInitScript(() => {
    const sources = [{id:'bangumi',name:'Bangumi',categories:['book','screen','game']},{id:'douban',name:'豆瓣',categories:['book','screen']},
      {id:'weread',name:'微信读书',categories:['book']},{id:'imdb',name:'IMDb',categories:['screen']}];
    const film = {category:'screen',source_id:'imdb',source_name:'IMDb',external_id:'tt0133093',source_ref:'imdb:screen:tt0133093',title:'The Matrix',has_cover:false};
    const facts = [{label:'类型',value:'电影'},{label:'年份',value:'1999'},{label:'主演',value:'Keanu Reeves'},{label:'IMDb ID',value:'tt0133093'}];
    const screenPending = new Promise(resolve => {window.releaseScreen = resolve;});
    let failImdb = true;
    window.queries = [];
    window.__TAURI_INTERNALS__ = {invoke:async (command,args) => {
      switch (command) {
        case 'read_settings': return {layout:'grid5',timeZone:'UTC'};
        case 'list_library': return {rows:[],issues:[]};
        case 'list_sources': return sources;
        case 'search_page': {
          window.queries.push(args);
          if (args.category !== 'screen') return {cards:[],next:null,skipped:0};
          await screenPending;
          if (args.sourceId === 'imdb' && failImdb) {failImdb = false; throw Error('IMDb 暂不可用');}
          const source = sources.find(item => item.id === args.sourceId);
          const card = source.id === 'imdb' ? film : {category:'screen',source_id:source.id,source_name:source.name,external_id:'1',source_ref:`${source.id}:screen:1`,title:'黑客帝国',has_cover:false};
          return {cards:[card],next:null,skipped:0};
        }
        case 'get_source_detail': if (args.sourceRef === film.source_ref) return {...film,facts};
      }
      throw Error(command);
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'搜索',exact:true}).click();
  await page.getByRole('button',{name:'数据源设置'}).click();
  const settings = page.getByRole('dialog',{name:'搜索数据源'});
  assert.ok(await settings.getByRole('group',{name:'影视'}).getByRole('checkbox',{name:'IMDb',exact:true}).isChecked());
  assert.equal(await settings.getByRole('checkbox',{name:'IMDb',exact:true}).count(),1);
  await page.keyboard.press('Escape');
  await page.getByLabel('作品关键词').fill('Matrix');
  const search = page.getByRole('button',{name:'搜索作品'});
  const queried = category => page.evaluate(category => window.queries.filter(query => query.category === category).map(query => query.sourceId).sort(),category);
  for (const [category,expected] of [['book',['bangumi','douban','weread']],['game',['bangumi']]]) {
    await page.getByLabel('搜索类别').selectOption(category);
    await search.click();
    await page.getByRole('region',{name:'Bangumi 搜索结果'}).getByText('没有找到作品',{exact:false}).waitFor();
    assert.deepEqual(await queried(category),expected);
  }
  await page.getByLabel('搜索类别').selectOption('screen');
  await search.click();
  await page.waitForFunction(() => window.queries.filter(query => query.category === 'screen').length >= 3,undefined,{timeout:2500});
  assert.deepEqual(await queried('screen'),['bangumi','douban','imdb']);
  await page.evaluate(() => window.releaseScreen());
  const imdb = page.getByRole('region',{name:'IMDb 搜索结果'});
  await imdb.getByRole('alert').filter({hasText:'IMDb 暂不可用'}).waitFor();
  for (const name of ['Bangumi 搜索结果','豆瓣 搜索结果']) {
    assert.ok(await page.getByRole('region',{name}).getByRole('button',{name:/黑客帝国/}).isEnabled());
  }
  await imdb.getByRole('button',{name:'重试 IMDb'}).click();
  await imdb.getByRole('button',{name:/The Matrix/}).click();
  assert.deepEqual(await queried('screen'),['bangumi','douban','imdb','imdb']);
  const detail = page.getByRole('dialog',{name:'The Matrix'});
  await detail.getByText('资料来源：IMDb',{exact:true}).waitFor();
  await detail.locator('dd').getByText('tt0133093',{exact:true}).waitFor();
  assert.deepEqual(await detail.locator('dt').allTextContents(),['类型','年份','主演','IMDb ID']);
  assert.deepEqual(await detail.locator('dd').allTextContents(),['电影','1999','Keanu Reeves','tt0133093']);
}

export async function checkWeReadRefresh(page, origin) {
  await page.addInitScript(() => {
    const card = {category:'book',source_id:'weread',source_name:'微信读书',external_id:'1',source_ref:'weread:book:1',title:'连载样本',has_cover:false};
    const row = {...card,work_id:42,outcome:'wanted',cover_key:null,latest_note:'旧感想',facts:[{label:'当前目录',value:'56'}]};
    let first = true;
    window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke:async (command,args) => {
      window.calls.push([command,args]);
      switch (command) {
        case 'list_sources': return [{id:'weread',name:'微信读书',categories:['book']}];
        case 'read_settings': return {layout:'grid5',timeZone:'UTC'};
        case 'list_library': return {rows:[row],issues:[]};
        case 'search_page': return {cards:[card],next:null,skipped:0};
        case 'get_work': return row;
        case 'refresh_weread':
          if (first) {first = false; throw Error('来源超时');}
          row.facts[0].value = '57';
          return;
        default: throw Error(command);
      }
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'搜索',exact:true}).click();
  await page.getByLabel('作品关键词').fill('样本');
  await page.getByRole('button',{name:'搜索作品'}).click();
  const card = page.getByRole('button',{name:/连载样本.*已收藏/});
  const refresh = page.getByRole('button',{name:/刷新资料/});
  const checkLocal = async count => {
    await card.click();
    const dialog = page.getByRole('dialog');
    await dialog.getByText('旧感想').waitFor();
    await dialog.getByRole('button',{name:'作品资料'}).click();
    await dialog.locator('dd').getByText(count,{exact:true}).waitFor();
    await page.keyboard.press('Escape');
  };
  await checkLocal('56');
  await refresh.click({timeout:2500});
  await page.getByRole('alert').filter({hasText:'来源超时'}).waitFor();
  await checkLocal('56');
  await refresh.click();
  await page.getByRole('status').filter({hasText:'资料已刷新'}).waitFor();
  await checkLocal('57');
  const calls = await page.evaluate(() => window.calls);
  assert.equal(calls.filter(([name]) => name === 'list_library').length,2);
  assert.equal(calls.filter(([name]) => name === 'get_source_detail').length,0);
  assert.deepEqual(calls.filter(([name]) => name === 'refresh_weread').map(([,args]) => args), Array(2).fill({sourceRef:'weread:book:1',workId:42}));
}

export async function checkQidianSearchAndRefresh(page, origin) {
  await page.addInitScript(() => {
    const sources = [
      {id:'bangumi',name:'Bangumi',categories:['book','screen','game']},
      {id:'douban',name:'豆瓣',categories:['book','screen']},
      {id:'weread',name:'微信读书',categories:['book']},
      {id:'qidian',name:'起点中文网',categories:['book']},
      {id:'imdb',name:'IMDb',categories:['screen']},
      {id:'steam',name:'Steam',categories:['game'],discover:true},
      {id:'igdb',name:'IGDB',categories:['game'],discover:true},
    ];
    const savedCard = {category:'book',source_id:'qidian',source_name:'起点中文网',external_id:'1035420986',source_ref:'qidian:book:1035420986',title:'玄鉴仙族',version_hint:'季越人 · 连载中',has_cover:false};
    const freshCard = {category:'book',source_id:'qidian',source_name:'起点中文网',external_id:'1010868264',source_ref:'qidian:book:1010868264',title:'诡秘之主',version_hint:'爱潜水的乌贼 · 已完结',has_cover:false};
    const row = {...savedCard,work_id:88,outcome:'wanted',cover_key:null,latest_note:'追更中',facts:[{label:'作者',value:'季越人'},{label:'当前目录',value:'1727'}]};
    let failQidian = true;
    window.calls = [];
    window.__TAURI_INTERNALS__ = {invoke:async (command,args) => {
      window.calls.push([command,args]);
      switch (command) {
        case 'list_sources': return sources;
        case 'read_settings': return {layout:'grid5',timeZone:'Asia/Shanghai'};
        case 'list_library': return {rows:[row],issues:[]};
        case 'search_page':
          if (args.category !== 'book') return {cards:[],next:null,skipped:0};
          if (args.sourceId === 'qidian') {
            if (failQidian) {failQidian = false; throw Error('起点中文网暂不可用');}
            return {cards:[savedCard,freshCard],next:null,skipped:0};
          }
          return {cards:[],next:null,skipped:0};
        case 'get_work': return row;
        case 'get_source_detail':
          if (args.sourceRef === freshCard.source_ref) {
            return {...freshCard,facts:[{label:'作者',value:'爱潜水的乌贼'},{label:'分类',value:'玄幻 · 异世大陆'},{label:'连载状态',value:'已完结'},{label:'目录条目数',value:'1418'}]};
          }
          throw Error(args.sourceRef);
        case 'refresh_qidian':
          row.facts[1].value = '1728';
          return;
        default: throw Error(command);
      }
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'搜索',exact:true}).click();
  await page.getByRole('button',{name:'数据源设置'}).click();
  const settings = page.getByRole('dialog',{name:'搜索数据源'});
  assert.ok(await settings.getByRole('group',{name:'书籍'}).getByRole('checkbox',{name:'起点中文网',exact:true}).isChecked());
  assert.equal(await settings.getByRole('checkbox',{name:'起点中文网',exact:true}).count(),1);
  await page.keyboard.press('Escape');
  await page.getByLabel('作品关键词').fill('玄鉴仙族');
  for (const [category,expected] of [['screen',['bangumi','douban','imdb']],['game',['bangumi','igdb','steam']]]) {
    await page.getByLabel('搜索类别').selectOption(category);
    await page.getByRole('button',{name:'搜索作品'}).click();
    await page.getByRole('region',{name:'Bangumi 搜索结果'}).getByText('没有找到作品',{exact:false}).waitFor();
    const queried = await page.evaluate(cat => window.calls.filter(([cmd,args]) => cmd === 'search_page' && args.category === cat).map(([,args]) => args.sourceId).sort(), category);
    assert.deepEqual(queried, expected);
  }
  await page.getByLabel('搜索类别').selectOption('book');
  await page.getByRole('button',{name:'搜索作品'}).click();
  const qidian = page.getByRole('region',{name:'起点中文网 搜索结果'});
  await qidian.getByRole('alert').filter({hasText:'起点中文网暂不可用'}).waitFor();
  await qidian.getByRole('button',{name:'重试 起点中文网'}).click();
  await qidian.getByRole('button',{name:/诡秘之主/}).click();
  const candidate = page.getByRole('dialog',{name:'诡秘之主'});
  await candidate.getByText('资料来源：起点中文网',{exact:true}).waitFor();
  assert.deepEqual(await candidate.locator('dt').allTextContents(),['作者','分类','连载状态','目录条目数']);
  assert.deepEqual(await candidate.locator('dd').allTextContents(),['爱潜水的乌贼','玄幻 · 异世大陆','已完结','1418']);
  await page.keyboard.press('Escape');
  await qidian.getByRole('button',{name:'刷新资料：玄鉴仙族'}).click();
  await qidian.getByRole('status').filter({hasText:'资料已刷新'}).waitFor();
  await qidian.getByRole('button',{name:/玄鉴仙族.*已收藏/}).click();
  const saved = page.getByRole('dialog',{name:'玄鉴仙族'});
  await saved.getByText('追更中').waitFor();
  await saved.getByRole('button',{name:'作品资料'}).click();
  await saved.locator('dd').getByText('1728',{exact:true}).waitFor();
  const refreshCalls = await page.evaluate(() => window.calls.filter(([cmd]) => cmd === 'refresh_qidian').map(([,args]) => args));
  assert.deepEqual(refreshCalls,[{sourceRef:'qidian:book:1035420986',workId:88}]);
}

export async function checkCollectCandidate(page, origin, category, collection, labels, chosen, status) {
  await page.addInitScript(category => {
    const card = {category, external_id:'31', source_id:'bangumi', source_name:'Bangumi', source_ref:`bangumi:${category}:31`, title:'待加入条目', version_hint:'测试版本',
      has_cover:false, summary:'简介开头。' + '一段足以换行的作品简介。'.repeat(80) + '简介结尾。', facts:[{label:'别名',value:'资料字段样本'}]};
    let row;
    window.collections = [];
    window.__TAURI_INTERNALS__ = {invoke:async (command, args) => {
      switch (command) {
        case 'list_sources': return [{id:'bangumi',name:'Bangumi',categories:['book','screen','game']}];
        case 'read_settings': return {layout:'grid5', timeZone:'Asia/Shanghai'};
        case 'list_library': return {rows:row ? [row] : [],issues:[]};
        case 'search_page': return {cards:[{...card,summary:'',facts:[]}],next:null,skipped:0};
        case 'get_source_detail': return card;
        case 'collect_source':
          window.collections.push(args);
          if (window.collections.length === 1) {
            return new Promise((_, reject) => {window.failCollection = () => reject('合成收藏失败');});
          }
          row = {...card,work_id:71,source_id:'bangumi',cover_key:null,outcome:args.status === 'active' ? 'open' : args.status,
            round_id:args.status === 'wanted' ? null : 8,round_order:args.status === 'wanted' ? null : 1,pass_number:1,
            active:args.status === 'active',mode:'off',unit:null,position_scaled:'0',target_scaled:null,latest_note:null,latest_note_at_ms:null};
          return row.work_id;
        case 'get_work': if (row?.work_id === args.workId) return row;
          break;
        case 'get_round_timeline': return {events:[],next_before:null};
      }
      throw Error(command);
    }};
  }, category);
  await page.goto(origin);
  await page.getByRole('button',{name:'搜索',exact:true}).click();
  await page.getByRole('combobox',{name:'搜索类别'}).selectOption(category);
  await page.getByRole('textbox',{name:'作品关键词'}).fill('待加入条目');
  await page.getByRole('button',{name:'搜索作品'}).click();
  const result = page.getByRole('button',{name:/待加入条目/});
  await result.click();
  const dialog = page.getByRole('dialog',{name:'待加入条目'});
  await dialog.waitFor();
  assert.equal(await dialog.getByText('作品资料',{exact:true}).count(),1,'未收藏条目应直接呈现作品资料');
  for (const name of ['我的记录','记进度','写感想','本轮记录']) assert.equal(await dialog.getByText(name,{exact:true}).count(),0);
  await dialog.getByText('资料字段样本',{exact:true}).waitFor();
  assert.equal(await dialog.getByRole('heading',{name:`加入${collection}`,exact:true}).count(),1);
  const summary = dialog.getByText(/^简介开头。/);
  const compact = await summary.boundingBox();
  await dialog.getByRole('button',{name:'展开全文'}).click();
  for (const viewport of [{width:800,height:600},{width:720,height:480}]) {
    await page.setViewportSize(viewport);
    const bounds = await dialog.boundingBox();
    assert.ok(bounds.x >= 0 && bounds.y >= 0 && bounds.x + bounds.width <= viewport.width && bounds.y + bounds.height <= viewport.height);
    for (const name of ['关闭',...labels]) {
      assert.ok(await dialog.getByRole('button',{name,exact:true}).evaluate(button => {
        const rect = button.getBoundingClientRect();
        return [rect.top + 2,rect.bottom - 2].every(y => button.contains(document.elementFromPoint(rect.x + rect.width / 2,y)));
      }),`${name} 在 ${viewport.width} × ${viewport.height} 应完整可点击`);
    }
  }
  assert.match(await summary.innerText(),/简介结尾。/);
  assert.ok((await summary.boundingBox()).height > compact.height,'展开后应显示更多简介');
  await dialog.getByRole('button',{name:/收起/}).click();
  assert.equal((await summary.boundingBox()).height,compact.height);
  await page.mouse.move(0,0);
  await dialog.getByRole('group',{name:`加入${collection}`,exact:true}).evaluate(async group => {
    await Promise.all(group.getAnimations({subtree:true}).map(animation => animation.finished));
  });
  const appearances = [];
  for (const name of labels) {
    const button = dialog.getByRole('button',{name,exact:true});
    assert.ok(await button.isVisible());
    assert.ok(await button.isEnabled());
    appearances.push(await button.evaluate(element => {
      const style = getComputedStyle(element);
      return [style.color,style.backgroundColor,style.borderColor,style.fontWeight];
    }));
  }
  assert.deepEqual(appearances[1],appearances[0],'三态加入按钮应平级');
  assert.deepEqual(appearances[2],appearances[0],'三态加入按钮应平级');
  const join = dialog.getByRole('button',{name:chosen,exact:true});
  await join.click();
  await dialog.getByText('正在保存到本机…').waitFor();
  for (const name of labels) assert.ok(await dialog.getByRole('button',{name,exact:true}).isDisabled());
  await dialog.locator('.entry-identity').click({button:'right'});
  await dialog.getByRole('menu').waitFor();
  assert.deepEqual(await dialog.getByRole('menuitem').allTextContents(),['关闭']);
  await page.keyboard.press('Escape');
  await dialog.getByRole('menu').waitFor({state:'hidden'});
  await dialog.getByRole('button',{name:'关闭',exact:true}).click();
  await page.keyboard.press('Escape');
  assert.ok(await dialog.isVisible(), '保存时关闭和 Esc 应保留候选详情');
  await page.evaluate(() => window.failCollection());
  await dialog.getByRole('alert').filter({hasText:'合成收藏失败'}).waitFor();
  assert.ok(await dialog.getByText('资料字段样本',{exact:true}).isVisible());
  await dialog.locator('.entry-identity').click({button:'right'});
  await dialog.getByRole('menu').waitFor();
  assert.deepEqual(await dialog.getByRole('menuitem').allTextContents(),labels);
  await dialog.getByRole('menuitem',{name:chosen,exact:true}).click();
  await dialog.getByRole('button',{name:'我的记录',pressed:true}).waitFor();
  await dialog.getByRole('status').filter({hasText:`已加入${collection} · ${chosen}`}).waitFor();
  const expected = {sourceRef:`bangumi:${category}:31`,status};
  assert.deepEqual(await page.evaluate(() => window.collections),[expected,expected]);
  await page.keyboard.press('Escape');
  await result.getByText('已收藏',{exact:true}).waitFor();
  assert.ok(await result.evaluate(element => element === document.activeElement));
  await result.press('Shift+F10');
  await page.getByRole('menu').waitFor();
  assert.deepEqual(await page.getByRole('menuitem').allTextContents(),status === 'active'
    ? ['我的记录','作品资料','进度设置','写感想','记录设置','查看此来源']
    : ['我的记录','作品资料','写感想','记录设置','查看此来源']);
  await page.getByRole('menuitem',{name:'作品资料',exact:true}).click();
  await dialog.getByRole('button',{name:'作品资料',pressed:true}).waitFor();
  await dialog.getByText('资料字段样本',{exact:true}).waitFor();
  await page.keyboard.press('Escape');
  await page.getByRole('button',{name:'手动收藏'}).click();
  const form = page.getByRole('form',{name:'手动收藏'});
  await form.getByLabel('类别').selectOption('book');
  await form.getByLabel('类别').selectOption(category);
  assert.deepEqual(await form.getByLabel('状态').getByRole('option').allTextContents(),labels);
}

export async function checkSearch(page, origin) {
  await page.addInitScript(() => {
    window.offsets = [];
    window.doubanOffsets = [];
    const card = id => ({category:'screen', source_id:'bangumi', source_name:'Bangumi', external_id:String(id), title:`候选 ${id}`, source_ref:`bangumi:screen:${id}`, has_cover:false, summary:'', version_hint:'第一季'});
    window.__TAURI_INTERNALS__ = { invoke: async (command, args) => {
      if (command === 'list_library') return {rows:[],issues:[]};
      if (command === 'read_settings') return {layout:'grid5',timeZone:'Asia/Shanghai'};
      if (command === 'list_sources') return [{id:'bangumi',name:'Bangumi',categories:['screen']},{id:'douban',name:'豆瓣',categories:['screen']}];
      if (command === 'get_source_detail') throw Error('详情暂不可用');
      if (command !== 'search_page') throw Error(command);
      if (args.sourceId === 'douban') {
        if (args.keyword === '只搜 Bangumi') window.otherScopedRequest = true;
        if (args.keyword === 'B') window.doubanOffsets.push(args.offset);
        if (!args.offset) return {cards:[{...card(1),source_id:'douban',source_name:'豆瓣',source_ref:'douban:screen:1',title:'豆瓣第一季'}], next:20, skipped:0};
        if (window.doubanOffsets.length === 2) return new Promise((_,reject) => {window.denySecondPage = () => reject('豆瓣暂不可用（HTTP 403）');});
        if (window.doubanOffsets.length === 3) throw Error('豆瓣请求过于频繁，请等待 60 秒后重试（HTTP 429）');
        return {cards:[{...card(2),source_id:'douban',source_name:'豆瓣',source_ref:'douban:screen:2',title:'豆瓣第二季'}],next:null,skipped:0};
      }
      if (args.keyword === 'A') return new Promise(resolve => {window.finishA = () => resolve({cards:[card(100)], next:null, skipped:0});});
      window.offsets.push(args.offset);
      if (args.offset === 0) return {cards:[{...card(1),title:'候选 1 ' + '长标题'.repeat(35),version_hint:'版本信息'.repeat(40)}, ...[2,3,4,5,6,8,9,10,11,12,13].map(card)], next:20, skipped:1};
      if (window.offsets.length === 2) throw Error('合成超时');
      if (args.offset === 20) return {cards:[card(6),card(7),card(7)],next:40,skipped:0};
      return {cards:[card(14)],next:null,skipped:0};
    }};
  });
  await page.goto(origin);
  await page.getByRole('button',{name:'影视',exact:true}).click();
  await page.getByRole('button',{name:'搜索并加入'}).click();
  assert.equal(await page.getByRole('combobox',{name:'搜索类别'}).inputValue(),'screen');
  const keyword = page.getByRole('textbox',{name:'作品关键词'});
  const search = page.getByRole('button',{name:'搜索作品'});
  assert.doesNotMatch(await page.getByRole('main').innerText(), /Bangumi/);
  const scope = page.getByText('已启用 2 个影视数据源');
  await scope.click();
  assert.match(await page.getByRole('main').innerText(), /Bangumi、豆瓣/);
  await scope.click();
  await keyword.fill('A');
  assert.doesNotMatch(await page.getByRole('main').innerText(), /Bangumi/);
  await search.click();
  await page.getByRole('heading',{name:'Bangumi',exact:true}).waitFor();
  await page.waitForFunction(() => typeof window.finishA === 'function');
  await keyword.fill('B'); await search.click();
  const bangumi = page.getByRole('region',{name:'Bangumi 搜索结果'});
  const douban = page.getByRole('region',{name:'豆瓣 搜索结果'});
  const openBangumi = bangumi.getByRole('button',{name:'查看 Bangumi 全部结果'});
  const openDouban = douban.getByRole('button',{name:'查看 豆瓣 全部结果'});
  const back = page.getByRole('button',{name:'返回全部来源'});
  await openBangumi.waitFor({timeout:2500});
  await page.evaluate(() => window.finishA());
  const previewCounts = [];
  for (const width of [1180,740,400]) {
    await page.setViewportSize({width,height:650});
    await page.waitForFunction(() => {
      const grid = document.querySelector('[aria-label="Bangumi 搜索结果"] .search-grid');
      return grid?.children.length === getComputedStyle(grid).gridTemplateColumns.split(' ').length;
    },undefined,{timeout:2500});
    const tops = await bangumi.locator('.shelf-card').evaluateAll(cards => cards.map(card => card.getBoundingClientRect().top));
    assert.equal(new Set(tops).size,1,'每个来源只预览一行');
    previewCounts.push(tops.length);
  }
  assert.ok(previewCounts[0] > previewCounts[1] && previewCounts[1] > previewCounts[2]);
  assert.equal(await page.getByRole('button',{name:'获取更多'}).count(),0);
  await keyword.fill('未提交的词');
  await page.getByRole('button',{name:'清空关键词'}).click();
  assert.equal(await keyword.inputValue(),'');
  assert.ok(await openDouban.isVisible());
  await openDouban.click();
  assert.ok(!await bangumi.isVisible());
  await douban.getByRole('button',{name:'获取更多'}).click();
  await page.waitForFunction(() => typeof window.denySecondPage === 'function');
  await back.click();
  await openBangumi.click();
  assert.ok(!await douban.isVisible());
  for (const width of [1180, 740, 400]) {
    await page.setViewportSize({width, height:650});
    await checkCardLayout(page.getByRole('button',{name:/候选/}));
  }
  await bangumi.getByRole('button',{name:'获取更多'}).click();
  await page.getByRole('alert').filter({hasText:'合成超时'}).waitFor();
  const existing = page.getByRole('button',{name:/候选 6/});
  assert.equal(await existing.count(),1);
  await page.getByRole('button',{name:'重试 Bangumi'}).click();
  const last = page.getByRole('button',{name:/候选 7/});
  await last.click();
  await page.getByRole('alert').filter({hasText:'详情暂不可用'}).waitFor();
  assert.equal(await page.getByRole('button',{name:'想看',exact:true}).isEnabled(),true);
  await page.keyboard.press('Escape');
  assert.ok(await last.evaluate(element => element === document.activeElement));
  assert.equal(await existing.count(),1);
  assert.equal(await page.getByRole('button',{name:/候选 100/}).count(),0);
  await bangumi.getByRole('button',{name:'获取更多'}).click();
  await bangumi.getByRole('button',{name:/候选 14/}).waitFor();
  assert.equal(await last.count(),1);
  assert.equal(await bangumi.getByRole('button',{name:'获取更多'}).count(),0);
  await back.click();
  await openDouban.click();
  await page.evaluate(() => window.denySecondPage());
  await douban.getByRole('alert').filter({hasText:'豆瓣暂不可用'}).waitFor();
  assert.ok(await douban.getByRole('button',{name:/豆瓣第一季/}).isVisible());
  assert.deepEqual(await page.evaluate(() => window.offsets),[0,20,20,40]);
  await douban.getByRole('button',{name:'重试 豆瓣'}).click();
  await douban.getByRole('alert').filter({hasText:'等待 60 秒'}).waitFor();
  assert.ok(await douban.getByRole('button',{name:/豆瓣第一季/}).isVisible());
  assert.ok(!await last.isVisible());
  await douban.getByRole('button',{name:'重试 豆瓣'}).click();
  await douban.getByRole('button',{name:/豆瓣第二季/}).waitFor();
  assert.deepEqual(await page.evaluate(() => window.doubanOffsets),[0,20,20,20]);
  await back.click();
  await openBangumi.click();
  await last.waitFor();
  await keyword.fill('只搜 Bangumi');
  await page.getByRole('button',{name:'搜索 Bangumi',exact:true}).click();
  await bangumi.getByRole('button',{name:/候选 6/}).waitFor();
  assert.deepEqual(await page.evaluate(() => window.offsets),[0,20,20,40,0]);
  assert.ok(!(await page.evaluate(() => window.otherScopedRequest)));
  await back.click();
  await keyword.fill('B');
  await search.click({timeout:2500});
  await openBangumi.waitFor();
  assert.deepEqual(await page.evaluate(() => window.offsets),[0,20,20,40,0,0]);
  assert.deepEqual(await page.evaluate(() => window.doubanOffsets),[0,20,20,20,0]);
}
