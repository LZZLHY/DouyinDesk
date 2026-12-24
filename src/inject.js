(() => {
  'use strict';

  // Only instrument the top-level Douyin document. Wry also injects
  // initialization scripts into subframes on Windows.
  if (window.top !== window.self) return;
  if (location.protocol !== 'https:' || !/(^|\.)(?:ies)?douyin\.com$/i.test(location.hostname)) return;
  if (window.__douyinDeskInstalled) return;
  window.__douyinDeskInstalled = true;

  const items = new Map();
  const MAX_ITEMS = 400;
  const MAX_CANDIDATES = 80;
  const pendingMessages = [];
  let flushTimer = 0;

  function rawPost(text) {
    try {
      if (window.ipc && typeof window.ipc.postMessage === 'function') {
        window.ipc.postMessage(text);
        return true;
      }
    } catch (_) {
      // The bridge may not be installed yet.
    }
    return false;
  }

  function flushMessages() {
    flushTimer = 0;
    while (pendingMessages.length && rawPost(pendingMessages[0])) {
      pendingMessages.shift();
    }
    if (pendingMessages.length) {
      flushTimer = window.setTimeout(flushMessages, 250);
    }
  }

  function post(payload) {
    const text = JSON.stringify(payload);
    if (!rawPost(text)) {
      pendingMessages.push(text);
      if (pendingMessages.length > 20) pendingMessages.shift();
      if (!flushTimer) {
        flushTimer = window.setTimeout(flushMessages, 120);
      }
    }
  }

  function clip(value, max) {
    if (typeof value !== 'string') return '';
    return value.length > max ? value.slice(0, max) : value;
  }

  function numberOrUndefined(value) {
    const number = Number(value);
    return Number.isSafeInteger(number) && number > 0 ? number : undefined;
  }

  function isHttps(value) {
    return typeof value === 'string' && value.startsWith('https://');
  }

  function codecFromUrl(url) {
    if (/hvc1|hevc|bytevc1|h265/i.test(url)) return 'hevc';
    if (/avc1|h264/i.test(url)) return 'avc';
    return undefined;
  }

  function extractStreams(video) {
    const candidates = [];
    const seen = new Set();

    function add(address, meta) {
      if (!address || typeof address !== 'object') return;
      const list = address.url_list ?? address.urlList ?? address.src;
      const urls = Array.isArray(list)
        ? list.filter(isHttps).filter(url => url.length <= 4096).slice(0, 5)
        : [];
      if (!urls.length) return;
      if (seen.has(urls[0])) return;
      seen.add(urls[0]);

      const firstUrl = urls[0];
      const width = numberOrUndefined(address.width ?? meta?.width);
      const height = numberOrUndefined(address.height ?? meta?.height);
      const bitrate = numberOrUndefined(meta?.bitrate);
      const size = numberOrUndefined(address.data_size ?? meta?.size);
      const codec = meta?.codec || codecFromUrl(firstUrl) || (Number(video.is_h265) === 1 ? 'hevc' : 'avc');
      candidates.push({
        urls,
        width,
        height,
        bitrate,
        size,
        codec,
        label: clip(meta?.label || '', 80),
        format: clip(meta?.format || '', 16),
      });
    }

    const rates = video.bit_rate ?? video.bitRateList ?? video.bitRate;
    for (const entry of Array.isArray(rates) ? rates : []) {
      if (!entry || typeof entry !== 'object') continue;
      add(entry.play_addr ?? entry.playAddr ?? entry, {
        width: entry.width,
        height: entry.height,
        bitrate: entry.bit_rate ?? entry.bitRate,
        size: entry.dataSize,
        codec: Number(entry.is_bytevc1) === 1 ? 'hevc' : undefined,
        label: entry.gear_name || `quality_${entry.quality_type ?? ''}`,
        format: entry.format,
      });
    }

    add(video.play_addr_h264, { label: 'play_addr_h264', codec: 'avc', format: 'mp4' });
    add(video.play_addr_265, { label: 'play_addr_265', codec: 'hevc', format: 'mp4' });
    add(video.play_addr, { label: 'play_addr', format: 'mp4' });
    if (Array.isArray(video.playAddr)) {
      add({ url_list: video.playAddr.map(v => v?.src ?? v) }, { width: video.width, height: video.height });
    } else {
      add(video.playAddr, { width: video.width, height: video.height });
    }

    // video.download_addr is deliberately ignored: that stream is watermarked.
    return candidates.slice(0, MAX_CANDIDATES);
  }

  function normalize(aweme) {
    if (!aweme || typeof aweme !== 'object' || !(aweme.aweme_id || aweme.awemeId)) return null;
    if (aweme.images?.length || aweme.imagePostInfo?.images?.length) return null;
    const video = aweme.video && typeof aweme.video === 'object' ? aweme.video : {};
    return {
      id: String(aweme.aweme_id ?? aweme.awemeId),
      desc: clip(aweme.desc || '', 500),
      author: clip(aweme.author?.nickname || '', 100),
      duration: Number(video.duration || aweme.duration || 0),
      streams: extractStreams(video),
    };
  }

  function mergeItem(aweme) {
    const item = normalize(aweme);
    if (!item) return;
    const existing = items.get(item.id);
    if (!existing) {
      items.set(item.id, item);
    } else {
      const merged = {
        ...existing,
        ...item,
        desc: item.desc || existing.desc,
        author: item.author || existing.author,
        duration: item.duration || existing.duration,
        streams: item.streams.length ? item.streams : existing.streams,
      };
      items.set(item.id, merged);
    }
    if (items.size > MAX_ITEMS) {
      const oldest = items.keys().next().value;
      if (oldest !== undefined) items.delete(oldest);
    }
  }

  function harvest(json) {
    if (!json || typeof json !== 'object') return;
    const lists = [];
    if (Array.isArray(json.aweme_list)) lists.push(json.aweme_list);
    if (json.aweme_detail && typeof json.aweme_detail === 'object') lists.push([json.aweme_detail]);
    if (json.data && typeof json.data === 'object') {
      if (Array.isArray(json.data.aweme_list)) lists.push(json.data.aweme_list);
      if (json.data.aweme_detail && typeof json.data.aweme_detail === 'object') {
        lists.push([json.data.aweme_detail]);
      }
    }
    for (const list of lists) {
      for (const aweme of list) mergeItem(aweme);
    }
  }

  function isInterestingUrl(url) {
    return typeof url === 'string' && /\/aweme\/|\/feed\/|\/detail\//i.test(url);
  }

  function inspectFetchResponse(url, response) {
    if (!isInterestingUrl(url) || !response) return;
    const contentType = response.headers?.get?.('content-type') || '';
    if (!contentType.includes('json')) return;
    response.clone().json().then(harvest).catch(() => {});
  }

  const originalFetch = window.fetch;
  if (typeof originalFetch === 'function') {
    window.fetch = function (...args) {
      const input = args[0];
      const url = typeof input === 'string' ? input : (input && input.url) || '';
      const promise = originalFetch.apply(this, args);
      promise.then((response) => {
        try {
          inspectFetchResponse(url, response);
        } catch (_) {}
        return response;
      }).catch(() => {});
      return promise;
    };
  }

  const originalOpen = XMLHttpRequest.prototype.open;
  const originalSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    this.__douyinDeskUrl = String(url || '');
    return originalOpen.call(this, method, url, ...rest);
  };
  XMLHttpRequest.prototype.send = function (...args) {
    this.addEventListener('load', () => {
      try {
        const url = this.__douyinDeskUrl || '';
        if (!isInterestingUrl(url)) return;
        const contentType = this.getResponseHeader('content-type') || '';
        if (!contentType.includes('json')) return;
        if (this.responseType === 'json') {
          harvest(this.response);
        } else if (!this.responseType || this.responseType === 'text') {
          const text = this.responseText;
          if (text) harvest(JSON.parse(text));
        }
      } catch (_) {}
    });
    return originalSend.apply(this, args);
  };

  function idFromUrl() {
    const href = location.href;
    let match = href.match(/[?&]modal_id=(\d+)/);
    if (match) return match[1];
    match = href.match(/\/(?:video|note)\/(\d+)/);
    if (match) return match[1];
    match = href.match(/[?&]vid=(\d+)/);
    if (match) return match[1];
    return null;
  }

  function activeVideoId() {
    const videos = Array.from(document.querySelectorAll('video'));
    const scored = [];
    for (const video of videos) {
      const rect = video.getBoundingClientRect();
      const visible = rect.width > 80 && rect.height > 80 &&
        rect.bottom > 0 && rect.top < window.innerHeight &&
        rect.right > 0 && rect.left < window.innerWidth;
      if (!visible) continue;
      scored.push({
        video,
        area: rect.width * rect.height,
        paused: video.paused,
        duration: Number(video.duration),
      });
    }
    scored.sort((a, b) => (Number(a.paused) - Number(b.paused)) || (b.area - a.area));

    // Only the foreground player is eligible, never a nearby recommendation.
    for (const active of scored.slice(0, 1)) {
      const cardId = active.video.closest?.('[data-aweme-id]')?.getAttribute('data-aweme-id');
      if (cardId) return cardId;
      const duration = active.duration;
      if (!Number.isFinite(duration) || duration <= 0) continue;
      let matches = Array.from(items.values()).filter((item) =>
        item.streams.length && Math.abs(item.duration / 1000 - duration) < 1.5
      );
      if (!matches.length) continue;
      if (matches.length > 1) {
        const bodyText = active.video.parentElement?.parentElement?.innerText || document.body?.innerText || '';
        matches = matches.map((item) => ({
          item,
          score:
            (item.desc && bodyText.includes(item.desc.slice(0, 16)) ? 2 : 0) +
            (item.author && bodyText.includes(item.author) ? 1 : 0),
          delta: Math.abs(item.duration / 1000 - duration),
        })).sort((a, b) => b.score - a.score || a.delta - b.delta);
        const [first, second] = matches;
        if (first.score === second.score && second.delta - first.delta < 0.05) return null;
        return first.item.id;
      }
      return matches[0].id;
    }

    return null;
  }

  function currentAwemeId() {
    return idFromUrl() || activeVideoId();
  }

  function sleep(ms) {
    return new Promise((resolve) => window.setTimeout(resolve, ms));
  }

  // Direct links can embed the detail in the initial HTML with no detail XHR.
  function readEmbeddedItem(id) {
    const node = document.getElementById('RENDER_DATA') || document.getElementById('__NEXT_DATA__');
    const text = node?.textContent;
    if (!text || text.length > 8_000_000) return;
    try {
      const stack = [JSON.parse(text.startsWith('%') ? decodeURIComponent(text) : text)];
      for (let left = 20000; stack.length && left > 0; left--) {
        const obj = stack.pop();
        if (!obj || typeof obj !== 'object') continue;
        if (String(obj.aweme_id ?? obj.awemeId) === id && obj.video) {
          mergeItem(obj);
          if (items.get(id)?.streams.length) break;
        }
        for (const value of Object.values(obj)) {
          if (value && typeof value === 'object' && stack.length < 20000) stack.push(value);
        }
      }
    } catch (_) {}
  }

  async function resolveCurrentItem() {
    const original = location.href;
    let id = currentAwemeId();
    if (id && !items.get(id)?.streams.length) readEmbeddedItem(id);
    for (let attempt = 0; attempt < 20; attempt++) {
      if (location.href !== original) return null;
      id ||= currentAwemeId();
      const item = items.get(id);
      if (item?.streams.length) return item;
      await sleep(250);
    }
    return location.href === original && id ? items.get(id) || { streams: [] } : null;
  }

  async function downloadCurrent(token) {
    const item = await resolveCurrentItem();
    if (!item) {
      post({ type: 'toast', token, message: '请点开要保存的视频，等开始播放后再下载' });
      return;
    }
    if (!item.streams.length) {
      post({ type: 'toast', token, message: '未找到视频流，请确认作品可播放并刷新重试' });
      return;
    }
    post({
      type: 'download',
      token,
      aweme_id: item.id,
      title: item.desc,
      author: item.author,
      candidates: item.streams,
    });
  }

  window.__douyinDesk = {
    downloadCurrent,
    currentAwemeId,
    debug() {
      return {
        href: location.href,
        installed: true,
        itemCount: items.size,
        currentId: currentAwemeId(),
        items: Array.from(items.values()).slice(-5).map((item) => ({
          id: item.id,
          desc: item.desc.slice(0, 60),
          author: item.author,
          duration: item.duration,
          streams: item.streams.length,
        })),
      };
    },
  };

  // Observe SPA navigation without polling the DOM or sending any account data.
  const reportLocation = () => post({ type: 'location', href: location.href });
  if (window.navigation) {
    window.navigation.addEventListener('currententrychange', reportLocation);
  } else {
    for (const name of ['pushState', 'replaceState']) {
      const original = history[name];
      history[name] = function (...args) {
        const result = original.apply(this, args);
        reportLocation();
        return result;
      };
    }
    window.addEventListener('popstate', reportLocation);
    window.addEventListener('hashchange', reportLocation);
  }
  window.addEventListener('keydown', event => {
    if (event.isTrusted && event.ctrlKey && event.key.toLowerCase() === 'l') {
      event.preventDefault();
      event.stopPropagation();
      post({type: 'address'});
    }
  }, true);
  reportLocation();
})();
