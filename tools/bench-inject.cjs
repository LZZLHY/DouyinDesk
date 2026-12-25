// Deterministic offline replay of current-work observations. No URLs are
// fetched. Pass a second path to compare against another local inject.js.
'use strict';
const fs = require('node:fs');
const vm = require('node:vm');
const path = require('node:path');
const {performance} = require('node:perf_hooks');
const assert = require('node:assert/strict');

const defaultSource = path.join(__dirname, '..', 'src', 'inject.js');
const sources = [process.argv[2] || defaultSource, process.argv[3]].filter(Boolean);
const loops = 2000;
const rounds = 7;

function replay(file) {
  const text = fs.readFileSync(file, 'utf8');
  const events = {};
  let timer;
  let posts = 0;
  let projections = 0;
  const movie = {
    currentSrc: 'https://v.douyinvod.com/F120-0', paused: false, duration: 20,
    getBoundingClientRect: () => ({width:480, height:640, top:0, bottom:640, left:0, right:480}),
    closest: () => null,
  };
  class Xhr {
    open() {}
    send() { this.done?.(); }
    addEventListener(_name, fn) { this.done = fn; }
    getResponseHeader() { return 'application/json'; }
  }
  const context = {
    location:new URL('https://www.douyin.com/'), XMLHttpRequest:Xhr,
    innerWidth:1100, innerHeight:850,
    JSON:{ parse: JSON.parse, stringify(value) {
      if (value?.variants) projections++;
      return JSON.stringify(value);
    }},
    ipc:{postMessage:msg=>{ if(JSON.parse(msg).type==='preview')posts++; }},
    requestAnimationFrame() {},
    setTimeout(fn){timer=fn;return 1;},
    addEventListener(name,fn){events[name]=fn;},
    navigation:{addEventListener(){}},
    document:{getElementById:()=>null,querySelectorAll:()=>[movie],body:{}},
  };
  context.window=context.self=context.top=context;
  vm.runInNewContext(text,context);
  const feed = new Xhr();
  feed.open('GET','/aweme/v1/web/feed/');
  feed.responseType='json';
  feed.response={aweme_list:Array.from({length:120},(_,i)=>({
    aweme_id:String(i+1), desc:'示例作品 '+i, author:{nickname:'本地样本'},
    video:{duration:20000,bit_rate:Array.from({length:8},(_,k)=>({
      bit_rate:1200000+k*50000, fps:30, format:'mp4',
      play_addr:{width:1080,height:1920,url_list:['https://v.douyinvod.com/F'+(i+1)+'-'+k]},
    }))},
  }))};
  feed.send();timer();
  assert.equal(context.__douyinDesk.currentAwemeId(),'120');
  const start=performance.now();
  for (let i=0;i<loops;i++) { events.playing();timer(); }
  const ms=performance.now()-start;
  assert.equal(posts,1);
  return {ms,posts,projections};
}
const report=sources.map(file=>({file:path.resolve(file),samples:[]}));
for(const file of sources)replay(file);
for(let n=0;n<rounds;n++){
  for(const row of (n%2 ? [...report].reverse() : report)){
    const {ms,posts,projections}=replay(row.file);
    row.samples.push(+ms.toFixed(3));row.posts=posts;row.projections=projections;
  }
}
for(const row of report){
  row.medianMs=[...row.samples].sort((a,b)=>a-b)[Math.floor(rounds/2)];
}
console.log(JSON.stringify({node:process.version,works:120,variantsPerWork:8,loops,rounds,report},null,2));
