// 端到端验证资产管理：create → set_metadata → transfer_keep_alive → 读回元数据/余额
// 编码与 app.html 里的 doCreateAsset / doSend 保持一致。
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const MNEMONIC = readFileSync((process.env.BASALT_MNEMONIC_FILE || '.secrets/e2e.mnemonic'), 'utf8').trim();
const RPC = 'http://127.0.0.1:9944';
const DEST = 'bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R'; // 委员1

const PALLET_ASSETS = 17;
const A_CREATE = 0, A_TRANSFER_KEEP_ALIVE = 9, A_SET_METADATA = 17;

const PREFIX = {
  account:   '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9',
  asset:     '682a59d51ab9e48a8c8cc418ff9708d2d34371a193a751eea5883e9553457b2e',
  assetAcct: '682a59d51ab9e48a8c8cc418ff9708d2b99d880ec681799c0cf30e8886371da9',
  assetMeta: '682a59d51ab9e48a8c8cc418ff9708d2b5f3822e35ca2f31ce3526eab1363fd2',
  nextAsset: '682a59d51ab9e48a8c8cc418ff9708d2641315ccb80c166ca75d4dea3e9be88c',
};

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };

const te = new TextEncoder(), td = new TextDecoder();
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from(h.replace(/^0x/, '').match(/../g) || [], x => parseInt(x, 16));
const bytesLE = (n, len) => { const o = new Uint8Array(len); let v = BigInt(n); for (let i = 0; i < len; i++) { o[i] = Number(v & 0xffn); v >>= 8n; } return o; };
const u32le = n => { const o = new Uint8Array(4); let v = n >>> 0; for (let i = 0; i < 4; i++) { o[i] = v & 0xff; v >>>= 8; } return o; };
const leU32 = b => (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const cat = (...a) => { const n = a.reduce((s, x) => s + x.length, 0); const o = new Uint8Array(n); let k = 0; for (const x of a) { o.set(x, k); k += x.length; } return o; };

function compactU(n) {
  const v = BigInt(n);
  if (v < 64n) return new Uint8Array([Number(v) << 2]);
  if (v < 16384n) { const x = (Number(v) << 2) | 1; return new Uint8Array([x & 0xff, x >> 8]); }
  if (v < 1073741824n) { const x = (Number(v) << 2) | 2; return new Uint8Array([x & 0xff, (x >> 8) & 0xff, (x >> 16) & 0xff, (x >> 24) & 0xff]); }
  let len = 0; let t = v;
  while (t > 0n) { len++; t >>= 8n; }
  if (len < 4) len = 4;
  const out = new Uint8Array(1 + len);
  out[0] = ((len - 4) << 2) | 0b11;
  let x = v;
  for (let i = 0; i < len; i++) { out[1 + i] = Number(x & 0xffn); x >>= 8n; }
  return out;
}

const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function b58decode(s) {
  let n = 0n;
  for (const c of s) { const i = B58.indexOf(c); if (i < 0) throw new Error('bad char'); n = n * 58n + BigInt(i); }
  let hx = n.toString(16); if (hx.length % 2) hx = '0' + hx;
  const pad = s.length - s.replace(/^1+/, '').length;
  return cat(new Uint8Array(pad), fromHex(hx));
}
const decodeAddress = str => { const r = b58decode(str); return r.length === 36 ? r.slice(2, 34) : r.slice(1, 33); };

async function rpc(method, params = []) {
  const r = await fetch(RPC, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
const getStorage = async k => { const r = await rpc('state_getStorage', [k, null]); return r ? fromHex(r) : null; };

/* 等交易池清空再取基线：state_getStorage(null) 读的是 best 块，
   上一轮脚本提交的交易可能还挂在池里，直接读会把基线读脏。 */
async function waitPoolEmpty(maxMs = 90000) {
  const t0 = Date.now();
  while (Date.now() - t0 < maxMs) {
    const p = await rpc('author_pendingExtrinsics', []);
    if (p.length === 0) return;
    await new Promise(r => setTimeout(r, 2000));
  }
}

function mapKeyRaw(prefixHex, key) {
  const prefix = fromHex(prefixHex);
  const pp = put(prefix), kp = put(key);
  const n = W.map_key_raw(pp, prefix.length, kp, key.length);
  const k = result(n);
  W.dealloc(pp, prefix.length); W.dealloc(kp, key.length);
  return '0x' + hex(k);
}
function readVec(b, off) {
  const h = b[off], mode = h & 3;
  let len, p;
  if (mode === 0) { len = h >> 2; p = off + 1; }
  else if (mode === 1) { len = (h | (b[off + 1] << 8)) >> 2; p = off + 2; }
  else if (mode === 2) { len = ((h | (b[off + 1] << 8) | (b[off + 2] << 16) | (b[off + 3] << 24)) >>> 0) >>> 2; p = off + 4; }
  else { const n = (h >> 2) + 4; len = 0; for (let i = 0; i < n; i++) len += b[off + 1 + i] * Math.pow(2, 8 * i); p = off + 1 + n; }
  return { bytes: b.slice(p, p + len), next: p + len };
}
async function readAssetMeta(id) {
  const raw = await getStorage(mapKeyRaw(PREFIX.assetMeta, u32le(id)));
  if (!raw || raw.length < 17) return null;
  const name = readVec(raw, 16), symbol = readVec(raw, name.next);
  return { name: td.decode(name.bytes), symbol: td.decode(symbol.bytes), decimals: raw[symbol.next], frozen: !!raw[symbol.next + 1] };
}
async function readAssetDetail(id) {
  const raw = await getStorage(mapKeyRaw(PREFIX.asset, u32le(id)));
  if (!raw || raw.length < 176) return null;
  return { supply: leU128(raw.slice(128, 144)), minBalance: leU128(raw.slice(160, 176)) };
}
async function readAssetBalance(id, account) {
  const k1 = mapKeyRaw(PREFIX.assetAcct, u32le(id));
  const raw = await getStorage(mapKeyRaw(k1, account));
  return raw && raw.length >= 16 ? leU128(raw.slice(0, 16)) : 0n;
}

// --- 派生 ---
const m = te.encode(MNEMONIC), mp = put(m);
const dn = W.mnemonic_derive(mp, m.length, 0);
W.dealloc(mp, m.length);
const out = result(dn);
const addr = out.slice(0, 32), pubkey = out.slice(32);
const ap = put(addr), sl = W.ss58_encode(ap, 1338), ss58 = td.decode(result(sl));
W.dealloc(ap, 32);

const genesis = await rpc('chain_getBlockHash', [0]);
const rt = await rpc('state_getRuntimeVersion', []);
let nonce = await rpc('system_accountNextIndex', [ss58]);
const g = fromHex(genesis);
console.log('账户', ss58, 'nonce', nonce, 'spec', rt.specVersion, 'txv', rt.transactionVersion);

async function submit(call) {
  const extra = cat(new Uint8Array([0x00]), compactU(nonce), compactU(0n), new Uint8Array([0x00]));
  const payload = cat(call, extra, bytesLE(rt.specVersion, 4), bytesLE(rt.transactionVersion, 4), g, g, new Uint8Array([0x00]));
  const m2 = te.encode(MNEMONIC);
  const mp2 = put(m2), pp = put(payload);
  const sn = W.sign_message(mp2, m2.length, 0, pp, payload.length);
  W.dealloc(mp2, m2.length); W.dealloc(pp, payload.length);
  const sig = result(sn);
  const inner = cat(new Uint8Array([0x84, 0x00]), addr, new Uint8Array([0x00]), sig, pubkey, extra, call);
  const framed = cat(compactU(inner.length), inner);
  const h = await rpc('author_submitExtrinsic', ['0x' + hex(framed)]);
  console.log('  submitted', h.slice(0, 18) + '… (nonce ' + nonce + ')');
  nonce += 1;
  return h;
}

// --- 1. 选资产 id：优先复用已有的 bUSD，没有才新建 ---
// spec 154 起 genesis 设了 next_asset_id=Some(1) 且 CallbackHandle=AutoIncAssetId，
// create 会校验并自增；spec 153 的旧链上该 storage 为 null，既不约束也不自增。
// 脚本要能跑在两种链上，所以 id 仍然自己算，不依赖链上值。
await waitPoolEmpty();
const NAME = 'Basalt Dollar', SYMBOL = 'bUSD', DEC = 6;
let id = 0;
for (let i = 1; i <= 30; i++) {
  const m = await readAssetMeta(i);
  if (m && m.symbol === SYMBOL) id = i;         // 取 id 最大的那个
}
const reuse = id > 0;
if (!reuse) { id = 1; while (await readAssetDetail(id)) id++; }
console.log((reuse ? '复用已有资产 id = ' : '新建资产 id = ') + id);

if (!reuse) {
  const MIN_BALANCE = 1000n;                    // 0.001 bUSD
  console.log(`\n[1] create(id=${id}, admin=自己, min_balance=${MIN_BALANCE})`);
  await submit(cat(new Uint8Array([PALLET_ASSETS, A_CREATE]), u32le(id), new Uint8Array([0x00]), addr, bytesLE(MIN_BALANCE, 16)));

  const nb = te.encode(NAME), sb = te.encode(SYMBOL);
  console.log('[2] set_metadata');
  await submit(cat(new Uint8Array([PALLET_ASSETS, A_SET_METADATA]), u32le(id),
    compactU(nb.length), nb, compactU(sb.length), sb, new Uint8Array([DEC])));

  await new Promise(r => setTimeout(r, 9000));
}

// --- 2. 读回元数据 ---
const meta = await readAssetMeta(id);
const det = await readAssetDetail(id);
console.log('\n[3] 读回元数据:', meta);
console.log('    读回资产详情:', det, 'supply=', det ? det.supply.toString() : '-');

if (!meta || meta.symbol !== SYMBOL || meta.decimals !== DEC) {
  console.log('❌ 元数据不符合预期');
  process.exit(1);
}
console.log(reuse ? '✅ 复用资产元数据正常' : '✅ create + set_metadata 上链成功');

// --- 5. 给自己 mint 1000 bUSD，再转 5 给委员1 ---
console.log('\n[4] mint 1000 bUSD 给自己');
const beforeMint = await readAssetBalance(id, addr);
await submit(cat(new Uint8Array([PALLET_ASSETS, 6]), u32le(id), new Uint8Array([0x00]), addr, compactU(1000n * 10n ** 6n)));
// 轮询而不是死等：state_getStorage(null) 读的是 best 块，交易可能还没进块
let myBal = beforeMint;
for (let i = 0; i < 20 && myBal === beforeMint; i++) {
  await new Promise(r => setTimeout(r, 2000));
  myBal = await readAssetBalance(id, addr);
}
console.log('    我的 bUSD 余额:', myBal.toString(), '（mint 前 ' + beforeMint.toString() + '）');
if (myBal !== beforeMint + 1000n * 10n ** 6n) { console.log('❌ mint 没生效'); process.exit(1); }

console.log('[5] transfer_keep_alive 5 bUSD 给委员1');
const destAcct = decodeAddress(DEST);
const beforeMine = await readAssetBalance(id, addr);
const beforeDest = await readAssetBalance(id, destAcct);
await submit(cat(new Uint8Array([PALLET_ASSETS, A_TRANSFER_KEEP_ALIVE]), u32le(id),
  new Uint8Array([0x00]), destAcct, compactU(5n * 10n ** 6n)));

// 出块 12 秒，固定 sleep 不够；轮询到余额真的变了为止
myBal = beforeMine;
let destBal = beforeDest;
for (let i = 0; i < 20 && myBal === beforeMine; i++) {
  await new Promise(r => setTimeout(r, 2000));
  myBal = await readAssetBalance(id, addr);
  destBal = await readAssetBalance(id, destAcct);
}
console.log('\n[6] 最终余额  我:', myBal.toString(), ' 委员1:', destBal.toString());
const ok = myBal === beforeMine - 5n * 10n ** 6n && destBal === beforeDest + 5n * 10n ** 6n;
console.log(ok ? '✅ 代币转账成功' : `❌ 余额不符（预期 ${beforeMine - 5n * 10n ** 6n} / ${beforeDest + 5n * 10n ** 6n}）`);
