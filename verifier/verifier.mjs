#!/usr/bin/env node
// Basalt（玄武）推广验证服务
//
// 流程：用户发推（正文含自己的地址 + basaltpq.com）→ 钱包把推文链接和地址提交到
// POST /api/verify → 本服务抓取推文原文逐项核对（地址、官网、时间、防重）→
// 通过后由 PromotionAuthority 热钱包调用链上 FreeClaim.grant_promotion(who) 开通额度。
// 全程自动，不需要人工审核。
//
// 环境变量：
//   PORT              监听端口（默认 8090，只绑 127.0.0.1，由 Cloudflare 隧道 /api/* 转发）
//   RPC_URL           链节点 RPC（默认 http://127.0.0.1:9944）
//   WASM_FILE         钱包 wasm 路径
//   MNEMONIC_FILE     PromotionAuthority 助记词文件
//   STATE_FILE        已验证记录（防重放 / 冷却）
//   LOG_FILE          日志
//   DRY_RUN=1         只核对不上链（本地测试用）
//   TWEET_MAX_AGE_DAYS 推文最大允许天数（默认 7）
//   HANDLE_WINDOW_HOURS 同一 X 账号为不同地址申请的间隔（默认 24）
//   ADDRESS_WINDOW_HOURS 同一地址两次开通的间隔（默认 168 = 7 天）

import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  initWasm, deriveAccount, decodeAddress, findBasaltAddresses, readPromotion, readClaimCredit,
  readAccount, grantPromotion, grantClaimCredit, currentBlock, rpc, PROMO_TTL, COOLDOWN,
  readLastClaim, UNIT,
} from './basalt.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PORT = Number(process.env.PORT || 8090);
const RPC_URL = process.env.RPC_URL || 'http://127.0.0.1:9944';
const WASM_FILE = process.env.WASM_FILE || path.join(HERE, 'basalt_wallet_wasm.wasm');
const MNEMONIC_FILE = process.env.MNEMONIC_FILE || path.join(HERE, 'promotion.mnemonic');
const STATE_FILE = process.env.STATE_FILE || path.join(HERE, 'state.json');
const LOG_FILE = process.env.LOG_FILE || path.join(HERE, 'verifier.log');
const DRY_RUN = process.env.DRY_RUN === '1';

const TWEET_MAX_AGE_MS = Number(process.env.TWEET_MAX_AGE_DAYS || 7) * 86400_000;
const HANDLE_WINDOW_MS = Number(process.env.HANDLE_WINDOW_HOURS || 24) * 3600_000;
const ADDRESS_WINDOW_MS = Number(process.env.ADDRESS_WINDOW_HOURS || 168) * 3600_000;
const MIN_HOT_BALANCE = UNIT / 1000n;          // 热钱包至少留 0.001 BSLT 才继续发
// 额度自动续期：剩余有效期低于阈值就重新 grant_promotion 把 TTL 往后推，
// 直到用户把额度领掉（链上 PromotionCredit 被消费）或超过保留天数。
const PROMO_REFRESH_BLOCKS = Number(process.env.PROMO_REFRESH_BLOCKS || 1200);
const PROMO_KEEP_DAYS = Number(process.env.PROMO_KEEP_DAYS || 14);
const RATE_LIMIT = { windowMs: 10 * 60_000, max: 20 };

/* ---------- 日志 ---------- */

function log(event, extra) {
  const line = new Date().toISOString() + ' ' + event + (extra ? ' ' + JSON.stringify(extra) : '');
  try { fs.appendFileSync(LOG_FILE, line + '\n'); } catch { /* 磁盘问题不影响主流程 */ }
  console.log(line);
}

/* ---------- 状态 ---------- */

let state = {
  tweets: {}, handles: {}, addresses: {}, devices: {}, credAddresses: {},
  // 每日签发限额计数：creditIps[day][ipKey]=n、creditSubnets[day][subnetKey]=n
  creditIps: {}, creditSubnets: {},
  stats: { verified: 0, rejected: 0, credentials: 0, startedAt: new Date().toISOString() },
};
function loadState() {
  try {
    const j = JSON.parse(fs.readFileSync(STATE_FILE, 'utf8'));
    state = {
      tweets: j.tweets || {}, handles: j.handles || {}, addresses: j.addresses || {},
      // 设备↔地址绑定永不清理：一设备一地址是防同一助记词批量派生的根
      devices: j.devices || {}, credAddresses: j.credAddresses || {},
      creditIps: j.creditIps || {}, creditSubnets: j.creditSubnets || {},
      stats: j.stats || state.stats,
    };
  } catch { /* 首次启动 */ }
}
function saveState() {
  const tmp = STATE_FILE + '.tmp';
  fs.writeFileSync(tmp, JSON.stringify(state, null, 2));
  fs.renameSync(tmp, STATE_FILE);
}
function pruneState(now) {
  for (const [h, v] of Object.entries(state.handles)) {
    if (now - v.lastAt > 30 * 86400_000) delete state.handles[h];
  }
}

