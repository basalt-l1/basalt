// Basalt（玄武）链上工具：wasm 密钥派生 / 签名 / 组帧 / RPC / 推广额度
// 与钱包 basalt-wallet/src/app.html 里的实现保持一致（同一份 wasm、同一套交易格式）。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));

export const UNIT = 1000000000000n;           // 1 BSLT = 10^12
export const SS58_PREFIX = 1338;
export const PROMO_TTL = 7200;                // 推广额度有效期（块）
export const COOLDOWN = 7200;                 // 两档共用冷却（块，与 runtime Cooldown 一致）
export const PALLET_BALANCES = 2;
export const CALL_TRANSFER_KEEP_ALIVE = 3;
export const PALLET_FREE_CLAIM = 29;
export const CALL_GRANT_PROMOTION = 2;
export const CALL_GRANT_CLAIM_CREDIT = 5;
export const XT_SIGNED_V4 = 0x84;

export const PREFIX = {
  account:   '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9',
  claimedBy: '4ded256cea16408d3abac35cbce33b1183ea1a1882d77b807791b28dabfbf4f0',
  lastClaim: '4ded256cea16408d3abac35cbce33b11c72dd47f67a8e1912687fc2b03efa7e2',
  promotion: '4ded256cea16408d3abac35cbce33b11f6437f7f31702ddb40c4e2f2c0eaed35',
  claimCredit: '4ded256cea16408d3abac35cbce33b116dc658dc302f2fcfa58ca5f6960f049d',
};

let W = null;
const td = new TextDecoder();
const te = new TextEncoder();
const mem = () => new Uint8Array(W.memory.buffer);
const view = (p, n) => mem().slice(p, p + n);

