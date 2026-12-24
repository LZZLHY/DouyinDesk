// Offline tests of the actual WebView initialization script. No network or login.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { test } = require('node:test');
const vm = require('node:vm');
const source = fs.readFileSync(require.resolve('../src/inject.js'), 'utf8');

function player({ href = 'https://www.douyin.com/', items = [], embedded, frame = false, onWait } = {}) {
  const messages = [];
  const events = {};
  const video = {
    duration: 20, paused: false,
    getBoundingClientRect: () => ({ width: 500, height: 600, top: 10, bottom: 610, left: 10, right: 510 }),
  };
  class Xhr {
    open() {}
    send() { this.onload?.(); }
    addEventListener(name, callback) { this['on' + name] = callback; }
    getResponseHeader() { return 'application/json'; }
  }
  const context = {
    XMLHttpRequest: Xhr, innerWidth: 1200, innerHeight: 800, location: new URL(href),
    ipc: { postMessage: text => messages.push(JSON.parse(text)) },
    setTimeout(callback) { onWait?.(context); queueMicrotask(callback); },
    navigation: { addEventListener(name, callback) { events[name] = callback; } },
    addEventListener(name, callback) { events[name] = callback; },
    document: {
      body: { innerText: '' },
      getElementById: id => embedded && id === 'RENDER_DATA'
        ? { textContent: encodeURIComponent(JSON.stringify(embedded)) } : null,
      querySelectorAll: query => query === 'video' ? [video] : [],
    },
  };
  context.window = context.self = context;
  context.top = frame ? {} : context;
  vm.runInNewContext(source, context);
  const xhr = new Xhr();
  xhr.open('GET', '/aweme/v1/web/feed/');
  xhr.responseType = 'json';
  xhr.response = { aweme_list: items };
  xhr.send();
  return { context, events, messages, video, api: context.__douyinDesk };
}

function item(id, duration = 20000) {
  return {
    aweme_id: id, desc: 'Sample ' + id, author: { nickname: 'Tester' },
    video: {
      duration,
      play_addr: { url_list: ['https://v.douyinvod.com/fixture-' + id] },
      download_addr: { url_list: ['https://v.douyinvod.com/not-a-playback-url'] },
    },
  };
}

test('only the trusted top document is instrumented', () => {
  assert.equal(player({ frame: true }).api, undefined);
  assert.equal(player({ href: 'https://douyin.com.example.org/' }).api, undefined);
  assert.equal(player({ href: 'http://douyin.com/' }).api, undefined);
});

test('the requested work takes precedence over the feed and excludes download_addr', async () => {
  const { api, messages } = player({ href: 'https://www.douyin.com/?modal_id=155',
    items: [item('144'), item('155', 8000)] });
  await api.downloadCurrent(42);
  const msg = messages.at(-1);
  assert.equal(msg.type, 'download');
  assert.equal(msg.token, 42);
  assert.equal(msg.aweme_id, '155');
  assert.deepEqual(msg.candidates.flatMap(c => c.urls), ['https://v.douyinvod.com/fixture-155']);
});

test('missing detail does not silently select a different visible video', async () => {
  const { api, messages } = player({ href: 'https://www.douyin.com/video/200', items: [item('100')] });
  await api.downloadCurrent(2);
  assert.equal(messages.at(-1).type, 'toast');
  assert.equal(messages.at(-1).token, 2);
});

test('direct-link page data and camelCase addresses work without a feed request', async () => {
  const { api, messages } = player({ href: 'https://www.douyin.com/video/123',
    embedded: { detail: { awemeId: '123', video: { playAddr: [{ src: 'https://v.douyinvod.com/demo' }] } } } });
  await api.downloadCurrent(3);
  assert.equal(messages.at(-1).aweme_id, '123');
  assert.equal(messages.at(-1).candidates[0].urls[0], 'https://v.douyinvod.com/demo');
});

test('ambiguous durations fail safely and an exact card identifies the selected work', async () => {
  const { api, messages, video } = player({ items: [item('100'), item('200')] });
  await api.downloadCurrent(1);
  assert.equal(messages.at(-1).type, 'toast');
  video.closest = () => ({ getAttribute: () => '200' });
  await api.downloadCurrent(2);
  assert.equal(messages.at(-1).aweme_id, '200');
});

test('navigation during resolution cancels the pending match', async () => {
  const { api, messages, events, context } = player({ href: 'https://www.douyin.com/video/888',
    items: [item('777')], onWait: c => { c.location = new URL('https://www.douyin.com/video/777'); } });
  await api.downloadCurrent(99);
  assert.equal(messages.at(-1).type, 'toast');
  events.currententrychange();
  assert.deepEqual(messages.at(-1), { type: 'location', href: context.location.href });
});