/* ---------- 每日签发限额（防 AI 批量伪造设备刷凭证） ---------- */

// AI 脚本可以无限生成助记词和伪造 deviceId，设备绑定挡不住「假装新设备」。
// 真正稀缺的是网络出口：每 IP 每天最多签 5 张凭证，同一 /24 网段（机房代理）
// 每天最多 20 张。想刷量就必须买真流量，套利成本立刻超过 0.01–0.05 的收益。
const IP_DAILY_CREDIT_LIMIT = 5;
const SUBNET_DAILY_CREDIT_LIMIT = 20;

function ipKey(ip) {
  let s = String(ip || '').trim().toLowerCase();
  if (s.startsWith('::ffff:') && s.includes('.')) s = s.slice(7); // IPv4-mapped IPv6
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(s)) return s;               // 完整 IPv4
  const segs = s.split(':').filter(x => x.length);                // IPv6 → /64
  return segs.slice(0, 4).join(':') + '::/64';
}
function subnetKeyOf(ip) {
  let s = String(ip || '').trim().toLowerCase();
  if (s.startsWith('::ffff:') && s.includes('.')) s = s.slice(7);
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(s)) return s.replace(/\.\d{1,3}$/, '.0/24');
  const segs = s.split(':').filter(x => x.length);
  return segs.slice(0, 3).join(':') + '::/48';
}
function dayStamp() {
  const d = new Date();
  return d.getFullYear() + '-' + String(d.getMonth() + 1).padStart(2, '0') + '-' + String(d.getDate()).padStart(2, '0');
}
// 返回 {ok, used, subnetUsed, left}；同时清掉非当天的旧计数
function creditIpQuota(ip) {
  const day = dayStamp();
  if (state.creditIps && !state.creditIps[day]) state.creditIps[day] = {};
  if (state.creditSubnets && !state.creditSubnets[day]) state.creditSubnets[day] = {};
  for (const store of [state.creditIps, state.creditSubnets]) {
    for (const k of Object.keys(store)) if (k !== day) delete store[k];
  }
  const k = ipKey(ip), sk = subnetKeyOf(ip);
  const used = state.creditIps[day][k] || 0;
  const subnetUsed = state.creditSubnets[day][sk] || 0;
  return {
    ok: used < IP_DAILY_CREDIT_LIMIT && subnetUsed < SUBNET_DAILY_CREDIT_LIMIT,
    used, subnetUsed,
    left: Math.max(0, Math.min(IP_DAILY_CREDIT_LIMIT - used, SUBNET_DAILY_CREDIT_LIMIT - subnetUsed)),
  };
}
function countCreditIssued(ip) {
  const day = dayStamp();
  const k = ipKey(ip), sk = subnetKeyOf(ip);
  if (!state.creditIps[day]) state.creditIps[day] = {};
  if (!state.creditSubnets[day]) state.creditSubnets[day] = {};
  state.creditIps[day][k] = (state.creditIps[day][k] || 0) + 1;
  state.creditSubnets[day][sk] = (state.creditSubnets[day][sk] || 0) + 1;
}

/* ---------- 冷却 / 等待时间 ---------- */

/* 两档共用 24h 冷却：返回还需多少块、冷却结束块号（无领取记录则 left=0）。 */
export function cooldownInfo(block, lastClaim) {
  if (lastClaim === null || lastClaim === undefined) return { left: 0, endsAt: null };
  const endsAt = lastClaim + COOLDOWN;
  return { left: block >= endsAt ? 0 : endsAt - block, endsAt };
}
export function waitZh(blocks) {
  const mins = Math.ceil(blocks * 12 / 60);
  if (mins >= 90) {
    const h = Math.floor(mins / 60), m = mins % 60;
    return m ? h + ' 小时 ' + m + ' 分钟' : h + ' 小时';
  }
  return mins + ' 分钟';
}

/* ---------- 运行时 ---------- */

let mnemonic = null;
let promo = null;          // { addr, pubkey, ss58, index }
let ready = false;
let startError = null;

/* ---------- 错误 ---------- */

class ApiError extends Error {
  constructor(status, code, message, extra = {}) {
    super(message);
    this.status = status;
    this.code = code;
    this.extra = extra;
  }
}

/* ---------- 推文解析与抓取 ---------- */