export const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
export const fromHex = h => Uint8Array.from((String(h).replace(/^0x/, '').match(/../g) || []), x => parseInt(x, 16));
export const leU32 = b => ((b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0);
export const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
export const sleep = ms => new Promise(r => setTimeout(r, ms));

export function cat(...arrs) {
  const len = arrs.reduce((s, a) => s + a.length, 0);
  const out = new Uint8Array(len);
  let o = 0;
  for (const a of arrs) { out.set(a, o); o += a.length; }
  return out;
}

export function bytesLE(n, len) {
  const o = new Uint8Array(len);
  let v = BigInt(n);
  for (let i = 0; i < len; i++) { o[i] = Number(v & 0xffn); v >>= 8n; }
  return o;
}

export function compactU(n) {
  const v = BigInt(n);
  if (v < 64n) return new Uint8Array([Number(v) << 2]);
  if (v < 16384n) { const x = (Number(v) << 2) | 1; return new Uint8Array([x & 0xff, x >> 8]); }
  if (v < 1073741824n) {
    const x = (Number(v) << 2) | 2;
    return new Uint8Array([x & 0xff, (x >> 8) & 0xff, (x >> 16) & 0xff, (x >> 24) & 0xff]);
  }
  let len = 0, t = v;
  while (t > 0n) { len++; t >>= 8n; }
  if (len < 4) len = 4;
  const out = new Uint8Array(1 + len);
  out[0] = ((len - 4) << 2) | 0b11;
  let x = v;
  for (let i = 0; i < len; i++) { out[1 + i] = Number(x & 0xffn); x >>= 8n; }
  return out;
}

export async function initWasm(wasmFile) {
  const bytes = fs.readFileSync(wasmFile || path.join(HERE, 'basalt_wallet_wasm.wasm'));
  const { instance } = await WebAssembly.instantiate(bytes, {});
  W = instance.exports;
  return W;
}

function put(bytes) {
  const p = W.alloc(bytes.length);
  mem().set(bytes, p);
  return p;
}
function result(n) { return view(W.result_ptr(), n); }

/* ---------- 地址 ---------- */

const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function b58decode(s) {
  let n = 0n;
  for (const c of s) {
    const i = B58.indexOf(c);
    if (i < 0) throw new Error('地址里有非法字符');
    n = n * 58n + BigInt(i);
  }
  let hx = n.toString(16);
  if (hx.length % 2) hx = '0' + hx;
  const pad = s.length - s.replace(/^1+/, '').length;
  return cat(new Uint8Array(pad), fromHex(hx));
}

export function ss58Encode(addr) {
  const ap = put(addr);
  const n = W.ss58_encode(ap, SS58_PREFIX);
  const s = td.decode(result(n));
  W.dealloc(ap, 32);
  return s;
}

/* 解码 + 回环校验；只接受 Basalt 前缀 1338 的地址。 */
export function decodeAddress(str) {
  const s = String(str || '').trim();
  if (!s) throw new Error('地址为空');
  const raw = b58decode(s);
  let prefix, addr;
  if (raw.length === 36) {
    prefix = ((raw[0] & 0b00111111) << 2) | (raw[1] >> 6) | ((raw[1] & 0b1111) << 8);
    addr = raw.slice(2, 34);
  } else if (raw.length === 35) {
    prefix = raw[0];
    addr = raw.slice(1, 33);
  } else {
    throw new Error('地址长度不对');
  }
  if (prefix !== SS58_PREFIX) throw new Error('不是 Basalt 地址（前缀应为 1338）');
  if (ss58Encode(addr) !== s) throw new Error('地址校验失败（可能打错了）');
  return addr;
}

/* 从任意文本里找出所有「合法的 Basalt 地址」，用于防止一条推文挂多个地址 */
export function findBasaltAddresses(text) {
  const out = new Set();
  const re = /[1-9A-HJ-NP-Za-km-z]{45,52}/g;
  let m;
  while ((m = re.exec(text))) {
    try { decodeAddress(m[0]); out.add(m[0]); } catch { /* 不是地址 */ }
  }
  return [...out];
}

export function deriveAccount(mnemonic, index = 0) {
  const m = te.encode(mnemonic);
  const mp = put(m);
  const n = W.mnemonic_derive(mp, m.length, index);
  W.dealloc(mp, m.length);
  if (!n) throw new Error('助记词派生失败');
  const out = result(n);
  const addr = out.slice(0, 32);
  const pubkey = out.slice(32);
  return { addr, pubkey, ss58: ss58Encode(addr), index };
}

/* ---------- RPC ---------- */

let rpcId = 1;
export async function rpc(url, method, params = []) {
  const res = await fetch(url, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: rpcId++, jsonrpc: '2.0', method, params }),
    signal: AbortSignal.timeout(20000),
  });
  if (!res.ok) throw new Error('RPC HTTP ' + res.status);
  const j = await res.json();
  if (j.error) throw new Error(j.error.message || JSON.stringify(j.error));
  return j.result;
}

export async function getStorage(url, key) {
  const r = await rpc(url, 'state_getStorage', [key, null]);
  return r ? fromHex(r) : null;
}

export function mapKey(prefixHex, account) {
  const pp = put(fromHex(prefixHex));
  const ap = put(account);
  const n = W.map_key(pp, ap);
  const k = result(n);
  W.dealloc(pp, 32);
  W.dealloc(ap, 32);
  return '0x' + hex(k);
}

export async function readAccount(url, addr) {
  const raw = await getStorage(url, mapKey(PREFIX.account, addr));
  if (!raw) return { nonce: 0, free: 0n };
  return { nonce: leU32(raw.slice(0, 4)), free: leU128(raw.slice(16, 32)) };
}

export async function readPromotion(url, addr) {
  const raw = await getStorage(url, mapKey(PREFIX.promotion, addr));
  return raw && raw.length >= 4 ? leU32(raw) : null;
}

export async function readClaimCredit(url, addr) {
  const raw = await getStorage(url, mapKey(PREFIX.claimCredit, addr));
  return raw && raw.length >= 4 ? leU32(raw) : null;
}

export async function readClaim(url, addr) {
  const raw = await getStorage(url, mapKey(PREFIX.claimedBy, addr));
  return raw ? leU128(raw) : 0n;
}

export async function readLastClaim(url, addr) {
  const raw = await getStorage(url, mapKey(PREFIX.lastClaim, addr));
  return raw && raw.length >= 4 ? leU32(raw) : null;
}

