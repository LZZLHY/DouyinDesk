(() => {
  'use strict';

  // Only instrument the top-level Douyin document. Wry also injects
  // initialization scripts into subframes on Windows.
  if (window.top !== window.self) return;
  if (location.protocol !== 'https:' || !/(^|\.)(?:ies)?douyin\.com$/i.test(location.hostname)) return;
  if (window.__douyinDeskInstalled) return;
  window.__douyinDeskInstalled = true;

  const items = new Map();
  const MAX_ITEMS = 180;
  const MAX_URL_CHARS = 4 * 1024 * 1024;
  let cachedChars = 0;
  const urlIndex = new Map();
  function unlink(item) {
    if (!item) return;
    cachedChars -= item.cost;
    for (const stream of item.streams) {
      for (const url of stream.urls) {
        const ids = urlIndex.get(url);
        if (ids) { ids.delete(item.id); if (!ids.size) urlIndex.delete(url); }
      }
    }
    items.delete(item.id);
  }

  function remember(item) {
    let cost = 0;
    for (const stream of item.streams) {
      for (const url of stream.urls) {
        cost += url.length;
        let ids = urlIndex.get(url);
        if (!ids) { ids = new Set(); urlIndex.set(url, ids); }
        ids.add(item.id);
      }
    }
    for (const urls of item.images) for (const url of urls) cost += url.length;
    for (const url of item.cover) cost += url.length;
    item.cost = cost;
    cachedChars += cost;
    items.set(item.id, item);
    while (items.size > MAX_ITEMS || cachedChars > MAX_URL_CHARS) {
      const order = items.values();
      let oldest = order.next().value;
      if (oldest?.id === activeKey && items.size > 1) oldest = order.next().value;
      if (!oldest) break;
      unlink(oldest);
    }
  }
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
    const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
    if (!rawPost(text)) {
      pendingMessages.push(text);
      if (pendingMessages.length > 4) pendingMessages.shift();
      if (!flushTimer) {
        flushTimer = window.setTimeout(flushMessages, 120);
      }
    }
  }

  // Keep all clipboard, file and queue actions in the native process.
  // Passive observations carry a small summary and never initiate a download.
  const MAX_IMAGES = 60;
  const MAX_OUTPUT = 1_800_000;
  const isId = id => /^\d{1,32}$/.test(id) && id !== '0';
  const activeSelector = '[data-e2e="feed-active-video"]';
  const idAttributes = ['data-e2e-vid', 'data-aweme-id', 'data-e2e-aweme-id', 'data-awemeid', 'data-video-id'];
  const playerSelector = idAttributes.map(name => '[' + name + ']').join(',');
  const cardSelector = activeSelector + ',[data-e2e="feed-video"],[data-e2e="video-detail"]';
  let revision = 0;
  let observationTimer = 0;
  let lastPreview = '';
  let lastObserved;
  let lastPlayerVisible = false;
  let activeKey = null;
  let observedHref = '';
  let lastEmbedded = null;
  let lastEmbeddedId = '';

  function clip(value, max) {
    if (typeof value !== 'string') return '';
    const part = value.slice(0, max).replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f]/g, ' ');
    return /[\ud800-\udbff]$/.test(part) ? part.slice(0, -1) : part;
  }

  function positive(value, max = Number.MAX_SAFE_INTEGER) {
    const n = Number(value);
    return Number.isSafeInteger(n) && n > 0 && n <= max ? n : undefined;
  }

  function urlsOf(address) {
    const list = address?.url_list ?? address?.urlList ?? address?.src ?? address;
    const urls = [];
    for (const entry of Array.isArray(list) ? list : [list]) {
      const raw = typeof entry === 'string' ? entry : entry?.src ?? entry?.url;
      const value = typeof raw === 'string' && raw.startsWith('//') ? 'https:' + raw : raw;
      if (typeof value === 'string' && value.startsWith('https://') &&
          value.length <= 4096 && !urls.includes(value)) urls.push(value);
      if (urls.length === 5) break;
    }
    return urls;
  }

  function codecFrom(text) {
    if (/av01|av1\b/i.test(text)) return 'av1';
    if (/hev1|hvc1|hevc|bytevc1|h265/i.test(text)) return 'hevc';
    if (/avc1?|h264/i.test(text)) return 'avc';
  }

  function mergeStreams(fresh, previous = []) {
    const result = [];
    const lookup = new Map();
    // Prefer fresh URLs and fields. Complementary metadata and alternate hosts
    // survive partial detail/feed responses. Never mix DASH and muxed entries.
    for (const candidate of [...fresh, ...previous]) {
      const kind = candidate.format === 'dash' ? 'd' : 'm';
      let existing;
      for (const url of candidate.urls) {
        const seen = lookup.get(kind + url);
        if (!seen) continue;
        if (['width', 'height', 'codec'].some(field => seen[field] && candidate[field] &&
            seen[field] !== candidate[field])) continue;
        existing = seen;
        break;
      }
      if (existing) {
        for (const key of ['width','height','size','bitrate','fps','codec','label','format']) {
          if (!existing[key] && candidate[key]) existing[key] = candidate[key];
        }
        if (existing.has_audio === undefined) existing.has_audio = candidate.has_audio;
        for (const u of candidate.urls) {
          if (existing.urls.length >= 5) break;
          if (!existing.urls.includes(u)) existing.urls.push(u);
        }
        for (const u of existing.urls) lookup.set(kind + u, existing);
      } else if (result.length < MAX_CANDIDATES) {
        const stream = { ...candidate, urls: candidate.urls.slice(0, 5) };
        result.push(stream);
        for (const url of stream.urls) lookup.set(kind + url, stream);
      }
    }
    return result;
  }

  function extractStreams(video) {
    const candidates = [];
    function add(address, meta = {}, main = false) {
      if (!address) return;
      const urls = urlsOf(address);
      if (!urls.length) return;
      // A smaller variant can have no dimensions. Never invent a full-size
      // resolution for a variant in bit_rate from the outer video object.
      const w = positive(address.width, 32768) || positive(meta.width, 32768);
      const h = positive(address.height, 32768) || positive(meta.height, 32768);
      const inherit = main && !w && !h;
      const fps = Number(meta.fps ?? meta.frame_rate ?? meta.frameRate ?? address.fps ??
        (main ? video.fps : 0));
      const audio = meta.has_audio ?? meta.hasAudio ?? address.has_audio ?? video.has_audio;
      const format = clip(meta.format || address.format || '', 16).toLowerCase();
      const dash = format.includes('dash') || urls.every(url => /\/play\/dash/i.test(url));
      const codec = codecFrom(meta.codec || meta.codec_type || meta.codecType || '') ||
        (Number(meta.is_bytevc1 ?? meta.isBytevc1) === 1 ? 'hevc' : undefined) ||
        codecFrom(urls[0]) || (main && Number(video.is_h265) === 1 ? 'hevc' : undefined);
      candidates.push({
        urls: dash ? urls : urls.filter(u => !/\/play\/dash/i.test(u)),
        width: w || (inherit ? positive(video.width, 32768) : undefined),
        height: h || (inherit ? positive(video.height, 32768) : undefined),
        bitrate: positive(meta.bit_rate ?? meta.bitRate ?? meta.bitrate),
        size: positive(address.data_size ?? address.dataSize ?? meta.data_size ?? meta.dataSize),
        fps: fps > 0 && fps <= 480 ? Math.round(fps * 1000) / 1000 : undefined,
        has_audio: [true, false, 0, 1].includes(audio) ? Boolean(audio) : undefined,
        codec, label: clip(meta.gear_name || meta.gearName || '', 80),
        format: dash ? 'dash' : format,
      });
    }
    const rates = video.bit_rate ?? video.bitRateList ?? video.bitRate;
    for (const entry of Array.isArray(rates) ? rates.slice(0, MAX_CANDIDATES) : []) {
      if (entry && typeof entry === 'object') add(entry.play_addr ?? entry.playAddr ?? entry, entry);
    }
    add(video.play_addr_h264 ?? video.playAddrH264, { codec: 'avc' }, true);
    add(video.play_addr_265 ?? video.playAddr265, { codec: 'hevc' }, true);
    add(video.play_addr ?? video.playAddr, {}, true);
    return candidates.length < 2 ? candidates : mergeStreams(candidates);
  }

  function normalizedText(text) {
    return text.normalize('NFKC').toLowerCase().replace(/[\s\p{P}\u200b-\u200f\ufeff]/gu, '');
  }

  function normalize(aweme, playerSeconds) {
    if (!aweme || typeof aweme !== 'object') return null;
    const raw = aweme.aweme_id ?? aweme.awemeId;
    if (typeof raw === 'number' && !Number.isSafeInteger(raw)) return null;
    const id = String(raw);
    if (!isId(id)) return null;
    const video = aweme.video || {};
    const rawDuration = Number(video.duration ?? aweme.duration);
    // Player props can be in seconds. Only convert when corroborated by
    // the foreground video, never by guessing from the size of the number.
    const duration = positive(video.duration_ms ?? video.durationMs, 86400000) ||
      positive(Math.round(rawDuration * (Math.abs(rawDuration - playerSeconds) <= 0.55 ? 1000 : 1)), 86400000) || 0;
    const photos = [aweme.images, aweme.imagePostInfo?.images, aweme.image_post_info?.images]
      .find(list => Array.isArray(list) && list.length);
    const gallery = Array.isArray(photos) && photos.length > 0;
    const images = gallery ? photos.slice(0, MAX_IMAGES).map(im =>
      urlsOf(im?.display_image ?? im?.displayImage ?? im)) : [];
    return {
      id, desc: clip(aweme.desc || '', 500),
      author: clip(aweme.author?.nickname || '', 100),
      duration,
      published: positive(aweme.create_time ?? aweme.createTime),
      cover: [video.origin_cover, video.originCover, video.cover, images[0]]
        .map(urlsOf).find(list => list.length)?.slice(0, 3) || [],
      streams: gallery ? [] : extractStreams(video),
      images, gallery, missing: gallery && (photos.length > MAX_IMAGES || images.some(a => !a.length)),
    };
  }

  function mergeItem(aweme, playerSeconds) {
    const item = normalize(aweme, playerSeconds);
    if (!item) return;
    const old = items.get(item.id);
    // Metadata-only entries from a recommendation response cannot erase a
    // usable detail or turn a complete gallery into a truncated subset.
    if (old) {
      item.desc ||= old.desc;
      item.author ||= old.author;
      item.duration ||= old.duration;
      item.published ||= old.published;
      if (!item.cover.length) item.cover = old.cover;
      if (old.gallery && (!item.gallery || (!old.missing && (item.missing || old.images.length > item.images.length)))) {
        item.gallery = true;
        item.missing = old.missing;
        item.images = old.images;
      }
      item.streams = item.gallery ? [] : item.streams.length ? mergeStreams(item.streams, old.streams) : old.streams;
      unlink(old);
    }
    const caption = normalizedText(item.desc.split(/[#＃]/, 1)[0]);
    item.matchTitle = (caption.length >= 6 ? caption : normalizedText(item.desc)).slice(0, 18);
    item.matchAuthor = normalizedText(item.author);
    remember(item);
  }

  function harvest(json) {
    if (!json || typeof json !== 'object') return;
    let count = 0;
    function add(value) {
      const work = value?.aweme_info ?? value?.awemeInfo ?? value;
      if (work && (work.aweme_id || work.awemeId) && count < MAX_ITEMS) {
        mergeItem(work);
        count++;
      }
    }
    for (const container of [json, json.data]) {
      if (!container || typeof container !== 'object') continue;
      add(container.aweme_detail ?? container.awemeDetail ?? container.aweme_info ?? container.awemeInfo);
      const list = Array.isArray(container) ? container :
        container.aweme_list ?? container.awemeList ?? container.item_list ?? container.itemList;
      if (Array.isArray(list)) for (const entry of list.slice(0, MAX_ITEMS - count)) add(entry);
    }
    if (count) observeSoon();
  }

  function isInterestingUrl(url) {
    return typeof url === 'string' && /\/aweme\/|\/feed\/|\/detail\//i.test(url);
  }

  function inspectFetchResponse(url, response) {
    if (!response || response.ok === false || !isInterestingUrl(url)) return;
    const type = response.headers?.get?.('content-type') || '';
    if (!/json/i.test(type) || Number(response.headers?.get?.('content-length')) > 8_000_000) return;
    readJson(response.clone()).then(harvest).catch(() => {});
  }

  async function readJson(response) {
    if (!response.body?.getReader || typeof TextDecoder === 'undefined') return response.json();
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    const chunks = [];
    let bytes = 0;
    // A chunked response may not declare its length. Bound the cloned branch;
    // cancellation deliberately does not wait for the site's branch to finish.
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        bytes += value.byteLength;
        if (bytes > 8_000_000 || chunks.length >= 8192) {
          reader.cancel().catch(() => {});
          return null;
        }
        chunks.push(decoder.decode(value, {stream:true}));
      }
      chunks.push(decoder.decode());
      return JSON.parse(chunks.join(''));
    } finally {
      reader.releaseLock();
    }
  }

  const originalFetch = window.fetch;
  if (typeof originalFetch === 'function') {
    window.fetch = function (...args) {
      const input = args[0];
      const url = typeof input === 'string' ? input : input?.url || input?.href || '';
      const promise = originalFetch.apply(this, args);
      if (isInterestingUrl(url)) promise.then(r => inspectFetchResponse(url, r)).catch(() => {});
      return promise;
    };
  }

  const originalOpen = XMLHttpRequest.prototype.open;
  const originalSend = XMLHttpRequest.prototype.send;
  const watched = new WeakSet();
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    if (isInterestingUrl(String(url || ''))) watched.add(this);
    else watched.delete(this);
    return originalOpen.call(this, method, url, ...rest);
  };
  const listening = new WeakSet();
  XMLHttpRequest.prototype.send = function (...args) {
    if (watched.has(this) && !listening.has(this)) {
      listening.add(this);
      this.addEventListener('load', () => {
        try {
          if (!watched.has(this) || !/json/i.test(this.getResponseHeader('content-type') || '')) return;
          if (this.responseType === 'json') harvest(this.response);
          else if (!this.responseType || this.responseType === 'text') {
            const text = this.responseText;
            if (text && text.length <= 8_000_000) harvest(JSON.parse(text));
          }
        } catch (_) {}
      });
    }
    return originalSend.apply(this, args);
  };

  function idFromUrl() {
    if (!location.search && location.pathname === '/') return null;
    const match = location.search.match(/[?&]modal_id=(\d{1,32})(?:&|$)/) ||
      location.pathname.match(/^\/(?:share\/)?(?:video|note)\/(\d{1,32})(?:\/|$)/) ||
      location.search.match(/[?&]vid=(\d{1,32})(?:&|$)/);
    return match && isId(match[1]) ? match[1] : null;
  }

  function visibleArea(node) {
    if (!node?.getBoundingClientRect) return 0;
    const r = node.getBoundingClientRect();
    const w = Math.min(window.innerWidth, r.right) - Math.max(0, r.left);
    const h = Math.min(window.innerHeight, r.bottom) - Math.max(0, r.top);
    const min = Math.min(window.innerWidth * window.innerHeight, r.width * r.height) * 0.20;
    if (w < 80 || h < 80 || w * h < min) return 0;
    if (node.checkVisibility && !node.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return 0;
    return w * h;
  }

  function activeCard(node) {
    const card = node?.closest?.(activeSelector) || node;
    return card?.getAttribute?.('data-e2e') === 'feed-active-video' ? card : null;
  }

  function foreground() {
    let first, second, visible;
    for (const video of document.querySelectorAll('video')) {
      const area = visibleArea(video);
      if (!area) continue;
      const score = area * (video.paused ? 1 : 1.12);
      const row = { video, score, area };
      if (first) (visible ||= [first]).push(row);
      if (!first || score > first.score) { second = first; first = row; }
      else if (!second || score > second.score) second = row;
    }
    if (!first) {
      // A photo slide may have only a hidden soundtrack player.
      const cards = [...document.querySelectorAll(activeSelector)]
        .filter(card => activeCard(card) === card && visibleArea(card));
      return cards.length === 1 ? cards[0] : null;
    }
    if (visible) {
      const largest = Math.max(...visible.map(row => row.area));
      const active = visible.filter(row => row.area >= largest * 0.95 && activeCard(row.video));
      if (active.length === 1) return active[0].video;
      if (active.length > 1) return null;
    }
    if (second && second.score >= first.score * 0.95) return null;
    return first.video;
  }

  function sourceId(src) {
    if (typeof src !== 'string' || !src.startsWith('https://')) return null;
    const ids = urlIndex.get(src);
    const indexed = ids?.size === 1 ? ids.values().next().value : null;
    if (!src.includes('__vid=')) return indexed;
    try {
      const url = new URL(src);
      if (!/(^|\.)(douyin\.com|douyinvod\.com|douyincdn\.com)$/i.test(url.hostname) ||
          url.username || url.password || url.port) return indexed;
      const id = url.searchParams.get('__vid');
      if (!isId(id)) return indexed;
      return indexed && indexed !== id ? false : id;
    } catch (_) { return indexed; }
  }

  // false is contradictory evidence during a swipe. Do not fall through
  // to caption matching, a stale modal URL, or the first prefetched entry.
  function evidence(video) {
    if (!video) return null;
    const src = video.currentSrc || video.src;
    let id = sourceId(src);
    const accept = value => {
      if (value === false || (value && isId(value) && id && value !== id)) id = false;
      else if (id !== false && value && isId(value)) id = value;
    };
    const container = video.closest?.(playerSelector);
    const active = activeCard(video);
    if (!container && !active && src?.startsWith('https://')) return id;
    for (const card of active && container !== active ? [container, active] : [container]) {
      if (!card) continue;
      for (const key of idAttributes) accept(card.getAttribute?.(key));
    }
    if (active) accept(String(active.className || '').match(/(?:^|\s)video_(\d{1,32})(?:\s|$)/)?.[1]);
    if (!src || src.startsWith('blob:')) {
      for (const source of Array.from(video.querySelectorAll?.('source') || []).slice(0, 8)) {
        accept(sourceId(source.src));
      }
    }
    if (id === null && active) {
      // A card may receive its public props before its DOM attributes.
      // Only use a work attached to this exact slide, never sibling lists.
      for (const key of Object.keys(active)) {
        const props = key.startsWith('__reactProps$') ? active[key] :
          key.startsWith('__reactFiber$') ? active[key]?.memoizedProps : null;
        if (!props) continue;
        for (const work of [props.awemeInfo, props.aweme, props.awemeDetail]) {
          const raw = work?.awemeId ?? work?.aweme_id;
          if (typeof raw === 'string' && (work.video || work.images || work.imagePostInfo))
            accept(raw);
        }
      }
    }
    return id;
  }

  function identify(video) {
    const exact = evidence(video);
    if (exact !== null || !video) return exact || null;
    const seconds = Number(video.duration);
    if (!Number.isFinite(seconds) || seconds <= 0) return null;
    const parent = activeCard(video) || video.closest?.(cardSelector) || video.parentElement?.parentElement;
    if (!parent || parent === document.body || parent === document.documentElement ||
        parent.querySelectorAll?.('video').length > 1) return null;
    // Bullet comments and controls can surround the caption. Prefer the
    // two local labels so page-wide text and unrelated cards cannot match.
    const caption = parent.querySelector?.('[data-e2e="video-desc"],[data-e2e="feed-video-desc"]');
    const author = parent.querySelector?.('[data-e2e="video-author"],[data-e2e="feed-video-author"]');
    const text = normalizedText(clip(caption && author ?
      caption.textContent + ' ' + author.textContent : parent.textContent || parent.innerText || '', 4096));
    if (!text) return null;
    let match = null;
    for (const item of items.values()) {
      if (!item.streams.length || Math.abs(item.duration / 1000 - seconds) > 0.55) continue;
      if (item.matchTitle.length >= 4 && text.includes(item.matchTitle) &&
          item.matchAuthor && text.includes(item.matchAuthor)) {
        if (match) return null;
        match = item.id;
      }
    }
    return match;
  }

  function currentAwemeId(player = foreground()) {
    const explicit = idFromUrl();
    if (explicit && items.get(explicit)?.gallery) return explicit;
    if (!explicit) return identify(player);
    const card = evidence(player);
    return card !== null && card !== explicit ? null : explicit;
  }

  // First-paint recommendations may be rendered before an API response is
  // observable. Inspect only matching work props near this player. Never
  // traverse application state, unrelated feed lists or account objects.
  function readCardItem(player, id) {
    if (!player || !id) return;
    const scope = activeCard(player) || player.closest?.(cardSelector);
    const seen = new Set();
    function inspect(props) {
      if (!props || typeof props !== 'object' || seen.has(props)) return false;
      seen.add(props);
      for (const work of [props.awemeInfo, props.aweme, props.awemeDetail, props.itemData,
                          props.data?.awemeInfo, props.data, props.item, props]) {
        if (String(work?.awemeId ?? work?.aweme_id) !== id ||
            !(work.video || work.images || work.imagePostInfo || work.image_post_info)) continue;
        mergeItem(work, Number(player.duration));
        if (complete(items.get(id))) return true;
      }
      return false;
    }
    try {
      const nodes = scope ? [scope] : [];
      for (let node = player; node && node !== scope && node !== document.body &&
          node !== document.documentElement && nodes.length < 10; node = node.parentElement) nodes.push(node);
      const visited = new Set();
      for (const node of nodes) {
        for (const key of Object.keys(node)) {
          if (key.startsWith('__reactProps$') && inspect(node[key])) return;
          if (!key.startsWith('__reactFiber$')) continue;
          for (let fiber = node[key]; fiber && !visited.has(fiber) && visited.size < 32; fiber = fiber.return) {
            visited.add(fiber);
            if (inspect(fiber.memoizedProps)) return;
          }
        }
      }
    } catch (_) { /* optional rendering metadata, never required for normal feed responses */ }
  }

  function readEmbeddedItem(id) {
    const node = document.getElementById('RENDER_DATA') || document.getElementById('__NEXT_DATA__');
    if (!node || (node === lastEmbedded && lastEmbeddedId === id)) return;
    const text = node.textContent?.trim();
    if (!text || text.length > 8_000_000) return;
    lastEmbedded = node;
    lastEmbeddedId = id;
    try {
      const stack = [JSON.parse(text.startsWith('%') ? decodeURIComponent(text) : text)];
      for (let left = 20000; stack.length && left > 0; left--) {
        const obj = stack.pop();
        if (!obj || typeof obj !== 'object') continue;
        if (String(obj.aweme_id ?? obj.awemeId) === id && (obj.video || obj.images || obj.imagePostInfo || obj.image_post_info)) {
          mergeItem(obj);
          if (ready(items.get(id))) break;
        }
        for (const value of Object.values(obj)) {
          if (value && typeof value === 'object' && stack.length < 20000) stack.push(value);
        }
      }
    } catch (_) {}
  }

  function ready(item) {
    return !!item && (item.gallery ? !item.missing : item.streams.length > 0);
  }

  function complete(item) {
    return ready(item) && (item.gallery || item.streams.some(s => s.format !== 'dash'));
  }

  function workFor(id, player) {
    if (!id) return;
    const cached = items.get(id);
    if (complete(cached)) return cached;
    readCardItem(player, id);
    if (!complete(items.get(id))) readEmbeddedItem(id);
    return items.get(id);
  }

  function summary(item) {
    return {
      aweme_id: item.id, title: item.desc, author: item.author, duration: item.duration,
      published: item.published, cover: item.cover, image_count: item.images.length,
    };
  }

  function observeSoon() {
    if (observationTimer || !window.requestAnimationFrame || document.hidden) return;
    observationTimer = window.setTimeout(() => {
      observationTimer = 0;
      if (document.hidden) return;
      const player = foreground();
      const id = currentAwemeId(player);
      const item = workFor(id, player);
      const visible = !!player;
      if (observedHref === location.href && id === activeKey && item === lastObserved &&
          lastPlayerVisible === visible) return;
      lastPlayerVisible = visible;
      activeKey = id;
      observedHref = location.href;
      lastObserved = item;
      const needsDetail = !!id && !idFromUrl() && !complete(item);
      const payload = ready(item) || needsDetail ? {
        ...(item ? summary(item) : { aweme_id: id }),
        needs_detail: needsDetail,
        variants: (item?.streams || []).filter(s => s.format !== 'dash').map(({ urls, ...meta }) => meta),
      } : null;
      const key = payload ? JSON.stringify(payload) : String(visible);
      if (key === lastPreview) return;
      lastPreview = key;
      post({ type: 'preview', href: location.href, item: payload, player_visible: visible });
    }, 180);
  }

  const sleep = ms => new Promise(resolve => window.setTimeout(resolve, ms));
  async function resolveCurrentItem(expected) {
    const initial = revision;
    const original = location.href;
    const byUrl = idFromUrl();
    const player = foreground();
    if (!byUrl && !player) return null;
    const src = player?.currentSrc || player?.src;
    let id = currentAwemeId(player);
    if (!id && evidence(player) === false) return null;
    for (let attempt = 0; attempt <= 20; attempt++) {
      if (location.href !== original || revision !== initial) return null;
      const current = attempt ? foreground() : player;
      if (!byUrl && (current !== player || (src && src !== (current.currentSrc || current.src)))) return null;
      if (attempt) {
        const detected = currentAwemeId(current);
        if (id && detected !== id) return null;
        id ||= detected;
      }
      if ((byUrl && id !== byUrl) || (expected && id && id !== expected)) return null;
      const item = workFor(id, current);
      if (complete(item)) {
        if (item !== lastObserved) observeSoon();
        return item;
      }
      // Only a user click can request the canonical detail. Wait briefly
      // for delayed feed data, then let native code pin and recheck the ID.
      if (!byUrl && id && attempt >= 5 && evidence(current) === id) {
        return { detail: true, id, photos: !!item?.gallery, href: original };
      }
      if (attempt < 20) await sleep(250);
    }
    return id ? items.get(id) || { streams: [] } : null;
  }

  async function downloadCurrent(token, expected = '') {
    let item;
    try { item = await resolveCurrentItem(expected); } catch (_) {}
    if (!item) {
      observeSoon();
      post({ type: 'toast', token, message: '暂时无法确认作品。请等画面停稳，或复制分享链接到地址栏' });
      return;
    }
    if (item.detail) {
      post({type: 'detail', token, href: item.href, aweme_id: item.id, photos: item.photos});
      return;
    }
    if (!ready(item)) {
      post({ type: 'toast', token, message: item.missing ?
        '图集地址不完整或超过 60 张，请刷新作品后重试' : '未找到可用资源，请确认作品可以正常播放并刷新重试' });
      return;
    }
    const message = { type: 'download', token, ...summary(item), candidates: item.streams, images: item.images };
    const text = JSON.stringify(message);
    if (text.length > MAX_OUTPUT) {
      post({type: 'toast', token, message: '作品信息过大，请打开单个作品重试'});
      return;
    }
    post(text);
  }

  Object.defineProperty(window, '__douyinDesk', { value: Object.freeze({
    downloadCurrent, currentAwemeId, refreshPreview() { lastPreview = ''; observedHref = ''; observeSoon(); },
  }) });

  let reportedHref = '';
  function reportLocation() {
    if (reportedHref === location.href) { observeSoon(); return; }
    reportedHref = location.href;
    revision++;
    activeKey = null;
    observedHref = '';
    lastObserved = undefined;
    lastPreview = '';
    post({ type: 'location', href: location.href });
    observeSoon();
  }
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
  let cardObserver;
  function watchCardChanges() {
    if (cardObserver || !window.MutationObserver || !document.documentElement) return;
    cardObserver = new window.MutationObserver(changes => {
      if (changes.some(c => c.attributeName !== 'data-e2e' ||
          c.oldValue === 'feed-active-video' || activeCard(c.target) === c.target)) observeSoon();
    });
    cardObserver.observe(document.documentElement, { subtree: true, attributes: true,
      attributeOldValue: true, attributeFilter: ['data-e2e', ...idAttributes] });
  }
  watchCardChanges();
  window.addEventListener('DOMContentLoaded', () => { watchCardChanges(); observeSoon(); }, {once:true});
  for (const event of ['playing', 'pause', 'loadedmetadata', 'loadeddata', 'durationchange', 'seeked',
      'emptied', 'visibilitychange', 'resize', 'scrollend', 'pageshow']) {
    window.addEventListener(event, observeSoon, { capture: true, passive: true });
  }
  // Chromium sends real keyboard events to the focused document. Do not
  // expose clipboard, file, or download commands on the page IPC channel.
  window.addEventListener('keydown', event => {
    if (!event.isTrusted || event.repeat || event.isComposing || event.metaKey) return;
    const key = event.key.toLowerCase();
    const editing = event.target?.closest?.('input,textarea,select,[contenteditable]:not([contenteditable="false"]),[role="textbox"]');
    if (event.ctrlKey && key === 'l' && !event.altKey) {
      event.preventDefault(); event.stopPropagation(); post({type:'address'});
    } else if (!editing && event.ctrlKey && !event.altKey && ['j', ','].includes(key)) {
      event.preventDefault(); event.stopPropagation(); post({type:'panel', key});
    }
  }, true);
  reportLocation();
})();