export function parseTweetUrl(input) {
  const s = String(input || '').trim();
  if (!s) return null;
  let url;
  try { url = new URL(s); } catch { return null; }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return null;
  const host = url.hostname.toLowerCase().replace(/^(www|mobile)\./, '');
  if (host !== 'x.com' && host !== 'twitter.com') return null;
  const m = url.pathname.match(/^\/([A-Za-z0-9_]{1,15})\/status\/(\d{1,25})/);
  if (!m) return null;
  return { user: m[1], id: m[2], url: `https://x.com/${m[1]}/status/${m[2]}` };
}

async function fetchJson(url) {
  const r = await fetch(url, {
    headers: { 'User-Agent': 'BasaltVerifier/1.0 (+https://basaltpq.com)', Accept: 'application/json' },
    signal: AbortSignal.timeout(12000),
  });
  if (r.status === 404) return { notFound: true };
  if (!r.ok) throw new Error('HTTP ' + r.status);
  return await r.json();
}

/* 依次尝试 fxtwitter、vxtwitter 两个公开的推文 JSON 接口。
   只取核对需要的字段：作者、正文、发布时间、是否转推。 */
export async function fetchTweet(id) {
  const errors = [];
  // 1) fxtwitter：/status/<id> 不需要用户名，作者以返回为准
  try {
    const j = await fetchJson(`https://api.fxtwitter.com/status/${id}`);
    if (j.notFound || j.code === 404) throw Object.assign(new Error('not found'), { notFound: true });
    if (j.code === 200 && j.tweet) {
      const t = j.tweet;
      const text = [t.text || '', (t.raw_text && t.raw_text.text) || ''].join('\n');
      const createdTs = Number(t.created_timestamp) || Math.floor(Date.parse(t.created_at) / 1000) || 0;
      return {
        source: 'fxtwitter',
        id: String(t.id || id),
        handle: (t.author && t.author.screen_name) || '',
        text,
        createdTs,
        isRetweet: /^RT\s+@/i.test(String(t.text || '').trim()),
        replyingTo: t.replying_to || null,
        url: t.url || `https://x.com/i/status/${id}`,
      };
    }
    throw new Error(j.message || 'unexpected response');
  } catch (e) {
    if (e.notFound) throw new ApiError(404, 'TWEET_NOT_FOUND', '找不到这条推文（可能已删除、设为私密，或链接不对）');
    errors.push('fxtwitter: ' + (e && e.message || e));
  }
  // 2) vxtwitter 兜底
  try {
    const j = await fetchJson(`https://api.vxtwitter.com/i/status/${id}`);
    if (j.notFound) throw new ApiError(404, 'TWEET_NOT_FOUND', '找不到这条推文（可能已删除、设为私密，或链接不对）');
    if (!j || typeof j.text !== 'string') throw new Error('unexpected response');
    return {
      source: 'vxtwitter',
      id: String(j.tweetID || id),
      handle: j.user_screen_name || '',
      text: j.text,
      createdTs: Number(j.date_epoch) || 0,
      isRetweet: /^RT\s+@/i.test(j.text.trim()),
      replyingTo: j.replyingTo || null,
      url: `https://x.com/${j.user_screen_name}/status/${id}`,
    };
  } catch (e) {
    if (e instanceof ApiError) throw e;
    errors.push('vxtwitter: ' + (e && e.message || e));
  }
  throw new ApiError(502, 'TWEET_FETCH_FAILED', '暂时抓取不到这条推文，请稍后再试（' + errors.join('; ') + '）');
}

/* ---------- 核对 ---------- */

const nowMs = () => Date.now();