export async function currentBlock(url) {
  const h = await rpc(url, 'chain_getHeader', []);
  return Number(BigInt(h.number));
}

/* ---------- 组帧 / 签名 ---------- */

export function signPayload(mnemonic, payload, index) {
  const m = te.encode(mnemonic);
  const mp = put(m);
  const pp = put(payload);
  const n = W.sign_message(mp, m.length, index, pp, payload.length);
  W.dealloc(mp, m.length);
  W.dealloc(pp, payload.length);
  if (!n) throw new Error('签名失败');
  return result(n);
}

const IV = [
  0x6a09e667f3bcc908n, 0xbb67ae8584caa73bn, 0x3c6ef372fe94f82bn, 0xa54ff53a5f1d36f1n,
  0x510e527fade682d1n, 0x9b05688c2b3e6c1fn, 0x1f83d9abfb41bd6bn, 0x5be0cd19137e2179n,
];
const M64 = 0xffffffffffffffffn;
const SIGMA = [
  [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15],
  [14,10,4,8,9,15,13,6,1,12,0,2,11,7,5,3],
  [11,8,12,0,5,2,15,13,10,14,3,6,7,1,9,4],
  [7,9,3,1,13,12,11,14,2,6,5,10,4,0,15,8],
  [9,0,5,7,2,4,10,15,14,1,11,12,6,8,3,13],
  [2,12,6,10,0,11,8,3,4,13,7,5,15,14,1,9],
  [12,5,1,15,14,13,4,10,0,7,6,3,9,2,8,11],
  [13,11,7,14,12,1,3,9,5,0,15,4,8,6,2,10],
  [6,15,14,9,11,3,0,8,12,2,13,7,1,4,10,5],
  [10,2,8,4,7,6,1,5,15,11,9,14,3,12,13,0],
];
const rotr = (x, n) => ((x >> n) | (x << (64n - n))) & M64;

function compress(h, block, t, last) {
  const v = h.slice();
  for (let i = 0; i < 8; i++) v.push(IV[i]);
  v[12] ^= t & M64;
  v[13] ^= (t >> 64n) & M64;
  if (last) v[14] ^= M64;
  const m = new Array(16);
  for (let i = 0; i < 16; i++) m[i] = block.readBigUInt64LE(i * 8);
  const G = (a, b, c, d, x, y) => {
    v[a] = (v[a] + v[b] + x) & M64; v[d] = rotr(v[d] ^ v[a], 32n);
    v[c] = (v[c] + v[d]) & M64; v[b] = rotr(v[b] ^ v[c], 24n);
    v[a] = (v[a] + v[b] + y) & M64; v[d] = rotr(v[d] ^ v[a], 16n);
    v[c] = (v[c] + v[d]) & M64; v[b] = rotr(v[b] ^ v[c], 63n);
  };
  for (let r = 0; r < 12; r++) {
    const s = SIGMA[r % 10];
    G(0, 4, 8, 12, m[s[0]], m[s[1]]);
    G(1, 5, 9, 13, m[s[2]], m[s[3]]);
    G(2, 6, 10, 14, m[s[4]], m[s[5]]);
    G(3, 7, 11, 15, m[s[6]], m[s[7]]);
    G(0, 5, 10, 15, m[s[8]], m[s[9]]);
    G(1, 6, 11, 12, m[s[10]], m[s[11]]);
    G(2, 7, 8, 13, m[s[12]], m[s[13]]);
    G(3, 4, 9, 14, m[s[14]], m[s[15]]);
  }
  for (let i = 0; i < 8; i++) h[i] = (h[i] ^ v[i] ^ v[i + 8]) & M64;
}

function blake2b(data, outLen = 32) {
  const buf = Buffer.isBuffer(data) ? data : Buffer.from(data);
  const h = IV.slice();
  h[0] ^= 0x01010000n ^ BigInt(outLen);
  let t = 0n;
  let off = 0;
  if (buf.length === 0) {
    compress(h, Buffer.alloc(128), 0n, true);
  } else {
    while (off + 128 < buf.length) {
      t += 128n;
      compress(h, buf.subarray(off, off + 128), t, false);
      off += 128;
    }
    const last = Buffer.alloc(128);
    buf.copy(last, 0, off);
    t += BigInt(buf.length - off);
    compress(h, last, t, true);
  }
  const out = Buffer.alloc(64);
  for (let i = 0; i < 8; i++) out.writeBigUInt64LE(h[i], i * 8);
  return out.subarray(0, outLen);
}

