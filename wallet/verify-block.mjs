// 用历史块状态证明：块 #392 执行后收款方余额 +1 BSLT
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const RPC = 'http://127.0.0.1:9944';
const DEST = 'bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R';
const SENDER = 'bamcAE1A9yvEMR1x7Z6NUnGbr2gHMP3dazPsRVVvEcdBkjLFj';
const PREFIX_ACCOUNT = '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from((h.replace(/^0x/, '')).match(/../g) || [], x => parseInt(x, 16));

const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function b58decode(s) {
  let n = 0n;
  for (const c of s) { const i = B58.indexOf(c); if (i < 0) throw new Error('bad char'); n = n * 58n + BigInt(i); }
  let hx = n.toString(16); if (hx.length % 2) hx = '0' + hx;
  const pad = s.length - s.replace(/^1+/, '').length;
  const body = fromHex(hx);
  const o = new Uint8Array(pad + body.length); o.set(body, pad); return o;
}
const decodeAddress = str => { const r = b58decode(str); return r.length === 36 ? r.slice(2, 34) : r.slice(1, 33); };

async function rpc(method, params = []) {
  const r = await fetch(RPC, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
function mapKey(prefixHex, account) {
  const pp = put(fromHex(prefixHex)), ap = put(account);
  const n = W.map_key(pp, ap);
  const k = result(n);
  W.dealloc(pp, 32); W.dealloc(ap, 32);
  return '0x' + hex(k);
}
const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const leU32 = b => (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
const fmt = v => (Number(v) / 1e12).toFixed(6);

async function at(height, ss58) {
  const h = await rpc('chain_getBlockHash', [height]);
  const r = await rpc('state_getStorage', [mapKey(PREFIX_ACCOUNT, decodeAddress(ss58)), h]);
  if (!r) return { nonce: 0, free: 0n };
  const raw = fromHex(r);
  return { nonce: leU32(raw.slice(0, 4)), free: leU128(raw.slice(16, 32)) };
}

for (const h of [391, 392, 393]) {
  const d = await at(h, DEST);
  const s = await at(h, SENDER);
  console.log(`块 #${h}  收款方 ${fmt(d.free)} BSLT (nonce ${d.nonce})   发送方 ${fmt(s.free)} BSLT (nonce ${s.nonce})`);
}