export function checkTweetContent(tweet, ss58, addrHex, urlUser) {
  if (tweet.handle && urlUser && tweet.handle.toLowerCase() !== urlUser.toLowerCase()) {
    throw new ApiError(422, 'TWEET_AUTHOR_MISMATCH', `推文作者是 @${tweet.handle}，和链接里的 @${urlUser} 不一致，请粘贴自己那条推文的链接`);
  }
  if (tweet.isRetweet) {
    throw new ApiError(422, 'TWEET_IS_RETWEET', '这是一条转推，请自己发一条原创推文（转推不算）');
  }
  const text = tweet.text || '';
  // 推文里出现的合法 Basalt 地址必须恰好只有提交的那一个
  const found = findBasaltAddresses(text);
  if (!found.length) {
    throw new ApiError(422, 'MISSING_ADDRESS', '推文正文里没有找到有效的 Basalt 地址，请确认地址完整复制进去了');
  }
  if (found.length > 1) {
    throw new ApiError(422, 'MULTIPLE_ADDRESSES', '推文里出现了多个钱包地址，请只保留你自己的那一个地址');
  }
  if (found[0] !== ss58) {
    throw new ApiError(422, 'ADDRESS_MISMATCH', `推文里的地址是 ${found[0].slice(0, 8)}…，和你提交的地址 ${ss58.slice(0, 8)}… 不一致`);
  }
  if (!text.includes(ss58)) {
    throw new ApiError(422, 'MISSING_ADDRESS', '推文正文里没有找到你的地址（需与提交的地址完全一致）');
  }
  if (!/basaltpq\.com/i.test(text)) {
    throw new ApiError(422, 'MISSING_SITE', '推文正文里没有找到官网 basaltpq.com');
  }
  // 内容核对完再看时间：这样「推文里没带地址」比「太旧」更早报出来，用户更好改
  if (!tweet.createdTs) {
    throw new ApiError(502, 'TWEET_FETCH_FAILED', '读不到这条推文的发布时间，请稍后再试');
  }
  const age = nowMs() - tweet.createdTs * 1000;
  if (age > TWEET_MAX_AGE_MS) {
    throw new ApiError(422, 'TWEET_TOO_OLD', `这条推文发布于 ${Math.floor(age / 86400000)} 天前，超过了 ${TWEET_MAX_AGE_MS / 86400000} 天有效期，请重新发一条新推文`);
  }
  if (age < -5 * 60_000) {
    throw new ApiError(422, 'TWEET_TIME_INVALID', '推文时间异常，请稍后再试');
  }
}

/* 完整流程（串行执行，避免同一推文/账号并发绕过检查） */
async function verifyAndGrant(body, ip) {
  const ss58 = String(body.address || body.addr || '').trim();
  const tweetUrl = String(body.tweetUrl || body.url || '').trim();

  const parsed = parseTweetUrl(tweetUrl);
  if (!parsed) {
    throw new ApiError(400, 'INVALID_URL', '推文链接格式不对，应形如 https://x.com/用户名/status/1234567890123456789');
  }
  let addr;
  try { addr = decodeAddress(ss58); }
  catch (e) { throw new ApiError(400, 'INVALID_ADDRESS', '钱包地址无效：' + e.message); }
  const addrHex = [...addr].map(x => x.toString(16).padStart(2, '0')).join('');

  const tweet = await fetchTweet(parsed.id);
  checkTweetContent(tweet, ss58, addrHex, parsed.user);

  const now = nowMs();

  // 链上状态：推广额度 + 上次领取（两档共用冷却）
  const chainPromo = await readPromotion(RPC_URL, addr);
  const chainBlock = await currentBlock(RPC_URL);
  const lastClaim = await readLastClaim(RPC_URL, addr);
  const cd = cooldownInfo(chainBlock, lastClaim);
  const waitNote = cd.left > 0
    ? '你已在区块 #' + lastClaim + ' 领过一次（两档共用 24 小时冷却），还需约 ' + waitZh(cd.left) + '才能领取；额度会自动保留，不用重新发推'
    : '去「领取」页领取 1–5 BSLT';

  // 1) 同一条推文只能验证一次
  const usedTweet = state.tweets[tweet.id];
  if (usedTweet) {
    if (usedTweet.address === ss58) {
      return {
        ok: true, already: true, granted: true, block: usedTweet.block, expiresAt: usedTweet.expiresAt,
        txHash: usedTweet.txHash, cooldownLeft: cd.left, cooldownEndsAt: cd.endsAt,
        message: '这条推文已经验证通过，推广额度已开通（区块 #' + usedTweet.block + '）。' + waitNote,
      };
    }
    throw new ApiError(409, 'TWEET_USED', '这条推文已经被其他地址使用过了，同一条推文只能验证一次');
  }

  // 2) 同一 X 账号 24h 内只能为一个地址申请
  const hKey = (tweet.handle || parsed.user).toLowerCase();
  const hRec = state.handles[hKey];
  if (hRec && hRec.address !== ss58 && now - hRec.lastAt < HANDLE_WINDOW_MS) {
    const leftH = Math.ceil((HANDLE_WINDOW_MS - (now - hRec.lastAt)) / 3600000);
    throw new ApiError(429, 'HANDLE_COOLDOWN', `@${hKey} 在 ${HANDLE_WINDOW_MS / 3600000} 小时内已经为另一个地址申请过了，约 ${leftH} 小时后再试`);
  }

  // 3) 同一地址的冷却 + 链上是否已有有效额度
  if (chainPromo !== null && chainBlock <= chainPromo + PROMO_TTL) {
    return {
      ok: true, already: true, granted: true, block: chainPromo, expiresAt: chainPromo + PROMO_TTL,
      cooldownLeft: cd.left, cooldownEndsAt: cd.endsAt,
      message: '这个地址已经有有效的推广额度（区块 #' + chainPromo + '）。' + waitNote,
    };
  }
  const aRec = state.addresses[addrHex];
  if (aRec && now - aRec.lastAt < ADDRESS_WINDOW_MS) {
    const leftH = Math.ceil((ADDRESS_WINDOW_MS - (now - aRec.lastAt)) / 3600000);
    throw new ApiError(409, 'ADDRESS_COOLDOWN', `这个地址 ${ADDRESS_WINDOW_MS / 3600000} 小时内已经开通过一次推广额度，约 ${leftH} 小时后再试`);
  }

  if (DRY_RUN) {
    log('dry_run_pass', { ip, ss58, tweetId: tweet.id, handle: hKey });
    return { ok: true, dryRun: true, granted: false, message: '核对通过（演练模式，未上链）' };
  }

  // 4) 上链开通
  const hot = await readAccount(RPC_URL, promo.addr);
  if (hot.free < MIN_HOT_BALANCE) {
    log('hot_wallet_low', { balance: String(hot.free) });
    throw new ApiError(503, 'HOT_WALLET_EMPTY', '验证服务热钱包余额不足，暂时无法开通额度，请联系官方 @basalt_l1');
  }
  let g;
  try {
    g = await grantPromotion(RPC_URL, mnemonic, promo, addr, m => log('grant_note', { note: m }));
  } catch (e) {
    log('grant_failed', { ip, ss58, tweetId: tweet.id, error: String(e && e.message || e) });
    throw new ApiError(502, 'GRANT_FAILED', '链上开通失败：' + String(e && e.message || e));
  }

  const rec = {
    handle: tweet.handle || parsed.user,
    address: ss58,
    addressHex: addrHex,
    tweetId: tweet.id,
    tweetUrl: `https://x.com/${tweet.handle || parsed.user}/status/${tweet.id}`,
    tweetText: tweet.text.slice(0, 500),
    tweetCreatedAt: tweet.createdTs,
    verifiedAt: now,
    block: g.block,
    expiresAt: g.expiresAt,
    txHash: g.txHash,
  };
  state.tweets[tweet.id] = rec;
  state.handles[hKey] = { lastAt: now, address: ss58, tweetId: tweet.id };
  state.addresses[addrHex] = { lastAt: now, address: ss58, tweetId: tweet.id, block: g.block, expiresAt: g.expiresAt, txHash: g.txHash };
  state.stats.verified = (state.stats.verified || 0) + 1;
  pruneState(now);
  saveState();
  log('granted', { ip, ss58, tweetId: tweet.id, handle: hKey, block: g.block, txHash: g.txHash });

  return {
    ok: true,
    granted: true,
    already: false,
    block: g.block,
    expiresAt: g.expiresAt,
    txHash: g.txHash,
    cooldownLeft: cd.left,
    cooldownEndsAt: cd.endsAt,
    lastClaim,
    message: '验证通过，推广额度已开通（区块 #' + g.block + '）。' + waitNote,
  };
}

