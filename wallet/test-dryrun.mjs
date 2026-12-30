// 实测 system_dryRun / payment_queryInfo 的入参格式，并验证「预演」能否拿到准确的失败原因和手续费
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const MNEMONIC = readFileSync((process.env.BASALT_MNEMONIC_FILE || '.secrets/e2e.mnemonic'), 'utf8').trim();
const RPC = 'http://127.0.0.1:9944';
const DEST = 'bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R';

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };
const te = new TextEncoder(), td = new TextDecoder();
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from(h.replace(/^0x/, '').match(/../g) || [], x => parseInt(x, 16));
const bytesLE = (n, len) => { const o = new Uint8Array(len); let v = BigInt(n); for (let i = 0; i < len; i++) { o[i] = Number(v & 0xffn); v >>= 8n; } return o; };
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
  if (j.error) { const e = new Error(j.error.message + (j.error.data ? ' | ' + j.error.data : '')); e.rpc = j.error; throw e; }
  return j.result;
}

const m = te.encode(MNEMONIC), mp = put(m);
const dn = W.mnemonic_derive(mp, m.length, 0);
W.dealloc(mp, m.length);
const out = result(dn);
const addr = out.slice(0, 32), pubkey = out.slice(32);
const ap = put(addr), sl = W.ss58_encode(ap, 1338), ss58 = td.decode(result(sl));
W.dealloc(ap, 32);

const genesis = await rpc('chain_getBlockHash', [0]);
const rt = await rpc('state_getRuntimeVersion', []);
const nonce = await rpc('system_accountNextIndex', [ss58]);
const g = fromHex(genesis);
console.log('账户', ss58, 'nonce', nonce);

function build(call, n) {
  const extra = cat(new Uint8Array([0x00]), compactU(n), compactU(0n), new Uint8Array([0x00]));
  const payload = cat(call, extra, bytesLE(rt.specVersion, 4), bytesLE(rt.transactionVersion, 4), g, g, new Uint8Array([0x00]));
  const m2 = te.encode(MNEMONIC);
  const mp2 = put(m2), pp = put(payload);
  const sn = W.sign_message(mp2, m2.length, 0, pp, payload.length);
  W.dealloc(mp2, m2.length); W.dealloc(pp, payload.length);
  const sig = result(sn);
  const inner = cat(new Uint8Array([0x84, 0x00]), addr, new Uint8Array([0x00]), sig, pubkey, extra, call);
  return { inner, framed: cat(compactU(inner.length), inner) };
}

// 1 BSLT 转账（应该成功）
const okCall = cat(new Uint8Array([2, 3, 0x00]), decodeAddress(DEST), compactU(1000000000000n));
const ok = build(okCall, nonce);

// 故意超额的转账（应该失败：余额不足）
const badCall = cat(new Uint8Array([2, 3, 0x00]), decodeAddress(DEST), compactU(10n ** 30n));
const bad = build(badCall, nonce);

for (const [label, tx] of [['正常转账', ok], ['超额转账', bad]]) {
  console.log('\n=== ' + label + ' ===');
  for (const [fmtName, bytes] of [['framed(带长度前缀)', tx.framed], ['inner(裸)', tx.inner]]) {
    try {
      const r = await rpc('system_dryRun', ['0x' + hex(bytes)]);
      console.log(`  dryRun ${fmtName}: OK ${JSON.stringify(r).slice(0, 200)}`);
    } catch (e) {
      console.log(`  dryRun ${fmtName}: ${e.message.slice(0, 160)}`);
    }
    try {
      const r = await rpc('payment_queryInfo', ['0x' + hex(bytes)]);
      console.log(`  queryInfo ${fmtName}: ${JSON.stringify(r).slice(0, 200)}`);
    } catch (e) {
      console.log(`  queryInfo ${fmtName}: ${e.message.slice(0, 160)}`);
    }
  }
}
