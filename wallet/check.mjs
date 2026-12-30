// 验证：1) 块里那条 extrinsic 的真实帧前缀  2) 收款方余额是否真的 +1 BSLT
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const RPC = 'http://127.0.0.1:9944';
const DEST = 'bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R';
const SENDER = 'bamcAE1A9yvEMR1x7Z6NUnGbr2gHMP3dazPsRVVvEcdBkjLFj';

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from((h.replace(/^0x/, '')).match(/../g) || [], x => parseInt(x, 16));

const PREFIX_ACCOUNT = '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';

const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function b58decode(s) {
  let n = 0n;
  for (const c of s) { const i = B58.indexOf(c); if (i < 0) throw new Error('bad char'); n = n * 58n + BigInt(i); }
  let hx = n.toString(16); if (hx.length % 2) hx = '0' + hx;
  const pad = s.length - s.replace(/^1+/, '').length;
  const body = fromHex(hx);
  const o = new Uint8Array(pad + body.length); o.set(body, pad); return o;
}
function decodeAddress(str) {
  const raw = b58decode(str);
  if (raw.length === 36) return raw.slice(2, 34);
  if (raw.length === 35) return raw.slice(1, 33);
  throw new Error('bad len ' + raw.length);
}

async function rpc(method, params = []) {
  const r = await fetch(RPC, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}

function mapKey(prefixHex, account) {
  const pp = put(fromHex(prefixHex));
  const ap = put(account);
  const n = W.map_key(pp, ap);
  const k = result(n);
  W.dealloc(pp, 32); W.dealloc(ap, 32);
  return '0x' + hex(k);
}
const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };

async function free(ss58) {
  const key = mapKey(PREFIX_ACCOUNT, decodeAddress(ss58));
  const r = await rpc('state_getStorage', [key, null]);
  if (!r) return 0n;
  const raw = fromHex(r);
  return leU128(raw.slice(16, 32));
}
const fmt = v => (Number(v) / 1e12).toFixed(6);

// --- 1) 看最新块里的 extrinsic 帧前缀 ---
const blk = await rpc('chain_getBlock', []);
const num = parseInt(blk.block.header.number, 16);
console.log(`最新块 #${num}，共 ${blk.block.extrinsics.length} 条 extrinsic`);
for (const x of blk.block.extrinsics) {
  const h = x.replace(/^0x/, '');
  const bytes = fromHex(h);
  // 首字节按 compact 解出长度
  let len, hdr;
  const b0 = bytes[0];
  const mode = b0 & 3;
  if (mode === 0) { len = b0 >> 2; hdr = 1; }
  else if (mode === 1) { len = (b0 | (bytes[1] << 8)) >> 2; hdr = 2; }
  else { len = 0; hdr = 0; }
  console.log(`  前 8 字节 ${h.slice(0, 16)}  总长 ${bytes.length}  compact 解析=${len} (头 ${hdr} 字节)  版本字节=0x${h.slice(hdr * 2, hdr * 2 + 2)}`);
}

// --- 2) 余额 ---
console.log('\n收款方 ' + DEST);
console.log('  余额 :', fmt(await free(DEST)), 'BSLT');
console.log('发送方 ' + SENDER);
console.log('  余额 :', fmt(await free(SENDER)), 'BSLT');
