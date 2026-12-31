/* Basalt 站点脚本：实时 RPC 数据、浏览器、工具函数。无第三方依赖。 */
(function () {
  'use strict';
  var RPC = 'https://rpc.basaltpq.com';
  /* 中英双语界面文案：英文页面（html lang="en"）自动切换 */
  var EN = (document.documentElement.lang || '').toLowerCase().indexOf('en') === 0;
  function T(zh, en) { return EN ? en : zh; }

  /* ---------------- 基础 ---------------- */
  /* RPC 超时 + 失败指数退避：公共节点短暂不可用时避免每几秒打一次，
     恢复后立即清零；页面切到后台时暂停轮询，回到前台再补一次。 */
  var RPC_TIMEOUT = 8000;
  var rpcSeq = 1;
  var rpcFailures = 0;
  var rpcCooldownUntil = 0;
  var polls = [];
  function allowRpcNow() { rpcCooldownUntil = 0; }
  function poll(fn, ms) {
    polls.push(fn);
    setInterval(function () { if (!document.hidden) fn(); }, ms);
  }
  document.addEventListener('visibilitychange', function () {
    if (!document.hidden) {
      allowRpcNow();
      polls.forEach(function (fn) { try { fn(); } catch (e) {} });
    }
  });
  function rpc(method, params, timeout) {
    if (Date.now() < rpcCooldownUntil) {
      return Promise.reject(new Error('RPC cooling down'));
    }
    var ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    var timer = ctrl ? setTimeout(function () { ctrl.abort(); }, timeout || RPC_TIMEOUT) : null;
    var init = {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: rpcSeq++, jsonrpc: '2.0', method: method, params: params || [] })
    };
    if (ctrl) init.signal = ctrl.signal;
    return fetch(RPC, init).then(function (r) {
      if (!r.ok) throw new Error('HTTP ' + r.status);
      return r.json();
    }).then(function (j) {
      if (j.error) throw new Error(j.error.message || JSON.stringify(j.error));
      rpcFailures = 0;
      rpcCooldownUntil = 0;
      return j.result;
    }).catch(function (e) {
      rpcFailures++;
      rpcCooldownUntil = Date.now() + Math.min(60000, 1000 * Math.pow(2, Math.min(rpcFailures - 1, 6)));
      throw e;
    }).finally(function () {
      if (timer) clearTimeout(timer);
    });
  }
  function hexToBytes(h) {
    h = h.replace(/^0x/, '');
    var a = new Uint8Array(h.length / 2);
    for (var i = 0; i < a.length; i++) a[i] = parseInt(h.substr(i * 2, 2), 16);
    return a;
  }
  function bytesToHex(b) {
    var s = '';
    for (var i = 0; i < b.length; i++) s += (b[i] < 16 ? '0' : '') + b[i].toString(16);
    return s;
  }
  function u128le(b, off) {
    var v = 0n;
    for (var i = 15; i >= 0; i--) v = (v << 8n) | BigInt(b[off + i] === undefined ? 0 : b[off + i]);
    return v;
  }
  var UNIT = 1000000000000n;
  function fmt(v, dec) {
    if (dec === undefined) dec = 2;
    var s = v.toString().padStart(13, '0');
    var i = s.slice(0, s.length - 12), f = s.slice(s.length - 12).replace(/0+$/, '').slice(0, dec);
    return i.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (f ? '.' + f : '');
  }
  function short(s, n) { n = n || 6; return s.length > n * 2 + 2 ? s.slice(0, n) + '…' + s.slice(-n) : s; }
  function age(ms) {
    var d = Math.max(0, Math.round((Date.now() - ms) / 1000));
    if (d < 60) return EN ? (d + 's ago') : (d + ' 秒前');
    if (d < 3600) return EN ? (Math.floor(d / 60) + 'm ago') : (Math.floor(d / 60) + ' 分钟前');
    if (d < 86400) return EN ? (Math.floor(d / 3600) + 'h ago') : (Math.floor(d / 3600) + ' 小时前');
    return EN ? (Math.floor(d / 86400) + 'd ago') : (Math.floor(d / 86400) + ' 天前');
  }
  function $(id) { return document.getElementById(id); }
  function setText(sel, txt) { document.querySelectorAll(sel).forEach(function (e) { e.textContent = txt; }); }

  /* ---------------- blake2b（RFC 7693，64 位字，支持可变输出长度） ---------------- */
  var blake2b = (function () {
    var MASK = (1n << 64n) - 1n;
    var IV = [
      0x6a09e667f3bcc908n, 0xbb67ae8584caa73bn, 0x3c6ef372fe94f82bn, 0xa54ff53a5f1d36f1n,
      0x510e527fade682d1n, 0x9b05688c2b3e6c1fn, 0x1f83d9abfb41bd6bn, 0x5be0cd19137e2179n
    ];
    var SIGMA = [
      [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
      [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
      [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
      [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
      [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
      [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
      [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
      [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
      [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
      [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0]
    ];
    function rotr(x, n) { return ((x >> n) | (x << (64n - n))) & MASK; }
    function G(v, a, b, c, d, x, y) {
      v[a] = (v[a] + v[b] + x) & MASK; v[d] = rotr(v[d] ^ v[a], 32n);
      v[c] = (v[c] + v[d]) & MASK; v[b] = rotr(v[b] ^ v[c], 24n);
      v[a] = (v[a] + v[b] + y) & MASK; v[d] = rotr(v[d] ^ v[a], 16n);
      v[c] = (v[c] + v[d]) & MASK; v[b] = rotr(v[b] ^ v[c], 63n);
    }
    function le64(b, off) {
      var v = 0n;
      for (var i = 7; i >= 0; i--) v = (v << 8n) | BigInt(b[off + i]);
      return v;
    }
    function compress(h, block, off, t0, t1, last) {
      var v = new Array(16), m = new Array(16), i, r, s;
      for (i = 0; i < 8; i++) { v[i] = h[i]; v[i + 8] = IV[i]; }
      v[12] ^= t0; v[13] ^= t1; if (last) v[14] = (~v[14]) & MASK;
      for (i = 0; i < 16; i++) m[i] = le64(block, off + i * 8);
      for (r = 0; r < 12; r++) {
        s = SIGMA[r % 10];
        G(v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        G(v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        G(v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        G(v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        G(v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        G(v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        G(v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        G(v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
      }
      for (i = 0; i < 8; i++) h[i] = (h[i] ^ v[i] ^ v[i + 8]) & MASK;
    }
    return function (data, outLen) {
      if (!(data instanceof Uint8Array)) data = new Uint8Array(data);
      var h = IV.slice();
      h[0] ^= 0x01010000n ^ BigInt(outLen);
      var t0 = 0n, t1 = 0n, pos = 0, rem, block = new Uint8Array(128), lo, i;
      while (data.length - pos > 128) {
        lo = t0; t0 = (t0 + 128n) & MASK; if (t0 < lo) t1++;
        compress(h, data, pos, t0, t1, false);
        pos += 128;
      }
      rem = data.length - pos;
      block.set(data.subarray(pos));
      lo = t0; t0 = (t0 + BigInt(rem)) & MASK; if (t0 < lo) t1++;
      compress(h, block, 0, t0, t1, true);
      var out = new Uint8Array(outLen);
      for (i = 0; i < outLen; i++) out[i] = Number((h[i >> 3] >> BigInt((i & 7) * 8)) & 0xffn);
      return out;
    };
  })();

  /* ---------------- base58 + SS58 ---------------- */
  var B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
  function b58decode(str) {
    var bytes = [0], i, j, carry;
    for (i = 0; i < str.length; i++) {
      var c = B58.indexOf(str[i]);
      if (c < 0) throw new Error(T('不是合法的 SS58 地址', 'Not a valid SS58 address'));
      carry = c;
      for (j = 0; j < bytes.length; j++) { carry += bytes[j] * 58; bytes[j] = carry & 0xff; carry >>= 8; }
      while (carry > 0) { bytes.push(carry & 0xff); carry >>= 8; }
    }
    for (i = 0; i < str.length && str[i] === '1'; i++) bytes.push(0);
    return new Uint8Array(bytes.reverse());
  }
  function ss58Decode(addr) {
    var d = b58decode(addr);
    var preLen, prefix;
    if (d[0] & 0x40) {
      preLen = 2;
      prefix = ((d[0] & 0x3f) << 2) | ((d[1] & 0xc0) >> 6) | ((d[1] & 0x3f) << 8);
    } else {
      preLen = 1;
      prefix = d[0];
    }
    if (d.length !== preLen + 34) throw new Error(T('SS58 长度不对', 'Invalid SS58 length'));
    var payload = d.subarray(0, preLen + 32);
    var pre = new Uint8Array(7 + payload.length);
    pre.set(new TextEncoder().encode('SS58PRE'), 0);
    pre.set(payload, 7);
    var h = blake2b(pre, 64);
    if (h[0] !== d[preLen + 32] || h[1] !== d[preLen + 33]) throw new Error(T('SS58 校验位不对', 'Invalid SS58 checksum'));
    return { prefix: prefix, account: payload.subarray(preLen) };
  }
  function isHex64(s) { return /^0x[0-9a-fA-F]{64}$/.test(s); }
  function normAccount(input) {
    input = (input || '').trim();
    if (isHex64(input)) return { hex: input.slice(2).toLowerCase(), prefix: null };
    var r = ss58Decode(input);
    return { hex: bytesToHex(r.account), prefix: r.prefix };
  }

  /* ---------------- 存储键 ---------------- */
  var K_ACCOUNT = '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';
  var K_TOTAL_ISSUANCE = 'c2261276cc9d1f8598ea4b6a74b15c2f57c875e4cff74148e4628f264b974c80';
  function accountKey(hexNo0x) {
    var acct = hexToBytes(hexNo0x);
    var h = blake2b(acct, 16);
    return '0x' + K_ACCOUNT + bytesToHex(h) + hexNo0x;
  }
  function decodeAccountInfo(hex) {
    if (!hex) return null;
    var b = hexToBytes(hex);
    if (b.length < 80) return null;
    var dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
    return {
      nonce: dv.getUint32(0, true), consumers: dv.getUint32(4, true), providers: dv.getUint32(8, true),
      free: u128le(b, 16), reserved: u128le(b, 32), frozen: u128le(b, 48)
    };
  }

  /* ---------------- 时间戳（从区块第一笔 inherent 解） ---------------- */
  function compactAt(b, i) {
    var m = b[i] & 3;
    if (m === 0) return { v: b[i] >> 2, n: 1 };
    if (m === 1) return { v: ((b[i] >> 2) | (b[i + 1] << 6)) >>> 0, n: 2 };
    if (m === 2) return { v: (b[i] >> 2) | (b[i + 1] << 6) | (b[i + 2] << 14) | (b[i + 3] << 22), n: 4 };
    var n = (b[i] >> 2) + 4, v = 0n;
    for (var k = n - 1; k >= 0; k--) v = (v << 8n) | BigInt(b[i + 1 + k]);
    return { v: v, n: n + 1 };
  }
  function blockTimestampMs(block) {
    try {
      var e = block.extrinsics && block.extrinsics[0];
      if (!e) return null;
      var b = hexToBytes(e);
      var len = compactAt(b, 0);
      var off = len.n;
      // 跳过版本(1) + pallet(1) + call(1)，之后是 compact u64 毫秒时间戳
      var ts = compactAt(b, off + 3);
      var v = Number(ts.v);
      return v > 1e12 && v < 4e12 ? v : null;
    } catch (err) { return null; }
  }

  /* ---------------- 导航高亮 + 复制按钮 ---------------- */
  function initCommon() {
    var path = location.pathname.split('/').pop() || 'index.html';
    document.querySelectorAll('nav.top .links a, .mnav .panel a').forEach(function (a) {
      var h = (a.getAttribute('href') || '').split('/').pop();
      if (h === path) a.classList.add('on');
    });
    document.querySelectorAll('.code').forEach(function (box) {
      if (!box.querySelector('pre')) return;
      var btn = document.createElement('button');
      btn.className = 'cp'; btn.type = 'button'; btn.textContent = T('复制', 'Copy');
      btn.addEventListener('click', function () {
        var t = box.querySelector('pre').innerText;
        (navigator.clipboard ? navigator.clipboard.writeText(t) : Promise.reject()).then(function () {
          btn.textContent = T('已复制', 'Copied'); setTimeout(function () { btn.textContent = T('复制', 'Copy'); }, 1400);
        }, function () { btn.textContent = T('复制失败', 'Copy failed'); });
      });
      box.appendChild(btn);
    });
  }

  /* ---------------- 全站实时状态 ---------------- */
  function initTicker() {
    var chips = document.querySelectorAll('[data-live="block"]');
    var dots = document.querySelectorAll('[data-live="dot"]');
    if (!chips.length && !dots.length) return;
    var last = 0;
    function tick() {
      var t0 = performance.now();
      rpc('chain_getHeader').then(function (h) {
        var n = parseInt(h.number, 16);
        if (n !== last) { last = n; chips.forEach(function (e) { e.textContent = '#' + n.toLocaleString('en-US'); }); }
        dots.forEach(function (e) { e.classList.remove('off'); });
        var lat = Math.round(performance.now() - t0);
        document.querySelectorAll('[data-live="latency"]').forEach(function (e) { e.textContent = lat + ' ms'; });
      }).catch(function () {
        dots.forEach(function (e) { e.classList.add('off'); });
        chips.forEach(function (e) { if (!last) e.textContent = T('离线', 'Offline'); });
      });
    }
    tick();
    poll(tick, 6000);
  }

  /* ---------------- 首页：最新区块预览 ---------------- */
  function initHomeBlocks() {
    var box = $('home-blocks');
    if (!box) return;
    function row(n, hash) {
      return rpc('chain_getBlock', [hash]).then(function (res) {
        var blk = res.block;
        var ts = blockTimestampMs(blk);
        var a = document.createElement('a');
        a.className = 'blk';
        a.href = './explorer.html?block=' + n;
        a.innerHTML = '<span class="h">#' + n.toLocaleString('en-US') + '</span>' +
          '<span class="hh">' + hash.slice(0, 18) + '…' + hash.slice(-6) + '</span>' +
          '<span class="ex">' + (blk.extrinsics.length - 1) + T(' 笔交易', ' txs') + '</span>' +
          '<span class="age">' + (ts ? age(ts) : '') + '</span>';
        return a;
      });
    }
    function load() {
      rpc('chain_getHeader').then(function (h) {
        var best = parseInt(h.number, 16);
        var nums = [];
        for (var i = 0; i < 8; i++) nums.push(best - i);
        return Promise.all(nums.map(function (n) {
          return rpc('chain_getBlockHash', [n]).then(function (hash) { return row(n, hash); });
        }));
      }).then(function (rows) {
        box.innerHTML = '';
        rows.forEach(function (r) { box.appendChild(r); });
      }).catch(function (e) {
        box.innerHTML = '<div class="empty">' + T('加载失败：', 'Failed to load: ') + e.message + '</div>';
      });
    }
    load();
    poll(load, 12000);
  }

  /* ---------------- 交易帧解析（Basalt v4 ML-DSA-87 签名） ----------------
     0x84 0x00 ‖ addr32 ‖ 0x00 ‖ sig(4627) ‖ pubkey(2592) ‖ extra ‖ call
     extra = era(1~2) ‖ compact(nonce) ‖ compact(tip) ‖ check(1) */
  var PALLET_NAMES = { 0:'System', 2:'Balances', 3:'TransactionPayment', 5:'ValidatorSet', 6:'MiningRewards',
    7:'Preimage', 8:'Scheduler', 9:'Utility', 11:'ReversibleTransfers', 13:'TechCollective', 14:'TechReferenda',
    15:'Treasury', 17:'Assets', 19:'Multisig', 20:'Wormhole', 21:'ZkTree', 22:'Vesting', 25:'Aura', 26:'Grandpa',
    27:'Authorship', 28:'Session', 29:'FreeClaim', 30:'PoolAssets', 31:'AssetConversion', 32:'AgentAccount' };
  var CALL_NAMES = {
    2:{ 3:'transfer_keep_alive' },
    17:{ 0:'create', 2:'start_destroy', 3:'destroy_accounts', 4:'destroy_approvals', 5:'finish_destroy',
         6:'mint', 7:'burn', 8:'transfer', 9:'transfer_keep_alive', 16:'set_team', 17:'set_metadata' },
    29:{ 0:'claim', 1:'claim_promoted', 2:'grant_promotion', 3:'claim_to', 4:'claim_promoted_to' },
    31:{ 0:'create_pool', 1:'add_liquidity', 2:'remove_liquidity',
         3:'swap_exact_tokens_for_tokens', 4:'swap_tokens_for_exact_tokens', 5:'touch' },
    32:{ 0:'create_session', 1:'revoke_session', 2:'update_session', 3:'execute' }
  };
  function compactLen(b, off) {
    var m = b[off] & 3;
    if (m === 0) return 1;
    if (m === 1) return 2;
    if (m === 2) return 4;
    return 1 + ((b[off] >> 2) + 4);
  }
  function compactVal(b, off) {
    var h = b[off], m = h & 3;
    if (m === 0) return String(h >> 2);
    if (m === 1) return String((h | (b[off + 1] << 8)) >>> 2);
    if (m === 2) return String(((h | (b[off + 1] << 8) | (b[off + 2] << 16) | (b[off + 3] << 24)) >>> 0) >>> 2);
    var n = (h >> 2) + 4, res = 0n;
    for (var i = n - 1; i >= 0; i--) res = (res << 8n) | BigInt(b[off + 1 + i]);
    return res.toString();
  }
  function decodeExtrinsic(hexStr) {
    var b = hexToBytes(hexStr);
    var p = compactLen(b, 0);
    if (b[p] !== 0x84) return { inherent: true };
    var signer = bytesToHex(b.slice(p + 2, p + 34));
    var q = p + 2 + 32 + 1 + 4627 + 2592;
    var eraLen = b[q] === 0 ? 1 : 2;
    var nonceAt = q + eraLen;
    var nonce = compactVal(b, nonceAt);
    var tipAt = nonceAt + compactLen(b, nonceAt);
    var metaAt = tipAt + compactLen(b, tipAt);
    var callAt = metaAt + 1;
    var pallet = b[callAt], call = b[callAt + 1];
    var pn = PALLET_NAMES[pallet] || ('pallet#' + pallet);
    var cn = (CALL_NAMES[pallet] && CALL_NAMES[pallet][call]) || ('call#' + call);
    return { inherent: false, signer: signer, nonce: nonce, method: pn + '.' + cn };
  }

  /* ---------------- 浏览器页面 ---------------- */
  function initExplorer() {
    var root = $('explorer');
    if (!root) return;
    var listEl = $('ex-blocks'), detailEl = $('ex-detail'), acctEl = $('ex-account'), form = $('ex-form'), input = $('ex-input');
    var panelDetail = $('panel-detail'), panelAcct = $('panel-acct');
    function showDetail(html) { panelAcct.hidden = true; panelDetail.hidden = false; detailEl.innerHTML = html; }
    function showAcct(html) { panelDetail.hidden = true; panelAcct.hidden = false; acctEl.innerHTML = html; }

    function loadLatest() {
      rpc('chain_getHeader').then(function (h) {
        var best = parseInt(h.number, 16);
        var nums = [];
        for (var i = 0; i < 15; i++) nums.push(best - i);
        return Promise.all(nums.map(function (n) {
          return rpc('chain_getBlockHash', [n]).then(function (hash) {
            return rpc('chain_getBlock', [hash]).then(function (res) {
              return { n: n, hash: hash, blk: res.block };
            });
          });
        }));
      }).then(function (rows) {
        listEl.innerHTML = '';
        rows.forEach(function (r) {
          var ts = blockTimestampMs(r.blk);
          var a = document.createElement('a');
          a.className = 'blk';
          a.href = './explorer.html?block=' + r.n;
          a.innerHTML = '<span class="h">#' + r.n.toLocaleString('en-US') + '</span>' +
            '<span class="hh">' + r.hash + '</span>' +
            '<span class="ex">' + (r.blk.extrinsics.length - 1) + T(' 笔', ' txs') + '</span>' +
            '<span class="age">' + (ts ? age(ts) : '—') + '</span>';
          listEl.appendChild(a);
        });
      }).catch(function (e) {
        listEl.innerHTML = '<div class="empty" style="padding:14px 18px">' + T('加载失败：', 'Failed to load: ') + e.message + '</div>';
      });
    }

    function kv(pairs) {
      return '<div class="kvlist">' + pairs.map(function (p) {
        return '<div class="k">' + p[0] + '</div><div class="v' + (p[2] ? ' ' + p[2] : '') + '">' + p[1] + '</div>';
      }).join('') + '</div>';
    }

    function loadBlock(n) {
      showDetail('<div class="empty">' + T('加载区块 #', 'Loading block #') + n + '…</div>');
      rpc('chain_getBlockHash', [n]).then(function (hash) {
        if (!hash) throw new Error(T('区块不存在', 'Block not found'));
        return rpc('chain_getBlock', [hash]).then(function (res) { return { hash: hash, res: res }; });
      }).then(function (o) {
        var h = o.res.block.header, blk = o.res.block;
        var ts = blockTimestampMs(blk);
        var exts = blk.extrinsics.map(function (e, i) {
          var d = decodeExtrinsic(e);
          var head = '<div class="kvlist" style="margin-top:10px"><div class="k">#' + i + '</div><div class="v">';
          if (d.inherent) {
            head += '<span class="pill amber">' + T('时间戳 inherent', 'Timestamp inherent') + '</span>';
          } else {
            var ss = hexToSs58(d.signer);
            head += '<span class="pill">' + esc(d.method) + '</span> ' +
              T('签名者', 'Signer') + ': <a href="./explorer.html?account=' + encodeURIComponent(ss) + '"><span class="mono-sm">' + esc(ss) + '</span></a>' +
              ' · nonce ' + esc(d.nonce);
          }
          head += '<details style="margin-top:6px"><summary style="cursor:pointer;color:var(--mute2)">' + T('原始 hex', 'Raw hex') + '</summary>' +
            '<div class="mono-sm" style="word-break:break-all;color:var(--mute2);margin-top:6px">' + esc(e.slice(0, 1800)) + (e.length > 1800 ? '…' : '') + '</div></details>';
          return head + '</div></div>';
        }).join('');
        showDetail(
          '<div class="big">#' + parseInt(h.number, 16).toLocaleString('en-US') + '<small>' + T('区块', 'block') + '</small></div>' +
          '<div class="mt16">' + kv([
            [T('区块哈希', 'Block hash'), o.hash, 'amber'],
            [T('父哈希', 'Parent hash'), h.parentHash],
            [T('状态根', 'State root'), h.stateRoot],
            [T('交易根', 'Extrinsics root'), h.extrinsicsRoot],
            [T('时间', 'Time'), ts ? new Date(ts).toISOString().replace('T', ' ').slice(0, 19) + ' UTC · ' + age(ts) : '—'],
            [T('交易数', 'Extrinsics'), (blk.extrinsics.length - 1) + T(' 笔（另有 1 笔时间戳 inherent）', ' (+ 1 timestamp inherent)')]
          ]) + '</div>' +
          '<div class="mt24"><div class="slabel">' + T('区块体', 'Block body') + '</div>' + (exts || '<div class="empty">' + T('空区块', 'Empty block') + '</div>') + '</div>'
        );
      }).catch(function (e) { showDetail('<div class="empty">' + e.message + '</div>'); });
    }

    function loadAccount(q) {
      showAcct('<div class="empty">' + T('查询中…', 'Querying…') + '</div>');
      var norm;
      try { norm = normAccount(q); } catch (e) { showAcct('<div class="empty">' + e.message + '</div>'); return; }
      Promise.all([
        rpc('state_getStorage', [accountKey(norm.hex)]).catch(function () { return null; }),
        readAssetList().catch(function () { return []; }),
        readPools().catch(function () { return []; })
      ]).then(function (r) {
        var info = decodeAccountInfo(r[0]), assets = r[1], pools = r[2];
        var head = '<div class="big">' + (info ? fmt(info.free) : '0') + '<small>' + T('BSLT 可用', 'BSLT free') + '</small></div>';
        var rows = [
          [T('账户', 'Account'), '0x' + norm.hex],
          [T('账户 SS58', 'Account SS58'), '<span class="mono-sm">' + hexToSs58(norm.hex) + '</span>'],
          [T('可用余额', 'Free balance'), fmt(info ? info.free : 0n) + ' BSLT', 'amber'],
          [T('预留', 'Reserved'), fmt(info ? info.reserved : 0n) + ' BSLT'],
          [T('冻结', 'Frozen'), fmt(info ? info.frozen : 0n) + ' BSLT'],
          ['Nonce', String(info ? info.nonce : 0)],
          ['Consumers / Providers', info ? (info.consumers + ' / ' + info.providers) : '0 / 0']
        ];
        var actx = hexToBytes(norm.hex), reqs = [], items = [];
        assets.forEach(function (it) {
          items.push({ kind: 'asset', id: it.id, meta: it.meta });
          reqs.push(rpc('state_getStorage', ['0x' + mapKeyRaw(mapKeyRaw(K_ASSET_ACCT, u32le(it.id)), actx)]).catch(function () { return null; }));
        });
        pools.forEach(function (p) {
          if (p.lpToken === null) return;
          items.push({ kind: 'lp', id: p.lpToken,
            meta: { symbol: (p.metaA ? p.metaA.symbol : ('#' + p.a)) + '/' + (p.metaB ? p.metaB.symbol : ('#' + p.b)) + ' LP', decimals: 0 } });
          reqs.push(rpc('state_getStorage', ['0x' + mapKeyRaw(mapKeyRaw(K_POOLASSET_ACCT, u32le(p.lpToken)), actx)]).catch(function () { return null; }));
        });
        return Promise.all(reqs).then(function (vals) {
          var holdings = [];
          items.forEach(function (it, i) {
            var bal = vals[i] ? u128le(hexToBytes(vals[i]), 0) : 0n;
            if (bal > 0n) holdings.push({ it: it, bal: bal });
          });
          var hhtml;
          if (holdings.length) {
            var hrows = holdings.map(function (h) {
              var m = h.it.meta || {};
              return '<tr><td>' + (h.it.kind === 'lp' ? '<span class="pill">' + T('LP', 'LP') + '</span> ' : '') + esc(m.symbol || ('#' + h.it.id)) + '</td>' +
                '<td>' + esc(m.name || '') + '</td>' +
                '<td>' + esc(fmtToken(h.bal, m.decimals || 0)) + '</td></tr>';
            }).join('');
            hhtml = '<div class="table-wrap"><table class="data"><thead><tr><th>' + T('符号', 'Symbol') + '</th><th>' +
              T('名称', 'Name') + '</th><th>' + T('余额', 'Balance') + '</th></tr></thead><tbody>' + hrows + '</tbody></table></div>';
          } else {
            hhtml = '<div class="empty" style="padding:14px 18px">' + T('该地址暂无链上资产或 LP 持仓。', 'No token or LP holdings for this address.') + '</div>';
          }
          showAcct(head + '<div class="mt16">' + kv(rows) + '</div>' +
            '<div class="mt24"><div class="slabel">' + T('代币与 LP 持仓', 'Token & LP holdings') + '</div>' + hhtml + '</div>');
        });
      }).catch(function (e) { showAcct('<div class="empty">' + e.message + '</div>'); });
    }

    function route() {
      var q = new URLSearchParams(location.search);
      var b = q.get('block'), a = q.get('account'), h = q.get('hash');
      if (b !== null && b !== '') { loadBlock(parseInt(b, 10)); return; }
      if (a) { loadAccount(a); return; }
      if (h) {
        showDetail('<div class="empty">' + T('按哈希加载…', 'Loading by hash…') + '</div>');
        rpc('chain_getHeader', [h]).then(function (hh) {
          if (!hh) throw new Error(T('未找到该区块哈希', 'Block hash not found'));
          loadBlock(parseInt(hh.number, 16));
        }).catch(function (e) { showDetail('<div class="empty">' + e.message + '</div>'); });
        return;
      }
      panelDetail.hidden = true; panelAcct.hidden = true;
    }

    if (form) {
      form.addEventListener('submit', function (ev) {
        ev.preventDefault();
        var v = (input.value || '').trim();
        if (!v) return;
        if (/^\d+$/.test(v)) { location.search = '?block=' + v; return; }
        if (isHex64(v)) { location.search = '?hash=' + v; return; }
        try { normAccount(v); location.search = '?account=' + encodeURIComponent(v); }
        catch (e) { showDetail('<div class="empty">' + T('无法识别：请输入区块高度、0x 开头的 64 位哈希，或 SS58 地址', 'Unrecognised: enter a block height, a 64-char 0x block hash, or an SS58 address') + '</div>'); }
      });
    }

    loadLatest();
    poll(loadLatest, 9000);
    route();
  }

  /* ---------------- 网络页面 ---------------- */
  function initNetwork() {
    var root = $('net-live');
    if (!root) return;
    function set(name, val) { document.querySelectorAll('[data-net="' + name + '"]').forEach(function (e) { e.textContent = val; }); }
    function tick() {
      var t0 = performance.now();
      Promise.all([
        rpc('chain_getHeader'), rpc('chain_getFinalizedHead'), rpc('system_health'),
        rpc('system_version'), rpc('state_getRuntimeVersion'), rpc('system_properties'),
        rpc('system_chain'), rpc('system_nodeRoles')
      ]).then(function (r) {
        var h = r[0], fh = r[1], health = r[2], ver = r[3], rt = r[4], props = r[5];
        set('block', parseInt(h.number, 16).toLocaleString('en-US'));
        set('hash', h.parentHash.slice(0, 18) + '…');
        set('peers', String(health.peers));
        set('sync', health.isSyncing ? T('同步中', 'Syncing') : T('已同步', 'Synced'));
        set('version', ver);
        set('spec', rt.specVersion + ' (v' + rt.transactionVersion + ')');
        set('chain', r[6]);
        set('roles', String(r[7]));
        set('latency', Math.round(performance.now() - t0) + ' ms');
        set('symbol', (props.tokenSymbol || 'BSLT') + ' · ' + props.tokenDecimals + T(' 位小数', ' decimals') + ' · SS58 ' + props.ss58Format);
        rpc('chain_getHeader', [fh]).then(function (fh2) {
          set('final', parseInt(fh2.number, 16).toLocaleString('en-US'));
        });
      }).catch(function (e) {
        set('sync', T('连接失败：', 'Connection failed: ') + e.message);
      });
    }
    tick();
    poll(tick, 8000);
  }

  /* ---------------- 经济模型页面（实时） ---------------- */
  function initTokenomics() {
    var root = $('tok-live');
    if (!root) return;
    var POOL_HEX = '6d6f646c62736c742f636c6d0000000000000000000000000000000000000000';
    var ECO_HEX = '9153f648fb25990a46fa557a628ee4375903b4b82882ae8e4e64a311caacf2ab';
    function set(name, val) { document.querySelectorAll('[data-tok="' + name + '"]').forEach(function (e) { e.textContent = val; }); }
    function tick() {
      Promise.all([
        rpc('state_getStorage', ['0x' + K_TOTAL_ISSUANCE]),
        rpc('state_getStorage', [accountKey(POOL_HEX)]),
        rpc('state_getStorage', [accountKey(ECO_HEX)])
      ]).then(function (r) {
        var iss = r[0] ? u128le(hexToBytes(r[0]), 0) : null;
        var pool = decodeAccountInfo(r[1]), eco = decodeAccountInfo(r[2]);
        if (iss) set('issuance', fmt(iss));
        if (pool) set('pool', fmt(pool.free));
        if (eco) set('eco', fmt(eco.free));
      }).catch(function () {});
    }
    tick();
    poll(tick, 15000);
  }


  /* ---------------- 资产中心 / 发射台 / 市场（链上读取） ---------------- */
  var K_ASSET_META     = '682a59d51ab9e48a8c8cc418ff9708d2b5f3822e35ca2f31ce3526eab1363fd2';
  var K_ASSET_DETAIL   = '682a59d51ab9e48a8c8cc418ff9708d2d34371a193a751eea5883e9553457b2e';
  var K_ASSET_ACCT     = '682a59d51ab9e48a8c8cc418ff9708d2b99d880ec681799c0cf30e8886371da9';
  var K_NEXT_ASSET     = '682a59d51ab9e48a8c8cc418ff9708d2641315ccb80c166ca75d4dea3e9be88c';
  var K_POOLS          = 'b52606da80d02ab374428369a5f246f14c72016d74b63ae83d79b02efdb5528e';
  var K_POOLASSET_ACCT = '4db06ba1ca6f18b1edb06ff082d24409b99d880ec681799c0cf30e8886371da9';
  var K_POOLASSET_ASSET = '4db06ba1ca6f18b1edb06ff082d24409a6830f7cddcabf9e0211ced8f151bde5';
  var K_TOTAL_SUPPLY   = 'c2261276cc9d1f8598ea4b6a74b15c2f57c875e4cff74148e4628f264b974c80';

  function u32le(n) { var o = new Uint8Array(4); n = n >>> 0; for (var i = 0; i < 4; i++) { o[i] = n & 255; n >>>= 8; } return o; }
  function leU32(b, off) { return ((b[off] | (b[off + 1] << 8) | (b[off + 2] << 16) | (b[off + 3] << 24)) >>> 0); }
  function utf8(b) { return new TextDecoder().decode(b); }
  function esc(s) { return String(s).replace(/[&<>"']/g, function (c) { return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]; }); }
  /* 存储映射键：prefix ‖ blake2_128(key) ‖ key，返回不带 0x 的 hex */
  function mapKeyRaw(prefixHex, keyBytes) {
    var p = hexToBytes(prefixHex.replace(/^0x/, ''));
    var h = blake2b(keyBytes, 16);
    var out = new Uint8Array(p.length + 16 + keyBytes.length);
    out.set(p, 0); out.set(h, p.length); out.set(keyBytes, p.length + 16);
    return bytesToHex(out);
  }
  var B58C = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
  function b58encode(bytes) {
    var digits = [0], i, j, carry, k, m, s = '';
    for (i = 0; i < bytes.length; i++) {
      carry = bytes[i];
      for (j = 0; j < digits.length; j++) { carry += digits[j] << 8; digits[j] = carry % 58; carry = (carry / 58) | 0; }
      while (carry > 0) { digits.push(carry % 58); carry = (carry / 58) | 0; }
    }
    for (k = 0; k < bytes.length - 1 && bytes[k] === 0; k++) s += '1';
    for (m = digits.length - 1; m >= 0; m--) s += B58C[digits[m]];
    return s;
  }
  function ss58Encode(accountBytes, prefix) {
    prefix = prefix === undefined ? 1338 : prefix;
    var pre = prefix < 64 ? new Uint8Array([prefix])
      : new Uint8Array([0x40 | ((prefix >> 2) & 0x3f), ((prefix >> 8) & 0x3f) | ((prefix & 3) << 6)]);
    var payload = new Uint8Array(pre.length + 32);
    payload.set(pre, 0); payload.set(accountBytes, pre.length);
    var body = new Uint8Array(7 + payload.length);
    body.set(new TextEncoder().encode('SS58PRE'), 0); body.set(payload, 7);
    var h = blake2b(body, 64);
    var full = new Uint8Array(payload.length + 2);
    full.set(payload, 0); full[payload.length] = h[0]; full[payload.length + 1] = h[1];
    return b58encode(full);
  }
  function hexToSs58(hex) {
    try { return ss58Encode(hexToBytes(hex), 1338); } catch (e) { return '0x' + hex.slice(0, 12) + '…'; }
  }
  function readVec(b, off) {
    var h = b[off], mode = h & 3, len, p, i, n;
    if (mode === 0) { len = h >> 2; p = off + 1; }
    else if (mode === 1) { len = (h | (b[off + 1] << 8)) >> 2; p = off + 2; }
    else if (mode === 2) { len = ((h | (b[off + 1] << 8) | (b[off + 2] << 16) | (b[off + 3] << 24)) >>> 0) >>> 2; p = off + 4; }
    else { n = (h >> 2) + 4; len = 0; for (i = 0; i < n; i++) len += b[off + 1 + i] * Math.pow(2, 8 * i); p = off + 1 + n; }
    return { bytes: b.slice(p, p + len), next: p + len };
  }
  function decodeAssetMeta(hex) {
    if (!hex) return null;
    var b = hexToBytes(hex);
    if (b.length < 17) return null;
    var name = readVec(b, 16), symbol = readVec(b, name.next);
    return { deposit: u128le(b, 0), name: utf8(name.bytes), symbol: utf8(symbol.bytes), decimals: b[symbol.next], frozen: !!b[symbol.next + 1] };
  }
  function decodeAssetDetail(hex) {
    if (!hex) return null;
    var b = hexToBytes(hex);
    if (b.length < 190) return null;
    return {
      owner: bytesToHex(b.slice(0, 32)), issuer: bytesToHex(b.slice(32, 64)),
      admin: bytesToHex(b.slice(64, 96)), freezer: bytesToHex(b.slice(96, 128)),
      supply: u128le(b, 128), deposit: u128le(b, 144), minBalance: u128le(b, 160),
      accounts: leU32(b, 177), approvals: leU32(b, 185), status: b[189]
    };
  }
  function fmtToken(v, dec) {
    if (dec === 0) return v.toString();
    var s = v.toString();
    if (s.length <= dec) s = new Array(dec - s.length + 2).join('0') + s;
    var i = s.slice(0, s.length - dec), f = s.slice(s.length - dec).replace(/0+$/, '');
    return i.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + (f ? '.' + f : '');
  }
  function statusName(st) { return st === 0 ? T('正常', 'Live') : (st === 1 ? T('冻结', 'Frozen') : T('销毁中', 'Destroying')); }
  function assetMetaKey(id) { return '0x' + mapKeyRaw(K_ASSET_META, u32le(id)); }
  function assetDetailKey(id) { return '0x' + mapKeyRaw(K_ASSET_DETAIL, u32le(id)); }
  function assetAccountKey(id, acctBytes) {
    var k1 = mapKeyRaw(K_ASSET_ACCT, u32le(id));
    return '0x' + mapKeyRaw(k1, acctBytes);
  }
  /* AMM 池账户 = blake2_256( SCALE( PalletId("bslt/amm"), (min,max) ) ) */
  function poolAccount(assetA, assetB) {
    var a = Math.min(assetA, assetB), b = Math.max(assetA, assetB);
    var buf = new Uint8Array(8 + 8);
    buf.set(new TextEncoder().encode('bslt/amm'), 0);
    buf.set(u32le(a), 8); buf.set(u32le(b), 12);
    return blake2b(buf, 32);
  }
  function readAssetList() {
    return rpc('state_getKeysPaged', ['0x' + K_ASSET_META, 200, null]).then(function (keys) {
      keys = keys || [];
      var ids = keys.map(function (k) { var b = hexToBytes(k); return leU32(b, b.length - 4); });
      ids.sort(function (x, y) { return x - y; });
      return Promise.all(ids.map(function (id) {
        return Promise.all([rpc('state_getStorage', [assetMetaKey(id)]), rpc('state_getStorage', [assetDetailKey(id)])])
          .then(function (r) { return { id: id, meta: decodeAssetMeta(r[0]), detail: decodeAssetDetail(r[1]) }; });
      }));
    });
  }
  function readPools() {
    return rpc('state_getKeysPaged', ['0x' + K_POOLS, 200, null]).then(function (keys) {
      keys = keys || [];
      var pairs = keys.map(function (k) {
        var b = hexToBytes(k);
        var a = leU32(b, b.length - 8), c = leU32(b, b.length - 4);
        return { a: Math.min(a, c), b: Math.max(a, c), key: k };
      });
      return Promise.all(pairs.map(function (p) {
        var acct = poolAccount(p.a, p.b);
        return Promise.all([
          rpc('state_getStorage', [assetAccountKey(p.a, acct)]),
          rpc('state_getStorage', [assetAccountKey(p.b, acct)]),
          rpc('state_getStorage', [assetMetaKey(p.a)]),
          rpc('state_getStorage', [assetMetaKey(p.b)]),
          rpc('state_getStorage', [assetDetailKey(p.a)]),
          rpc('state_getStorage', [assetDetailKey(p.b)]),
          rpc('state_getStorage', [p.key])
        ]).then(function (r) {
          var resA = r[0] ? u128le(hexToBytes(r[0]), 0) : 0n;
          var resB = r[1] ? u128le(hexToBytes(r[1]), 0) : 0n;
          var detA = decodeAssetDetail(r[4]), detB = decodeAssetDetail(r[5]);
          // 资产销毁后 AssetConversion.Pools 的记录不会被清理（链上没有删池调用），
          // 只统计两边资产都还在、且两侧储备都大于 0 的池，避免资产页/市场页出现 0/0 僵尸池。
          if (!detA || !detB || detA.status === 2 || detB.status === 2 || resA === 0n || resB === 0n) return null;
          return {
            a: p.a, b: p.b, account: bytesToHex(acct),
            lpToken: r[6] ? leU32(hexToBytes(r[6]), 0) : null,
            resA: resA, resB: resB,
            metaA: decodeAssetMeta(r[2]), metaB: decodeAssetMeta(r[3]),
            detA: detA, detB: detB
          };
        });
      })).then(function (list) { return list.filter(Boolean); });
    });
  }
  function priceText(pool) {
    if (!pool.metaA || !pool.metaB || pool.resA === 0n) return '—';
    var hA = Number(pool.resA) / Math.pow(10, pool.metaA.decimals);
    var hB = Number(pool.resB) / Math.pow(10, pool.metaB.decimals);
    if (!hA) return '—';
    var v = hB / hA;
    return '1 ' + (pool.metaA.symbol || ('#' + pool.a)) + ' = ' + (v >= 1 ? v.toFixed(4) : v.toPrecision(4)) + ' ' + (pool.metaB.symbol || ('#' + pool.b));
  }

  function initAssetsPage() {
    var listEl = $('asset-list');
    if (!listEl) return;
    var cache = [];
    var detailPanel = $('asset-detail-panel'), detailEl = $('asset-detail');
    function setStat(name, val) { document.querySelectorAll('[data-asset="' + name + '"]').forEach(function (e) { e.textContent = val; }); }
    function showDetail(id) {
      var it = cache.filter(function (x) { return x.id === id; })[0];
      if (!it || !detailEl) return;
      var m = it.meta || {}, d = it.detail || {};
      var rows = [
        [T('资产 ID', 'Asset ID'), '#' + id],
        [T('名称', 'Name'), esc(m.name || '—')],
        [T('符号', 'Symbol'), esc(m.symbol || '—')],
        [T('精度', 'Decimals'), String(m.decimals === undefined ? '—' : m.decimals)],
        [T('总供应', 'Total supply'), d.supply !== undefined ? fmtToken(d.supply, m.decimals || 0) + ' ' + esc(m.symbol || '') : '—'],
        [T('最小余额', 'Min balance'), d.minBalance !== undefined ? fmtToken(d.minBalance, m.decimals || 0) : '—'],
        [T('状态', 'Status'), statusName(d.status)],
        [T('持有人数', 'Holders'), d.accounts !== undefined ? String(d.accounts) : '—'],
        [T('管理账户 (owner)', 'Owner'), '<span class="mono-sm">' + hexToSs58(d.owner) + '</span>'],
        [T('发行人 (issuer)', 'Issuer'), '<span class="mono-sm">' + hexToSs58(d.issuer) + '</span>'],
        [T('管理员 (admin)', 'Admin'), '<span class="mono-sm">' + hexToSs58(d.admin) + '</span>'],
        [T('冻结员 (freezer)', 'Freezer'), '<span class="mono-sm">' + hexToSs58(d.freezer) + '</span>'],
        [T('元数据冻结', 'Metadata frozen'), m.frozen ? T('是', 'Yes') : T('否', 'No')]
      ];
      detailEl.innerHTML = '<div class="kvlist">' + rows.map(function (r) {
        return '<div class="k">' + r[0] + '</div><div class="v">' + r[1] + '</div>';
      }).join('') + '</div>' +
        '<div class="mt24"><a class="btn sm" href="' + walletHref('asset') + '">' + T('在钱包中查看 / 管理', 'View / manage in wallet') + ' <span class="arw">→</span></a></div>';
      detailPanel.hidden = false;
      try { detailPanel.scrollIntoView({ behavior: 'smooth', block: 'nearest' }); } catch (e) {}
    }
    function render() {
      if (!cache.length) {
        listEl.innerHTML = '<div class="empty" style="padding:18px">' +
          T('链上还没有发行任何资产。用上面的发射台成为第一个发行者。', 'No assets have been issued on chain yet. Use the launchpad above to be the first.') + '</div>';
        return;
      }
      var rows = cache.map(function (it) {
        var m = it.meta || {}, d = it.detail || {};
        return '<tr>' +
          '<td>#' + it.id + '</td>' +
          '<td><b style="color:var(--bone)">' + esc(m.name || '—') + '</b></td>' +
          '<td>' + esc(m.symbol || '—') + '</td>' +
          '<td>' + (m.decimals === undefined ? '—' : m.decimals) + '</td>' +
          '<td>' + (d.supply !== undefined ? fmtToken(d.supply, m.decimals || 0) : '—') + '</td>' +
          '<td>' + statusName(d.status) + (d.issuer && /^0+$/.test(d.issuer) ? ' <span title="' + T('增发权已锁定（issuer 为全零地址）', 'Minting locked (issuer is the all-zero address)') + '">🔒</span>' : '') + '</td>' +
          '<td><a class="asset-link" href="#" data-id="' + it.id + '">' + T('详情', 'Details') + ' →</a></td>' +
          '</tr>';
      }).join('');
      listEl.innerHTML = '<div class="table-wrap" style="border:none"><table class="data asset-tbl"><thead><tr>' +
        '<th>ID</th><th>' + T('名称', 'Name') + '</th><th>' + T('符号', 'Symbol') + '</th><th>' + T('精度', 'Decimals') + '</th>' +
        '<th>' + T('总供应', 'Total supply') + '</th><th>' + T('状态', 'Status') + '</th><th></th></tr></thead><tbody>' + rows + '</tbody></table></div>';
      listEl.querySelectorAll('.asset-link').forEach(function (a) {
        a.addEventListener('click', function (ev) { ev.preventDefault(); showDetail(Number(a.getAttribute('data-id'))); });
      });
    }
    function load() {
      Promise.all([readAssetList(), readPools().catch(function () { return []; }), rpc('state_getStorage', ['0x' + K_NEXT_ASSET]).catch(function () { return null; })]).then(function (r) {
        cache = r[0];
        setStat('count', String(cache.length));
        setStat('pools', String(r[1].length));
        var nxb = r[2] ? hexToBytes(r[2]) : null;
        var nx = nxb && nxb.length >= 4 ? leU32(nxb, 0) : null;
        setStat('next', nx === null ? '—' : '#' + nx.toString());
        render();
      }).catch(function (e) {
        listEl.innerHTML = '<div class="empty" style="padding:18px">' + T('加载失败：', 'Failed to load: ') + esc(e.message || e) + '</div>';
      });
    }
    var refresh = $('asset-refresh');
    if (refresh) refresh.addEventListener('click', function () { allowRpcNow(); load(); });
    load();
    poll(load, 20000);

    /* 发射台表单 */
    var form = $('launch-form');
    if (form) {
      var inEn = (document.documentElement.lang || '').toLowerCase().indexOf('en') === 0;
      var walletBase = inEn ? '../wallet.html' : './wallet.html';
      var msg = $('lp-msg');
      function buildLink() {
        var name = ($('lp-name').value || '').trim();
        var symbol = ($('lp-symbol').value || '').trim();
        var dec = '12';
        var supply = '1000000000';
        var min = ($('lp-min').value || '').trim();
        if (!name) return { err: T('请填写名称', 'Please enter a name') };
        if (!symbol) return { err: T('请填写符号', 'Please enter a symbol') };
        var enc = new TextEncoder();
        if (enc.encode(name).length > 50) return { err: T('名称最多 50 字节（UTF-8）', 'Name must be at most 50 bytes (UTF-8)') };
        if (enc.encode(symbol).length > 50) return { err: T('符号最多 50 字节（UTF-8）', 'Symbol must be at most 50 bytes (UTF-8)') };
        if (min && !/^\d+(\.\d+)?$/.test(min)) return { err: T('最小余额要是不小于 0 的数字', 'Min balance must be a non-negative number') };
        var q = 'action=create-asset&name=' + encodeURIComponent(name) + '&symbol=' + encodeURIComponent(symbol) + '&decimals=' + encodeURIComponent(dec) + '&supply=' + encodeURIComponent(supply);
        if (min) q += '&min=' + encodeURIComponent(min);
        var nb = enc.encode(name).length, sb = enc.encode(symbol).length;
        var metaDep = 0.01 + 0.0001 * (nb + sb);
        return { url: walletBase + '?' + q, note: T('预计押金：10 BSLT 资产押金 + 约 ' + metaDep.toFixed(4) + ' BSLT 元数据押金（销毁退还），另加 4 笔手续费；创建后总量 10 亿全部给你，增发权永久锁死。',
          'Estimated deposit: 10 BSLT asset deposit + about ' + metaDep.toFixed(4) + ' BSLT metadata deposit (refunded on destroy), plus four fees; you get the full 1,000,000,000 supply and minting is permanently locked.') };
      }
      function say(text, cls) { if (!msg) return; msg.className = 'lp-msg' + (cls ? ' ' + cls : ''); msg.textContent = text; }
      form.addEventListener('submit', function (ev) {
        ev.preventDefault();
        var r = buildLink();
        if (r.err) { say(r.err, 'err'); return; }
        say(T('已在新标签打开钱包并预填参数；核对后点「发行并锁定增发权」。', 'Opened the wallet in a new tab with these parameters pre-filled; review and click "Issue & lock minting".') + ' ' + r.note, 'ok');
        window.open(r.url, '_blank', 'noopener');
      });
      var copyBtn = $('lp-copy');
      if (copyBtn) copyBtn.addEventListener('click', function () {
        var r = buildLink();
        if (r.err) { say(r.err, 'err'); return; }
        var full = location.origin + '/' + r.url.replace(/^\.\//, '').replace(/^\.\.\//, '');
        var done = function () { say(T('已复制发行链接，可以发给别人或稍后打开。', 'Issue link copied — share it or open it later.') + ' ' + r.note, 'ok'); };
        if (navigator.clipboard) navigator.clipboard.writeText(full).then(done, function () { say(full, 'ok'); });
        else say(full, 'ok');
      });
    }
  }

  function walletHref(action) {
    var inEn = (document.documentElement.lang || '').toLowerCase().indexOf('en') === 0;
    return (inEn ? '../wallet.html' : './wallet.html') + '?action=' + action;
  }

  function initDexPage() {
    var listEl = $('pool-list');
    if (!listEl) return;
    var cache = [];
    var detailPanel = $('pool-detail-panel'), detailEl = $('pool-detail');
    function setStat(name, val) { document.querySelectorAll('[data-dex="' + name + '"]').forEach(function (e) { e.textContent = val; }); }
    function showPool(p) {
      if (!detailEl) return;
      var mA = p.metaA || {}, mB = p.metaB || {};
      var rows = [
        [T('交易对', 'Pair'), esc((mA.symbol || ('#' + p.a)) + ' / ' + (mB.symbol || ('#' + p.b)))],
        [T('资产 ID', 'Asset IDs'), '#' + p.a + ' · #' + p.b],
        [T('储备 ' + (mA.symbol || p.a), 'Reserve ' + (mA.symbol || p.a)), fmtToken(p.resA, mA.decimals || 0)],
        [T('储备 ' + (mB.symbol || p.b), 'Reserve ' + (mB.symbol || p.b)), fmtToken(p.resB, mB.decimals || 0)],
        [T('价格', 'Price'), priceText(p)],
        [T('池子账户', 'Pool account'), '<span class="mono-sm">' + hexToSs58(p.account) + '</span>'],
        [T('池子账户 hex', 'Pool account hex'), '<span class="mono-sm">0x' + p.account + '</span>']
      ];
      detailEl.innerHTML = '<div class="kvlist">' + rows.map(function (r) {
        return '<div class="k">' + r[0] + '</div><div class="v">' + r[1] + '</div>';
      }).join('') + '</div>' +
        '<div class="note mt24">' + T('本页只读展示池子与储备；兑换、建池、加流动性、撤池在钱包「交易」页完成。', 'Read-only view here; swapping, adding and removing liquidity live in the wallet Trade tab.') + '</div>';
      detailPanel.hidden = false;
      try { detailPanel.scrollIntoView({ behavior: 'smooth', block: 'nearest' }); } catch (e) {}
    }
    function render() {
      if (!cache.length) {
        listEl.innerHTML = '<div class="empty" style="padding:18px">' +
          T('链上还没有任何交易池。等有资产发行后，任何人都可以创建第一个池子（建池免费）。',
            'There are no pools on chain yet. Once assets exist, anyone can create the first pool (pool creation is free).') + '</div>';
        return;
      }
      listEl.innerHTML = '<div class="pool-grid" style="padding:16px 18px">' + cache.map(function (p, i) {
        var mA = p.metaA || {}, mB = p.metaB || {};
        return '<div class="pool-card">' +
          '<div class="pool-pair">' + esc((mA.symbol || ('#' + p.a)) + ' / ' + (mB.symbol || ('#' + p.b))) + '</div>' +
          '<div class="pool-res"><span>' + esc(mA.symbol || ('#' + p.a)) + '</span><span>' + fmtToken(p.resA, mA.decimals || 0) + '</span></div>' +
          '<div class="pool-res"><span>' + esc(mB.symbol || ('#' + p.b)) + '</span><span>' + fmtToken(p.resB, mB.decimals || 0) + '</span></div>' +
          '<div class="pool-res"><span>' + T('价格', 'Price') + '</span><span>' + esc(priceText(p)) + '</span></div>' +
          '<a class="asset-link" href="#" data-i="' + i + '">' + T('池子详情', 'Pool details') + ' →</a>' +
          '</div>';
      }).join('') + '</div>';
      listEl.querySelectorAll('.asset-link').forEach(function (a) {
        a.addEventListener('click', function (ev) { ev.preventDefault(); showPool(cache[Number(a.getAttribute('data-i'))]); });
      });
    }
    function load() {
      Promise.all([readPools(), rpc('state_getKeysPaged', ['0x' + K_ASSET_META, 200, null]).catch(function () { return []; })]).then(function (r) {
        cache = r[0];
        setStat('pools', String(cache.length));
        setStat('assets', String((r[1] || []).length));
        render();
      }).catch(function (e) {
        listEl.innerHTML = '<div class="empty" style="padding:18px">' + T('加载失败：', 'Failed to load: ') + esc(e.message || e) + '</div>';
      });
    }
    var refresh = $('pool-refresh');
    if (refresh) refresh.addEventListener('click', function () { allowRpcNow(); load(); });
    load();
    poll(load, 20000);
  }

  /* ---------------- 滚动揭示 ---------------- */
  function initReveal() {
    if (!('IntersectionObserver' in window)) return;
    if (window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    var sel = 'section .slabel, section h2, section .sub, section .cards, section .grid2, section .steps, ' +
      'section .table-wrap, section .split, section .pq-compare, section .flow-wrap, section .timeline, ' +
      'section .note, .facts .fact, .hero-chips';
    var els = Array.prototype.slice.call(document.querySelectorAll(sel));
    if (!els.length) return;
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (en) {
        if (en.isIntersecting) { en.target.classList.add('in'); io.unobserve(en.target); }
      });
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.06 });
    els.forEach(function (el, i) {
      var r = el.getBoundingClientRect();
      // 首屏元素不加隐藏类，直接可见，避免任何闪烁或黑屏
      if (r.top < window.innerHeight * 0.95) { el.classList.add('in'); return; }
      el.classList.add('rv');
      el.style.transitionDelay = ((i % 6) * 55) + 'ms';
      io.observe(el);
    });
    // 兜底：滚动/缩放/定时再检查一次，观察器失效时内容也不会一直隐藏
    function revealInView() {
      els.forEach(function (el) {
        if (el.classList.contains('in')) return;
        var r = el.getBoundingClientRect();
        if (r.top < window.innerHeight * 0.94 && r.bottom > 0) {
          el.classList.add('in');
          try { io.unobserve(el); } catch (e) {}
        }
      });
    }
    window.addEventListener('scroll', revealInView, { passive: true });
    window.addEventListener('resize', revealInView);
    setTimeout(revealInView, 1200);
  }

  /* ---------------- 启动 ---------------- */
  function boot() {
    initCommon();
    initReveal();
    initTicker();
    initHomeBlocks();
    initExplorer();
    initNetwork();
    initTokenomics();
    initAssetsPage();
    initDexPage();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot); else boot();

  window.__basalt = { rpc: rpc, allowRpcNow: allowRpcNow, blake2b: blake2b, ss58Decode: ss58Decode, accountKey: accountKey, decodeAccountInfo: decodeAccountInfo, blockTimestampMs: blockTimestampMs, decodeExtrinsic: decodeExtrinsic };
})();
