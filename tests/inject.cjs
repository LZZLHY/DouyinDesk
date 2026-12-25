// Offline tests of the actual WebView initialization script. No network or login.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const { test } = require('node:test');
const vm = require('node:vm');
const source = fs.readFileSync(require.resolve('../src/inject.js'), 'utf8');

function player({ href = 'https://www.douyin.com/', items = [], embedded, frame = false, onWait, fetch } = {}) {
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
    fetch, URL, TextDecoder, XMLHttpRequest: Xhr, innerWidth: 1200, innerHeight: 800, location: new URL(href),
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

function deliver(p, list) {
  const xhr = new p.context.XMLHttpRequest();
  xhr.open('GET', '/aweme/v1/web/aweme/detail/');
  xhr.responseType = 'json';
  xhr.response = { data: { aweme_list: list } };
  xhr.send();
}

async function resolve(p, expected = '') {
  await p.api.downloadCurrent(48, expected);
  return p.messages.at(-1);
}

test('a lone near duration or several similar durations never identify a work', async () => {
  for (const items of [[item('101', 21400)], [item('101', 20200), item('102', 20800)], [item('101')]]) {
    const p = player({items});
    p.video.parentElement = { parentElement: { innerText: 'A different work' } };
    assert.equal((await resolve(p)).type, 'toast');
  }
});

test('exact media source or title + author + time can confirm a feed item', async () => {
  const p = player({items:[item('103'),item('104')]});
  p.video.currentSrc = 'https://v.douyinvod.com/fixture-104';
  assert.equal((await resolve(p)).aweme_id, '104');
  p.video.currentSrc = 'blob:local';
  p.video.parentElement = { parentElement: { innerText:'Sample 103 · Tester' } };
  assert.equal((await resolve(p)).aweme_id, '103');
  p.video.parentElement.parentElement = p.context.document.body;
  p.context.document.body.innerText = 'Sample 103 · Tester';
  assert.equal((await resolve(p)).type, 'toast');
});

test('only actual viewport area counts and equal visible players fail closed', async () => {
  const p = player({items:[item('301'),item('302')]});
  p.video.closest = () => ({getAttribute:()=>'301'});
  const other = { ...p.video, closest:()=>({getAttribute:()=>'302'}),
    getBoundingClientRect:()=>({top:795,bottom:1795,left:10,right:610,width:600,height:1000}) };
  for (const list of [[other,p.video],[p.video,other]]) {
    p.context.document.querySelectorAll=()=>list;
    assert.equal((await resolve(p)).aweme_id,'301');
  }
  other.getBoundingClientRect=p.video.getBoundingClientRect;
  assert.equal((await resolve(p)).type,'toast');
  other.checkVisibility=()=>false;
  assert.equal((await resolve(p)).aweme_id,'301');
});

test('same-URL swipe while waiting cannot submit either work', async () => {
  let once = false;
  const p = player({onWait() {
    if (once) return;
    once = true;
    p.video.closest=()=>({getAttribute:()=>'602'});
    deliver(p,[item('601'),item('602')]);
  }});
  p.video.closest=()=>({getAttribute:()=>'601'});
  assert.equal((await resolve(p)).type,'toast');
  assert.equal((await resolve(p, '601')).type,'toast');
});

test('later partial responses preserve higher variants, dimensions and mirrors', async () => {
  const p=player({href:'https://www.douyin.com/video/401'});
  const full=item('401');
  full.video.width=1080;
  full.video.height=1920;
  const main=full.video.play_addr.url_list[0];
  full.video.bit_rate=[{play_addr:{url_list:[main]},fps:60,bit_rate:4200000},
    {play_addr:{width:720,height:1280,url_list:['https://v.douyinvod.com/720']}}];
  full.video.play_addr.url_list.push('https://v.douyinvod.com/mirror');
  deliver(p,[full]);
  const partial=item('401');
  partial.video.play_addr={width:540,height:960,url_list:['https://v.douyinvod.com/540']};
  deliver(p,[partial]);
  const list=(await resolve(p)).candidates;
  assert.equal(list.length,3);
  const best=list.find(c=>c.width===1080);
  assert.equal(best.height,1920);
  assert.equal(best.fps,60);
  assert.equal(best.bitrate,4200000);
  assert.deepEqual(best.urls,[main,'https://v.douyinvod.com/mirror']);
});

test('DASH variants stay separate, real format, dimensions and camelCase are preserved', async () => {
  const p=player({href:'https://www.douyin.com/video/411'});
  const full=item('411');
  const u='https://v.douyinvod.com/411-a';
  full.video={width:2160,height:3840,bitRateList:[
    {format:'DASH', playAddr:{urlList:[u]}},
    {playAddr:{urlList:[u,'https://v.douyinvod.com/411-b'],dataSize:77},frameRate:29.97,isBytevc1:1}
  ]};
  deliver(p,[full]);
  const list=(await resolve(p)).candidates;
  assert.equal(list.length,2);
  assert.equal(list[0].format,'dash');
  assert.equal(list[1].width,undefined);
  assert.equal(list[1].size,77);
  assert.equal(list[1].codec,'hevc');
  assert.equal(list[1].fps,29.97);
});

test('photo posts preserve order and cannot accidentally save their soundtrack as video', async () => {
  const photo=item('501');
  photo.images=[{url_list:['https://p.douyin.com/1.jpg']},{url_list:['https://p.douyin.com/2.jpg']}];
  const p=player({href:'https://www.douyin.com/note/501',items:[photo]});
  const result=await resolve(p);
  assert.deepEqual(result.images.map(i=>i[0]),['https://p.douyin.com/1.jpg','https://p.douyin.com/2.jpg']);
  assert.deepEqual(result.candidates,[]);
  photo.images[1]={};
  const q=player({href:'https://www.douyin.com/note/501',items:[photo]});
  assert.equal((await resolve(q)).type,'toast');
});

test('unsafe numeric ids and broken surrogate boundaries do not enter native messages', async () => {
  const work=item('123');
  work.desc='a'.repeat(499)+'🍎';
  const p=player({href:'https://www.douyin.com/video/123',items:[work]});
  assert.equal((await resolve(p)).title.length,499);
  const q=player({href:'https://www.douyin.com/video/9999999999999998',items:[item(9999999999999998)]});
  assert.equal((await resolve(q)).type,'toast');
});

test('preview debounces player events, contains no media streams and cannot start a job', async () => {
  const p=player({href:'https://www.douyin.com/video/100',items:[item('100')]});
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=fn=>{queueMicrotask(fn);return 1;};
  for(let i=0;i<20;i++)p.events.playing();
  await Promise.resolve();
  assert.equal(p.messages.filter(m=>m.type==='preview').length,1);
  const preview=p.messages.at(-1);
  assert.equal(preview.item.aweme_id,'100');
  assert.equal(JSON.stringify(preview).includes('fixture-100'),false);
  p.events.pause();
  await Promise.resolve();
  assert.equal(p.messages.filter(m=>m.type==='preview').length,1);
  assert.equal(p.messages.some(m=>m.type==='download'),false);
});

test('a burst of unrelated XHR work adds no per-request listeners or page previews', () => {
  const p = player();
  p.context.requestAnimationFrame = () => {};
  let waitCount = 0;
  p.context.setTimeout = () => ++waitCount;
  for (let i = 0; i < 2000; i++) {
    const xhr = new p.context.XMLHttpRequest();
    xhr.open('GET', '/metrics/log/' + i);
    xhr.send();
    assert.equal(xhr.onload, undefined);
  }
  assert.equal(waitCount, 0);
});

test('a reused XHR gets exactly one response observer even after many loads', () => {
  const p = player({href:'https://www.douyin.com/video/500'});
  const xhr = new p.context.XMLHttpRequest();
  const register=xhr.addEventListener.bind(xhr);
  let calls=0;
  xhr.addEventListener=(type,fn)=>{calls++;register(type,fn);};
  for (let i = 0; i < 50; i++) {
    xhr.open('GET','/aweme/v1/web/aweme/detail/');
    xhr.responseType='json';
    xhr.response={aweme_detail:item(String(i))};
    xhr.send();
  }
  assert.equal(calls,1);
});

test('gallery and video URLs never appear in the preview variants or auto-submit on navigation', async () => {
  const p=player({href:'https://www.douyin.com/video/500',items:[item('500')]});
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=fn=>{queueMicrotask(fn);return 1;};
  p.events.playing();
  await Promise.resolve();
  p.context.location=new URL('https://www.douyin.com/video/501');
  p.events.currententrychange();
  await Promise.resolve();
  assert.equal(p.messages.at(-1).item,null);
  assert.ok(!p.messages.some(m=>m.type==='download'));
  assert.ok(!JSON.stringify(p.messages).includes('fixture-500'));
});

test('high resolution and a new primary URL survive a replacement with a common mirror', async () => {
  const p=player({href:'https://www.douyin.com/video/700'});
  const a=item('700');
  a.video.play_addr={width:1080,height:1920,url_list:['https://v.douyinvod.com/old','https://v.douyinvod.com/mirror']};
  const b=item('700');
  b.video.play_addr={url_list:['https://v.douyinvod.com/new','https://v.douyinvod.com/mirror']};
  deliver(p,[a]);deliver(p,[b]);
  const msg=await resolve(p);
  assert.equal(msg.candidates.length,1);
  assert.equal(msg.candidates[0].width,1080);
  assert.equal(msg.candidates[0].urls[0],'https://v.douyinvod.com/new');
  assert.equal(msg.candidates[0].urls.length,3);
});

test('a player missing at the click cannot adopt a later unrelated foreground work', async () => {
  let p;
  p=player({items:[item('130')],onWait(){p.context.document.querySelectorAll=()=>[p.video];}});
  p.video.closest=()=>({getAttribute:()=>'130'});
  p.context.document.querySelectorAll=()=>[];
  assert.equal((await resolve(p)).type,'toast');
});

test('cache eviction removes old URL identities and keeps a recent work',async()=>{
  const p=player({items:[item('1100')]});
  p.video.currentSrc='https://v.douyinvod.com/fixture-1100';
  assert.equal((await resolve(p)).aweme_id,'1100');
  for(let i=0;i<20;i++)deliver(p,Array.from({length:15},(_,j)=>item(String(2000+i*15+j))));
  assert.equal((await resolve(p)).type,'toast');
  p.video.currentSrc='https://v.douyinvod.com/fixture-2299';
  assert.equal((await resolve(p)).aweme_id,'2299');
});

test('an identical playback address shared by two works is not identity evidence',async()=>{
  const a=item('701'),b=item('702');
  b.video.play_addr=a.video.play_addr;
  const p=player({items:[a,b]});
  p.video.currentSrc=a.video.play_addr.url_list[0];
  assert.equal((await resolve(p)).type,'toast');
});

test('cannot borrow a modal id from the fragment of a different work',async()=>{
  const p=player({href:'https://www.douyin.com/video/101#?modal_id=202',items:[item('101'),item('202')]});
  assert.equal((await resolve(p)).aweme_id,'101');
});

test('an image post with missing entries fails explicitly without throwing', async () => {
  const post=item('401');post.images=[null,{url_list:['https://p.douyinpic.com/1']}];
  const p=player({href:'https://www.douyin.com/note/401',items:[post]});
  const msg=await resolve(p);
  assert.equal(msg.type,'toast');assert.match(msg.message,/图集/);
});

test('stale URL and an exact foreground ID in conflict never enqueue a different movie', async () => {
  const p=player({ href:'https://www.douyin.com/video/801',items:[item('801'),item('802')] });
  p.video.closest=()=>({getAttribute:()=>'802'});
  assert.equal(p.api.currentAwemeId(),null);
  assert.equal((await resolve(p)).type,'toast');
  p.video.closest=()=>null;
  p.video.currentSrc='https://v.douyinvod.com/fixture-802';
  assert.equal((await resolve(p)).type,'toast');
  p.video.currentSrc='https://v.douyinvod.com/fixture-801';
  assert.equal((await resolve(p)).aweme_id,'801');
});

test('resolving direct detail checks late foreground evidence before returning',async()=>{
  let first=true;
  const p=player({href:'https://www.douyin.com/video/710',onWait(){
    if (first) {first=false; p.video.closest=()=>({getAttribute:()=>'711'});deliver(p,[item('710')]);}
  }});
  assert.equal((await resolve(p)).type,'toast');
});

test('chunked UTF-8 fetch is read from a clone and the original response remains consumable',async()=>{
  const data=item('702');data.desc='晴天🌊';
  const bytes=Buffer.from(JSON.stringify({aweme_detail:data}));
  const response=new Response(new ReadableStream({
    start(controller){for(const byte of bytes)controller.enqueue(Uint8Array.of(byte));controller.close();}
  }),{headers:{'content-type':'application/json'}});
  const p=player({href:'https://www.douyin.com/video/702',fetch:async()=>response});
  const got=await p.context.fetch('/aweme/v1/web/aweme/detail/');
  assert.equal(got,response);assert.equal((await got.json()).aweme_detail.desc,'晴天🌊');
  await new Promise(r=>setImmediate(r));
  assert.equal((await resolve(p)).title,'晴天🌊');
});

test('oversized chunked fetch and irrelevant URLs do not accumulate page data',async()=>{
  let reads=0,cancels=0,clones=0,releases=0;
  const reader={async read(){reads++;return {done:false,value:new Uint8Array(1024*1024)};},
    async cancel(){cancels++;},releaseLock(){releases++;}};
  const p=player({fetch:async()=>({headers:{get:s=>s==='content-type'?'application/json':''},clone(){clones++;return {body:{getReader:()=>reader}};}})});
  await p.context.fetch('/tracking');await p.context.fetch('/aweme/v1/web/feed/');
  await new Promise(r=>setImmediate(r));
  assert.deepEqual([clones,reads,cancels,releases],[1,8,1,1]);
});

test('preview keeps the playing ID during long browsing and emits no redundant messages',async()=>{
  const p=player({items:[item('1234')]});
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=fn=>{queueMicrotask(fn);return 1;};
  p.video.currentSrc='https://v.douyinvod.com/fixture-1234';
  p.events.playing();await Promise.resolve();
  for(let i=0;i<40;i++){
    deliver(p,Array.from({length:20},(_,j)=>item(String(2300+i*20+j))));
    await Promise.resolve();
  }
  assert.equal(p.messages.filter(m=>m.type==='preview').length,1);
  assert.equal((await resolve(p)).aweme_id,'1234');
});

test('a later thumbnail-only photo list cannot reduce a complete album',async()=>{
  const a=item('209');a.images=[{url_list:['https://p.douyinpic.com/1']},{url_list:['https://p.douyinpic.com/2']}];
  const p=player({href:'https://www.douyin.com/note/209',items:[a]});
  deliver(p,[{aweme_id:'209',images:a.images.slice(0,1)}]);
  assert.equal((await resolve(p)).images.length,2);
});

const feedUrl = 'https://www.douyin.com/?recommend=1';
const firstId = '7300000000000000001';
const secondId = '7300000000000000002';

function recommend(p, id, extra = {}) {
  const card = {
    attrs: { 'data-e2e': 'feed-active-video', 'data-e2e-vid': id },
    getAttribute(key) { return this.attrs[key] ?? null; },
    querySelectorAll(key) { return key === 'video' ? [p.video] : []; },
    getBoundingClientRect: p.video.getBoundingClientRect,
    ...extra,
  };
  p.video.currentSrc = 'blob:https://www.douyin.com/offline';
  p.video.paused = true;
  p.video.duration = 303;
  p.video.parentElement = { parentElement: { parentElement: card } };
  p.video.closest = selector => selector.includes('feed-active-video') ||
    Object.keys(card.attrs).some(key => selector.includes('['+key+']') && card.attrs[key]) ? card : null;
  p.context.document.querySelectorAll = q => q === 'video' ? [p.video] :
    q.includes('feed-active-video') ? [card] : [];
  return card;
}

test('paused recommendation uses its active card ID despite blob playback and same-length preloads', async () => {
  const p=player({href:feedUrl,items:[item(firstId,303000),item(secondId,303000)]});
  recommend(p,secondId);
  assert.equal(p.api.currentAwemeId(),secondId);
  const msg=await resolve(p);
  assert.equal(msg.type,'download');
  assert.equal(msg.aweme_id,secondId);
  assert.deepEqual(msg.candidates[0].urls,['https://v.douyinvod.com/fixture-'+secondId]);
});

test('the active class and a scoped source __vid can also identify the current recommendation',async()=>{
  const p=player({href:feedUrl,items:[item(secondId)]});
  const card=recommend(p,null,{className:'frame video_'+secondId+' active'});
  assert.equal((await resolve(p)).aweme_id,secondId);
  card.className='';
  p.video.querySelectorAll=()=>[{src:'https://v.douyinvod.com/preview?__vid='+secondId}];
  assert.equal((await resolve(p)).aweme_id,secondId);
  p.video.querySelectorAll=()=>[{src:'https://outside.invalid/preview?__vid='+secondId}];
  assert.equal((await resolve(p)).type,'toast');
});

test('paused active card wins over an equally large autoplay preload, but a tiny outgoing card does not',async()=>{
  const p=player({href:feedUrl,items:[item(firstId),item(secondId)]});
  const card=recommend(p,secondId);
  const other={...p.video,paused:false,closest:q=>q.includes('data-aweme-id') ?
    {getAttribute:k=>k==='data-aweme-id'?firstId:null} : null};
  p.context.document.querySelectorAll=q=>q==='video'?[other,p.video]:[card];
  assert.equal((await resolve(p)).aweme_id,secondId);
  p.video.getBoundingClientRect=()=>({left:0,top:799,bottom:1400,right:550,width:550,height:601});
  assert.equal((await resolve(p)).aweme_id,firstId);
});

test('conflicting card, source and stale expected IDs do not enqueue a recommendation',async()=>{
  const p=player({href:feedUrl,items:[item(firstId),item(secondId)]});
  const card=recommend(p,firstId);
  p.video.currentSrc='https://v.douyinvod.com/fixture-'+secondId;
  assert.equal((await resolve(p)).type,'toast');
  p.video.currentSrc='blob:here';
  assert.equal((await resolve(p,secondId)).type,'toast');
  card.className='feed video_'+secondId;
  assert.equal((await resolve(p)).type,'toast');
});

test('first-paint card can recover matching camelCase media without a feed request',async()=>{
  const p=player({href:feedUrl});
  const card=recommend(p,secondId);
  const work={awemeId:secondId,desc:'离线卡片',author:{nickname:'离线作者'},
    video:{duration:303,width:1920,height:1080,bitRateList:[{bitRate:1234567,
      playAddr:[{src:'//v.douyinvod.com/test-feed'}],gearName:'test'}]}};
  card.__reactFiber$example={memoizedProps:{},return:{memoizedProps:{awemeInfo:work}}};
  const msg=await resolve(p);
  assert.equal(msg.type,'download');
  assert.equal(msg.aweme_id,secondId);
  assert.equal(msg.duration,303000);
  assert.equal(msg.title,'离线卡片');
  assert.equal(msg.candidates[0].urls[0],'https://v.douyinvod.com/test-feed');
});

test('feed embedded data and alternate response envelopes still require an exact match',async()=>{
  const p=player({href:feedUrl,embedded:{root:{feed:[item(firstId),item(secondId)]}}});
  recommend(p,secondId);
  assert.equal((await resolve(p)).aweme_id,secondId);
  const q=player({href:feedUrl});
  recommend(q,firstId);
  const xhr=new q.context.XMLHttpRequest();
  xhr.open('GET','/aweme/v1/web/tab/feed/');
  xhr.responseType='json';
  xhr.response={data:[{awemeInfo:item(secondId)},{aweme_info:item(firstId)}]};
  xhr.send();
  assert.equal((await resolve(q)).type,'download');
});

test('a single matching active image card works without a visible soundtrack video',async()=>{
  const a=item(secondId);
  a.images=[{url_list:['https://p.douyinpic.com/photo.jpg']}];
  const p=player({href:feedUrl,items:[a,item(firstId)]});
  const card=recommend(p,secondId);
  p.context.document.querySelectorAll=q=>q==='video'?[]:[card];
  assert.equal((await resolve(p)).images.length,1);
  card.checkVisibility=()=>false;
  assert.equal((await resolve(p)).type,'toast');
});

test('a metadata-only feed item requests just its canonical detail on click, never from a preview', async()=>{
  const p=player({href:feedUrl,items:[item(firstId)]});
  const card=recommend(p,secondId);
  card.__reactProps$test={awemeInfo:item(firstId)};
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=cb=>{queueMicrotask(cb);return 1};
  p.events.pause();await Promise.resolve();
  assert.equal(p.messages.at(-1).type,'preview');
  assert.equal(p.messages.at(-1).item?.aweme_id,secondId);
  assert.equal(p.messages.at(-1).item?.needs_detail,true);
  assert.equal(p.messages.some(m=>['download','detail'].includes(m.type)),false);
  const msg=await resolve(p,secondId);
  assert.deepEqual(msg,{type:'detail',token:48,href:feedUrl,aweme_id:secondId,photos:false});
});

test('an incomplete current feed cannot follow a recycled card or open an unrelated detail',async()=>{
  let card;
  const p=player({href:feedUrl,onWait(){card.attrs['data-e2e-vid']=firstId;}});
  card=recommend(p,secondId);
  assert.equal((await resolve(p)).type,'toast');
  const q=player({href:'https://www.douyin.com/video/'+secondId});
  recommend(q,secondId);
  assert.equal((await resolve(q)).type,'toast');
});

test('DASH-only recommendations can look for a complete video at the same detail once',async()=>{
  const a=item(firstId);a.video.play_addr.format='dash';
  const p=player({href:feedUrl,items:[a]});recommend(p,firstId);
  assert.equal((await resolve(p)).type,'detail');
  const q=player({href:'https://www.douyin.com/video/'+firstId,items:[a]});
  assert.notEqual((await resolve(q)).type,'detail');
});

test('late card identifiers on a paused feed refresh the preview without any network event',async()=>{
  let callback,opts;
  const p=player({href:feedUrl,items:[item(secondId)]});
  const card=recommend(p,null);
  p.context.MutationObserver=class {
    constructor(fn){callback=fn;}
    observe(_node,options){opts=options;}
    disconnect(){}
  };
  p.context.document.documentElement={};
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=cb=>{queueMicrotask(cb);return 1};
  p.events.DOMContentLoaded();await Promise.resolve();
  assert.equal(p.messages.at(-1).item,null);
  assert.ok(opts.attributeFilter.includes('data-e2e-vid'));
  card.attrs['data-e2e-vid']=secondId;
  callback([{type:'attributes',attributeName:'data-e2e-vid',target:card}]);await Promise.resolve();
  assert.equal(p.messages.at(-1).item?.aweme_id,secondId);
});

test('localized caption, author and duration work when hashtags and full-width punctuation differ',async()=>{
  const a=item(firstId,303320);a.desc='这一段有多长?!! #标签 #示例';a.author.nickname='拍摄者';
  const p=player({href:feedUrl,items:[a]});
  const card=recommend(p,null,{textContent:'@拍摄者 · 昨天  这一段有多长？！！'});
  assert.equal((await resolve(p)).aweme_id,firstId);
  const b={...a,aweme_id:secondId};
  deliver(p,[b]);
  assert.equal((await resolve(p)).type,'toast');
  card.textContent='@另一位作者 这一段有多长？！';
  assert.equal((await resolve(p)).type,'toast');
});

test('the only active slide wins among three overlapping players regardless of preload order',async()=>{
  const p=player({href:feedUrl,items:[item(firstId),item(secondId)]});
  recommend(p,secondId);
  const other={...p.video,paused:false,closest:()=>null,parentElement:null};
  for(const movies of [[other,{...other},p.video],[p.video,other,{...other}]]){
    p.context.document.querySelectorAll=()=>movies;
    assert.equal((await resolve(p)).aweme_id,secondId);
  }
});

test('conflicting active slide IDs are refused even when one player is already playing',async()=>{
  const p=player({href:feedUrl,items:[item(firstId),item(secondId)]});
  const q=player({href:feedUrl});
  recommend(p,secondId);
  recommend(q,firstId);
  q.video.paused=false;
  p.context.document.querySelectorAll=()=>[p.video,q.video];
  assert.equal((await resolve(p)).type,'toast');
});

test('same-slide public data can identify the card before its late ID, ignoring sibling lists',async()=>{
  const p=player({href:feedUrl});
  const card=recommend(p,null);
  card.__reactProps$local={awemeInfo:item(secondId),recommendList:[item(firstId)]};
  assert.equal((await resolve(p)).aweme_id,secondId);
  card.__reactProps$local={recommendList:[item(secondId),item(firstId)]};
  assert.equal((await resolve(p)).type,'toast');
});

test('a visible but unidentified video is distinguished from an empty page, without starting a job',async()=>{
  const p=player({href:feedUrl});
  p.context.requestAnimationFrame=()=>{};
  p.context.setTimeout=cb=>{queueMicrotask(cb);return 1;};
  p.events.pause();await Promise.resolve();
  assert.equal(p.messages.at(-1).player_visible,true);
  assert.equal(p.messages.at(-1).item,null);
  p.context.document.querySelectorAll=()=>[];
  p.events.emptied();await Promise.resolve();
  assert.equal(p.messages.at(-1).player_visible,false);
  assert.equal(p.messages.filter(m=>m.type==='preview').length,2);
  assert.ok(!p.messages.some(m=>m.type==='detail'||m.type==='download'));
});

test('a delayed feed response beats navigation to the detail page',async()=>{
  let p,waits=0;
  p=player({href:feedUrl,onWait(){if(++waits===2)deliver(p,[item(secondId,303000)]);}});
  recommend(p,secondId);
  assert.equal((await resolve(p)).aweme_id,secondId);
  assert.equal(waits,2);
  assert.ok(!p.messages.some(m=>m.type==='detail'));
});