let queue = Promise.resolve();
function serial(fn) {
  const p = queue.then(fn, fn);
  queue = p.catch(() => {});
  return p;
}

/* ---------- 推广额度自动续期 ----------
   两档共用 24h 冷却，而额度 TTL 也是 7200 块：用户验证通过时如果正好在冷却中，
   冷却结束前额度可能就到期了（本链上 grant 与冷却等长，窗口可能只剩几十秒）。
   这里在额度快到期时重新 grant_promotion 把有效期往后推，直到用户领掉额度
   （链上 PromotionCredit 被消费、读不到）或超过保留天数。 */
let refreshing = false;
export async function refreshOnce() {
  if (!ready || DRY_RUN || refreshing) return;
  refreshing = true;
  try {
    const now = Date.now();
    const block = await currentBlock(RPC_URL);
    for (const rec of Object.values(state.addresses)) {
      if (!rec || !rec.address || rec.claimed) continue;
      if (now - (rec.lastAt || rec.verifiedAt || 0) > PROMO_KEEP_DAYS * 86400_000) continue;
      const addr = decodeAddress(rec.address);
      const promoAt = await readPromotion(RPC_URL, addr);
      if (promoAt === null) {
        rec.claimed = true;
        saveState();
        log('promo_consumed', { address: rec.address });
        continue;
      }
      if (promoAt + PROMO_TTL - block > PROMO_REFRESH_BLOCKS) continue;
      await serial(async () => {
        const again = await readPromotion(RPC_URL, addr);
        const cur = await currentBlock(RPC_URL);
        if (again === null) { rec.claimed = true; saveState(); return; }
        if (again + PROMO_TTL - cur > PROMO_REFRESH_BLOCKS) return;
        log('refresh_start', { address: rec.address, promoAt: again, left: again + PROMO_TTL - cur });
        const g = await grantPromotion(RPC_URL, mnemonic, promo, addr, m => log('refresh_note', { note: m }));
        rec.expiresAt = g.expiresAt;
        rec.refreshedAt = Date.now();
        rec.refreshes = (rec.refreshes || 0) + 1;
        rec.refreshTx = g.txHash;
        if (rec.tweetId && state.tweets[rec.tweetId]) state.tweets[rec.tweetId].expiresAt = g.expiresAt;
        saveState();
        log('refreshed', { address: rec.address, block: g.block, expiresAt: g.expiresAt, txHash: g.txHash });
      });
    }
  } catch (e) {
    log('refresh_error', { error: String(e && e.message || e) });
  } finally {
    refreshing = false;
  }
}