/* 与钱包完全相同的交易格式：
   0x84 0x00 ‖ addr32 ‖ 0x00 ‖ sig(4627) ‖ pubkey(2592) ‖ extra ‖ call，
   extra = era(0x00) ‖ compact(nonce) ‖ compact(tip) ‖ metadataHash(0x00)，
   payload = call ‖ extra ‖ specVersion u32le ‖ txVersion u32le ‖ genesis ‖ genesis ‖ 0x00。 */
export function buildExtrinsic(call, nonce, signer, mnemonic, rt, genesisHex) {
  const extra = cat(
    new Uint8Array([0x00]),
    compactU(nonce),
    compactU(0n),
    new Uint8Array([0x00]),
  );
  const genesis = fromHex(genesisHex);
  const payload = cat(
    call, extra,
    bytesLE(rt.specVersion, 4),
    bytesLE(rt.transactionVersion, 4),
    genesis, genesis,
    new Uint8Array([0x00]),
  );
  // sp-runtime 45：payload > 256 字节时，验签方对 blake2_256(payload) 验签
  const signTarget = payload.length > 256 ? blake2b(payload, 32) : payload;
  const sig = signPayload(mnemonic, signTarget, signer.index);
  const xt = cat(
    new Uint8Array([XT_SIGNED_V4, 0x00]),
    signer.addr,
    new Uint8Array([0x00]),
    sig,
    signer.pubkey,
    extra,
    call,
  );
  return cat(compactU(xt.length), xt);
}

/* 把 system_dryRun 的返回值翻译成一句人话；成功返回 null。 */
export function decodeDryRun(hexStr) {
  const b = fromHex(hexStr);
  if (b.length >= 2 && b[0] === 0 && b[1] === 0) return null;
  const nameOf = i => ['Other', 'CannotLookup', 'BadOrigin', 'Module', 'ConsumerRemaining',
    'NoProviders', 'TooManyConsumers', 'Token', 'Arithmetic', 'Transactional', 'Exhausted',
    'Corruption', 'Unavailable', 'RootNotAllowed', 'Trie'][i] || ('#' + i);
  const FREE_CLAIM_ERR = ['CooldownActive', 'LifetimeCapReached', 'PoolDepleted', 'BlockLimitReached',
    'NoPromotionCredit', 'PromotionCreditExpired', 'ClaimCreditRequired', 'Misconfigured'];
  const decode = (b, off) => {
    const i = b[off];
    if (i === 3) {
      const p = b[off + 1], e = b[off + 2];
      if (p === PALLET_FREE_CLAIM) return 'FreeClaim.' + (FREE_CLAIM_ERR[e] || ('#' + e));
      return `Module(${p}:${e})`;
    }
    return nameOf(i);
  };
  if (b.length >= 2 && b[0] === 0 && b[1] === 1) return '执行失败：' + decode(b, 2);
  if (b[0] === 1) return '交易被拒绝：' + decode(b, 1);
  return '未知结果 0x' + hex(b.slice(0, 8));
}

/* 提交一笔交易并等它上链；success() 返回 true 即算成功。 */
export async function submitAndWait(url, framed, success, timeoutMs = 90000) {
  const hash = await rpc(url, 'author_submitExtrinsic', ['0x' + hex(framed)]);
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    await sleep(3000);
    try { if (await success()) return { txHash: hash, ok: true }; } catch { /* 继续等 */ }
  }
  return { txHash: hash, ok: false };
}

