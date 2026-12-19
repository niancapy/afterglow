import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const guide = readFileSync(new URL('../docs/data-source-plugin-v1.md', import.meta.url), 'utf8');
const bangumi = JSON.parse(guide.match(/```json\s*(\{\s*"schema_version"[\s\S]*?)```/)[1]);
const catalog = {
  source_id: 'sample-catalog', categories: ['book'],
  search: { method: 'GET', url: 'https://catalog.example/search', query: { q: '{query}', after: '{cursor}' }, items_path: '/hits', pagination: { kind: 'cursor', next_path: '/after' } },
  detail: { method: 'GET', url: 'https://catalog.example/items/{external_id}', item_path: '/item' },
  fields: { external_id: '/key', title: '/label' },
};

function readPath(value, path) {
  return path.slice(1).split('/').reduce((parent, key) => parent?.[key], value);
}

function card(plugin, item) {
  const id = readPath(item, plugin.fields.external_id);
  const title = [plugin.fields.title].flat().map(path => readPath(item, path)).find(Boolean);
  const category = plugin.category_path
    ? plugin.categories.find(name => plugin.category_values[name].includes(readPath(item, plugin.category_path)))
    : plugin.categories[0];
  if (!category || id == null || !title) return null;
  return { identity: [plugin.source_id, category, String(id)], title };
}

const subject = id => ({ id, type: 1, name_cn: '', name: '同名书' });
const entry = key => ({ key, label: '同名书' });
const crossref = JSON.parse(readFileSync(new URL('./m0-crossref.json', import.meta.url), 'utf8'));
const sample = JSON.parse(readFileSync(new URL('./m0-crossref-sample.json', import.meta.url), 'utf8'));
for (const [plugin, pages, detail, expectedNext, selectedId] of [
  [bangumi, [{ total: 5, data: [subject(1), subject(1), {}] }, { total: 5, data: [subject(1), subject(2)] }], subject(2), [3, null], '2'],
  [catalog, [{ after: 'a/b', hits: [entry(1)] }, { after: null, hits: [entry(1), entry(2)] }], { item: entry(2) }, ['a/b', null], '2'],
  [crossref, sample.pages, sample.detail, [1, 2], '10.1057/9780230599987'],
]) {
  test(`${plugin.source_id} 追加第二页并核对详情身份`, () => {
    const cards = new Map();
    const paging = plugin.search.pagination;
    let offset = 0;
    for (const [index, page] of pages.entries()) {
      const items = readPath(page, plugin.search.items_path);
      for (const item of items) {
        const result = card(plugin, item);
        if (result) cards.set(JSON.stringify(result.identity), result);
      }
      offset += items.length;
      const next = paging.kind === 'cursor' ? readPath(page, paging.next_path)
        : offset < readPath(page, paging.total_path) ? offset : null;
      assert.equal(next, expectedNext[index]);
      assert.equal(cards.size, index + 1);
    }
    const selected = [...cards.values()][1];
    assert.deepEqual(selected.identity, [plugin.source_id, 'book', selectedId]);
    assert.deepEqual(card(plugin, plugin.detail.item_path ? readPath(detail, plugin.detail.item_path) : detail), selected);
  });
}

test('只知完成日期，重开后保留首轮和原时间精度', () => {
  const events = [
    { event_id: 'start-1', round_id: 1, kind: 'start', time_precision: 'unknown' },
    { event_id: 'finish-1', round_id: 1, kind: 'finish', time_precision: 'date', occurred_on: '2026-05-03' },
    { event_id: 'restart-2', round_id: 2, kind: 'restart', time_precision: 'date', occurred_on: '2026-05-06' },
  ];
  const firstRound = events.filter(event => event.round_id === 1);
  assert.deepEqual(firstRound.map(event => event.kind), ['start', 'finish']);
  assert.deepEqual(firstRound.flatMap(event => event.occurred_on ?? []), ['2026-05-03']);
  assert.equal(new Set(events.map(event => event.round_id)).size, 2);
});

test('同一起点的两库保留两条独立感想，重复合并计数不变', () => {
  const local = [{ event_id: 'start-1', kind: 'start', round_id: 1 }, { event_id: 'note-a', kind: 'note', round_id: 1, text: '重读' }];
  const backup = [{ ...local[0], round_id: 99 }, { ...local[1], event_id: 'note-b', round_id: 99 }];
  const merged = new Map(local.map(event => [event.event_id, event]));
  for (let attempt = 0; attempt < 2; attempt++) {
    const target = merged.get(backup[0].event_id).round_id;
    for (const event of backup) merged.set(event.event_id, { ...event, round_id: target });
    assert.deepEqual([...merged.keys()], ['start-1', 'note-a', 'note-b']);
    assert.deepEqual([...new Set([...merged.values()].map(event => event.round_id))], [1]);
  }
});