/* ---------- 限流 ---------- */

const hits = new Map();
function rateLimited(ip) {
  const now = Date.now();
  const arr = (hits.get(ip) || []).filter(t => now - t < RATE_LIMIT.windowMs);
  arr.push(now);
  hits.set(ip, arr);
  if (hits.size > 5000) hits.clear();
  return arr.length > RATE_LIMIT.max;
}

/* ---------- 领取凭证：一设备一地址，一地址一凭证 ---------- */

async function issueClaimCredit(body, ip) {
  const ss58 = String(body && body.address || '').trim();
  const deviceId = String(body && body.deviceId || '').trim();
  if (!/^[A-Za-z0-9._-]{16,128}$/.test(deviceId)) {
    throw new ApiError(400, 'INVALID_DEVICE', '设备标识无效，请更新钱包后重试');
  }
  let addr;
  try { addr = decodeAddress(ss58); }
  catch (e) { throw new ApiError(400, 'INVALID_ADDRESS', '钱包地址无效：' + e.message); }
  const addrHex = [...addr].map(x => x.toString(16).padStart(2, '0')).join('');
  const now = Date.now();

  // 同一设备只能绑定一个地址；同一地址只能绑定一台设备。
  // 这挡住「同一助记词派生 N 个地址，或者清缓存换 deviceId 再领」。
  const dev = state.devices[deviceId];
  if (dev && dev.address !== addrHex) {
    throw new ApiError(409, 'DEVICE_BOUND', '这台设备已经绑定了另一个地址，每台设备只能有一份领取资格');
  }
  const adr = state.credAddresses[addrHex];
  if (adr && adr.deviceId !== deviceId) {
    throw new ApiError(409, 'ADDRESS_BOUND', '这个地址已经绑定了另一台设备，不能重复开通领取资格');
  }

  const chainBlock = await currentBlock(RPC_URL);
  const existing = await readClaimCredit(RPC_URL, addr);
  if (existing !== null && chainBlock <= existing + PROMO_TTL) {
    return {
      ok: true, already: true, granted: true, block: existing, expiresAt: existing + PROMO_TTL,
      message: '这个地址已有有效的领取凭证，直接去「领取」页即可。',
    };
  }
  // 已有有效推广额度也能满足链上凭证门槛，不必重复签发
  // 注意：不能叫 promo —— 会遮蔽模块级的 promo（热钱包账户），后面 promo.addr 会炸
  const promoAt = await readPromotion(RPC_URL, addr);
  if (promoAt !== null && chainBlock <= promoAt + PROMO_TTL) {
    return {
      ok: true, already: true, granted: true, via: 'promotion', block: promoAt, expiresAt: promoAt + PROMO_TTL,
      message: '这个地址已有有效的推广额度，直接去「领取」页即可。',
    };
  }

  // 每日网络限额（放 already 检查之后：已有凭证的请求不新签发、不占名额）。
  // AI 可以无限伪造 deviceId，设备绑定挡不住「假装新设备」——真正稀缺的是
  // 网络出口。每 IP 每天最多签 5 张，同一 /24 网段（机房代理池）每天 20 张。
  const quota = creditIpQuota(ip);
  if (!quota.ok) {
    log('ip_daily_limit', { ip, ss58, deviceId, used: quota.used, subnetUsed: quota.subnetUsed });
    throw new ApiError(429, 'IP_DAILY_LIMIT',
      '今日该网络的领取名额已用完（每个网络每天最多 ' + IP_DAILY_CREDIT_LIMIT + ' 份领取资格），请明天再来');
  }

  const hot = await readAccount(RPC_URL, promo.addr);
  if (hot.free < MIN_HOT_BALANCE) {
    log('hot_wallet_low', { balance: String(hot.free) });
    throw new ApiError(503, 'HOT_WALLET_EMPTY', '验证服务热钱包余额不足，暂时无法签发凭证');
  }

  let g;
  try {
    g = await grantClaimCredit(RPC_URL, mnemonic, promo, addr, m => log('credit_note', { note: m }));
  } catch (e) {
    log('credit_failed', { ip, ss58, deviceId, error: String(e && e.message || e) });
    throw new ApiError(502, 'GRANT_FAILED', '链上签发凭证失败：' + String(e && e.message || e));
  }

  state.devices[deviceId] = { address: addrHex, ss58, lastAt: now, txHash: g.txHash };
  state.credAddresses[addrHex] = { deviceId, ss58, lastAt: now, txHash: g.txHash };
  countCreditIssued(ip);
  state.stats.credentials = (state.stats.credentials || 0) + 1;
  saveState();
  log('credit_granted', { ip, ss58, deviceId, block: g.block, txHash: g.txHash });
  return {
    ok: true, granted: true, already: false, block: g.block, expiresAt: g.expiresAt,
    txHash: g.txHash, message: '领取凭证已签发，直接去「领取」页领取 0.01 – 0.05 BSLT。',
  };
}