/* 给地址开通推广额度（必须用 PromotionAuthority 的助记词签）。 */
export async function grantPromotion(url, mnemonic, signer, targetAddr, log = () => {}) {
  const [rt, genesis, nonce, blockBefore] = await Promise.all([
    rpc(url, 'state_getRuntimeVersion', []),
    rpc(url, 'chain_getBlockHash', [0]),
    rpc(url, 'system_accountNextIndex', [signer.ss58]),
    currentBlock(url),
  ]);
  const call = cat(new Uint8Array([PALLET_FREE_CLAIM, CALL_GRANT_PROMOTION]), targetAddr);
  const framed = buildExtrinsic(call, BigInt(nonce), signer, mnemonic, rt, genesis);

  // 先预演一遍：节点没开放 system_dryRun 就跳过，交给上链结果判断
  try {
    const dr = await rpc(url, 'system_dryRun', ['0x' + hex(framed)]);
    const err = decodeDryRun(dr);
    if (err) throw new Error('预演失败：' + err);
  } catch (e) {
    const m = String(e && e.message || e);
    if (!/unsafe|not found|not supported|-32601|-32600/i.test(m)) throw e;
    log('节点未开放 system_dryRun，跳过预演');
  }

  const res = await submitAndWait(url, framed, async () => {
    const g = await readPromotion(url, targetAddr);
    return g !== null && g >= blockBefore;
  });
  if (!res.ok) throw new Error('交易已提交但 90 秒内未确认：' + res.txHash);
  const grantedAt = await readPromotion(url, targetAddr);
  return { txHash: res.txHash, block: grantedAt, expiresAt: grantedAt + PROMO_TTL };
}

/* 给地址签发一次性免费领取凭证（FreeClaim.grant_claim_credit，call 5）。 */
export async function grantClaimCredit(url, mnemonic, signer, targetAddr, log = () => {}) {
  const [rt, genesis, nonce, blockBefore] = await Promise.all([
    rpc(url, 'state_getRuntimeVersion', []),
    rpc(url, 'chain_getBlockHash', [0]),
    rpc(url, 'system_accountNextIndex', [signer.ss58]),
    currentBlock(url),
  ]);
  const call = cat(new Uint8Array([PALLET_FREE_CLAIM, CALL_GRANT_CLAIM_CREDIT]), targetAddr);
  const framed = buildExtrinsic(call, BigInt(nonce), signer, mnemonic, rt, genesis);

  try {
    const dr = await rpc(url, 'system_dryRun', ['0x' + hex(framed)]);
    const err = decodeDryRun(dr);
    if (err) throw new Error('预演失败：' + err);
  } catch (e) {
    const m = String(e && e.message || e);
    if (!/unsafe|not found|not supported|-32601|-32600/i.test(m)) throw e;
    log('节点未开放 system_dryRun，跳过预演');
  }

  const res = await submitAndWait(url, framed, async () => {
    const g = await readClaimCredit(url, targetAddr);
    return g !== null && g >= blockBefore;
  });
  if (!res.ok) throw new Error('交易已提交但 90 秒内未确认：' + res.txHash);
  const grantedAt = await readClaimCredit(url, targetAddr);
  return { txHash: res.txHash, block: grantedAt, expiresAt: grantedAt + PROMO_TTL };
}

/* 原生转账（保留账户），用于给热钱包补手续费。 */
export async function transferKeepAlive(url, mnemonic, signer, destAddr, amount, log = () => {}) {
  const [rt, genesis, nonce] = await Promise.all([
    rpc(url, 'state_getRuntimeVersion', []),
    rpc(url, 'chain_getBlockHash', [0]),
    rpc(url, 'system_accountNextIndex', [signer.ss58]),
  ]);
  const call = cat(new Uint8Array([PALLET_BALANCES, CALL_TRANSFER_KEEP_ALIVE, 0x00]), destAddr, compactU(amount));
  const framed = buildExtrinsic(call, BigInt(nonce), signer, mnemonic, rt, genesis);
  const before = (await readAccount(url, destAddr)).free;
  const res = await submitAndWait(url, framed, async () => {
    const now = (await readAccount(url, destAddr)).free;
    return now >= before + amount;
  });
  if (!res.ok) throw new Error('转账已提交但未确认：' + res.txHash);
  return res.txHash;
}