/* ---------- HTTP ---------- */

function sendJson(res, status, obj) {
  const body = JSON.stringify(obj);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Access-Control-Allow-Origin': '*',
    'Access-Control-Allow-Methods': 'GET,POST,OPTIONS',
    'Access-Control-Allow-Headers': 'Content-Type',
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readBody(req, limit = 8192) {
  return new Promise((resolve, reject) => {
    let n = 0;
    const chunks = [];
    req.on('data', c => {
      n += c.length;
      if (n > limit) { reject(new ApiError(413, 'TOO_LARGE', '请求太大')); req.destroy(); return; }
      chunks.push(c);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

async function handle(req, res) {
  const u = new URL(req.url, 'http://localhost');
  const ip = String(req.headers['cf-connecting-ip'] || req.socket.remoteAddress || '').trim();

  if (req.method === 'OPTIONS') {
    res.writeHead(204, {
      'Access-Control-Allow-Origin': '*',
      'Access-Control-Allow-Methods': 'GET,POST,OPTIONS',
      'Access-Control-Allow-Headers': 'Content-Type',
      'Access-Control-Max-Age': '86400',
    });
    return res.end();
  }

  if (req.method === 'GET' && u.pathname === '/api/health') {
    if (!ready) return sendJson(res, 503, { ok: false, code: 'NOT_READY', error: startError || '服务启动中' });
    let block = null, hot = null;
    try { block = await currentBlock(RPC_URL); } catch { /* 节点暂时不可用 */ }
    try { hot = (await readAccount(RPC_URL, promo.addr)).free; } catch { /* 同上 */ }
    return sendJson(res, 200, {
      ok: true,
      service: 'basalt-tweet-verifier',
      version: 1,
      dryRun: DRY_RUN,
      authority: promo.ss58,
      block,
      hotBalance: hot === null ? null : Number(hot) / 1e12,
      stats: {
        verified: state.stats.verified || 0,
        rejected: state.stats.rejected || 0,
        credentials: state.stats.credentials || 0,
        devices: Object.keys(state.devices).length,
        tweets: Object.keys(state.tweets).length,
        startedAt: state.stats.startedAt,
      },
      rules: {
        tweetMaxAgeDays: TWEET_MAX_AGE_MS / 86400000,
        handleWindowHours: HANDLE_WINDOW_MS / 3600000,
        addressWindowHours: ADDRESS_WINDOW_MS / 3600000,
        promotionTtlBlocks: PROMO_TTL,
        cooldownBlocks: COOLDOWN,
        promoRefreshBlocks: PROMO_REFRESH_BLOCKS,
        promoKeepDays: PROMO_KEEP_DAYS,
      },
    });
  }

  if (req.method === 'GET' && u.pathname === '/api/status') {
    const ss58 = String(u.searchParams.get('address') || '').trim();
    let addr;
    try { addr = decodeAddress(ss58); }
    catch (e) { return sendJson(res, 400, { ok: false, code: 'INVALID_ADDRESS', error: e.message }); }
    const addrHex = [...addr].map(x => x.toString(16).padStart(2, '0')).join('');
    const rec = state.addresses[addrHex] || null;
    let block = null, promoAt = null, lastClaim = null;
    try {
      block = await currentBlock(RPC_URL);
      promoAt = await readPromotion(RPC_URL, addr);
      lastClaim = await readLastClaim(RPC_URL, addr);
    } catch (e) {
      return sendJson(res, 502, { ok: false, code: 'RPC_ERROR', error: String(e && e.message || e) });
    }
    const live = promoAt !== null && block <= promoAt + PROMO_TTL;
    const cd = cooldownInfo(block, lastClaim);
    return sendJson(res, 200, {
      ok: true,
      address: ss58,
      verified: !!rec || live,
      live,
      grantedAt: promoAt,
      expiresAt: promoAt === null ? null : promoAt + PROMO_TTL,
      lastClaim,
      cooldownLeft: cd.left,
      cooldownEndsAt: cd.endsAt,
      block,
      record: rec ? { tweetUrl: rec.tweetUrl, verifiedAt: rec.verifiedAt, txHash: rec.txHash } : null,
    });
  }

  if (req.method === 'POST' && u.pathname === '/api/verify') {
    if (!ready) return sendJson(res, 503, { ok: false, code: 'NOT_READY', error: startError || '服务启动中' });
    if (rateLimited(ip)) {
      return sendJson(res, 429, { ok: false, code: 'RATE_LIMITED', error: '提交太频繁了，请 10 分钟后再试' });
    }
    let body;
    try {
      const raw = await readBody(req);
      body = raw ? JSON.parse(raw) : {};
    } catch (e) {
      return sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: '请求格式不对' });
    }
    try {
      const result = await serial(() => verifyAndGrant(body, ip));
      return sendJson(res, 200, result);
    } catch (e) {
      if (e instanceof ApiError) {
        state.stats.rejected = (state.stats.rejected || 0) + 1;
        log('rejected', { ip, code: e.code, address: body && body.address, tweetUrl: body && body.tweetUrl, error: e.message });
        return sendJson(res, e.status, { ok: false, code: e.code, error: e.message, ...e.extra });
      }
      log('error', { ip, error: String(e && e.stack || e) });
      return sendJson(res, 500, { ok: false, code: 'INTERNAL', error: '服务内部错误：' + String(e && e.message || e) });
    }
  }

  if (req.method === 'POST' && u.pathname === '/api/claim-credit') {
    if (!ready) return sendJson(res, 503, { ok: false, code: 'NOT_READY', error: startError || '服务启动中' });
    if (rateLimited(ip)) {
      return sendJson(res, 429, { ok: false, code: 'RATE_LIMITED', error: '提交太频繁了，请 10 分钟后再试' });
    }
    let body;
    try {
      const raw = await readBody(req);
      body = raw ? JSON.parse(raw) : {};
    } catch (e) {
      return sendJson(res, 400, { ok: false, code: 'BAD_JSON', error: '请求格式不对' });
    }
    try {
      const result = await serial(() => issueClaimCredit(body, ip));
      return sendJson(res, 200, result);
    } catch (e) {
      if (e instanceof ApiError) {
        state.stats.rejected = (state.stats.rejected || 0) + 1;
        log('credit_rejected', { ip, code: e.code, address: body && body.address, error: e.message });
        return sendJson(res, e.status, { ok: false, code: e.code, error: e.message, ...e.extra });
      }
      log('error', { ip, error: String(e && e.stack || e) });
      return sendJson(res, 500, { ok: false, code: 'INTERNAL', error: '服务内部错误：' + String(e && e.message || e) });
    }
  }

  return sendJson(res, 404, { ok: false, code: 'NOT_FOUND', error: 'not found' });
}

/* ---------- 启动 ---------- */

async function main() {
  loadState();
  try {
    await initWasm(WASM_FILE);
    mnemonic = fs.readFileSync(MNEMONIC_FILE, 'utf8').trim();
    if (!mnemonic) throw new Error('助记词文件为空');
    promo = deriveAccount(mnemonic, 0);
    log('startup', { authority: promo.ss58, rpc: RPC_URL, dryRun: DRY_RUN, state: STATE_FILE });
    ready = true;
  } catch (e) {
    startError = String(e && e.message || e);
    log('startup_failed', { error: startError });
  }

  const server = http.createServer((req, res) => {
    handle(req, res).catch(e => {
      log('unhandled', { error: String(e && e.stack || e) });
      try { sendJson(res, 500, { ok: false, code: 'INTERNAL', error: '服务内部错误' }); } catch { /* 连接已断 */ }
    });
  });
  server.listen(PORT, '127.0.0.1', () => log('listening', { port: PORT }));
  // 额度续期巡检：启动 10 秒后跑一次，之后每分钟一次（内部有 ready/DRY_RUN 守卫）
  setTimeout(() => { refreshOnce().catch(() => {}); }, 10_000);
  setInterval(() => { refreshOnce().catch(() => {}); }, 60_000);
  const shutdown = () => { log('shutdown'); server.close(() => process.exit(0)); setTimeout(() => process.exit(0), 1500); };
  process.on('SIGTERM', shutdown);
  process.on('SIGINT', shutdown);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
