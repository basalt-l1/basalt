// 用和钱包完全相同的编码逻辑，在 Node 里跑一次真实转账，验证格式对不对。
//
// 关键修正（2026-12-11）：
//   sp-runtime 45.0.0 的 Preamble::Signed 解码是
//       Address::decode ‖ Signature::decode ‖ Extension::decode
//   **没有 Option 字节**。之前 0x84 0x01 0x00 里的 0x01 是凭空加的，
//   把后面所有字段顶偏 1 字节。
//   而且 sc-rpc 的 author_submitExtrinsic 用的是 Decode::decode，
//   它对这个类型会先读一个 Compact<u32> 长度前缀。
//
// 正确帧：compact(inner.len) ‖ 0x84 ‖ 0x00 ‖ addr32 ‖ 0x00 ‖ sig ‖ pubkey ‖ extra ‖ call
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const MNEMONIC = readFileSync((process.env.BASALT_MNEMONIC_FILE || '.secrets/e2e.mnemonic'), 'utf8').trim();
const RPC = 'http://127.0.0.1:9944';
const DEST = 'bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R'; // 委员1
const AMOUNT = 1000000000000n; // 1 BSLT

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };

const te = new TextEncoder(), td = new TextDecoder();
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const hexToBytes = h => { const o = new Uint8Array(h.length / 2); for (let i = 0; i < o.length; i++) o[i] = parseInt(h.substr(i * 2, 2), 16); return o; };
const bytesLE = (n, len) => { const o = new Uint8Array(len); let v = BigInt(n); for (let i = 0; i < len; i++) { o[i] = Number(v & 0xffn); v >>= 8n; } return o; };

function compactU(n) {
  const v = BigInt(n);
  if (v < 64n) return new Uint8Array([Number(v) << 2]);
  if (v < 16384n) { const x = (Number(v) << 2) | 1; return new Uint8Array([x & 0xff, x >> 8]); }
  if (v < 1073741824n) { const x = (Number(v) << 2) | 2; return new Uint8Array([x & 0xff, (x >> 8) & 0xff, (x >> 16) & 0xff, (x >> 24) & 0xff]); }
  // 大整数模式：首字节 = (字节数 - 4) << 2 | 0b11，后面跟**最少**字节数的 LE 值。
  let len = 0; let t = v;
  while (t > 0n) { len++; t >>= 8n; }
  if (len < 4) len = 4;
  const out = new Uint8Array(1 + len);
  out[0] = ((len - 4) << 2) | 0b11;
  let x = v;
  for (let i = 0; i < len; i++) { out[1 + i] = Number(x & 0xffn); x >>= 8n; }
  return out;
}
const cat = (...a) => { const n = a.reduce((s, x) => s + x.length, 0); const o = new Uint8Array(n); let k = 0; for (const x of a) { o.set(x, k); k += x.length; } return o; };

const B58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
function b58decode(s) {
  let n = 0n;
  for (const c of s) { const i = B58.indexOf(c); if (i < 0) throw new Error('bad char'); n = n * 58n + BigInt(i); }
  let hx = n.toString(16); if (hx.length % 2) hx = '0' + hx;
  const pad = s.length - s.replace(/^1+/, '').length;
  return cat(new Uint8Array(pad), hexToBytes(hx));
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
  if (j.error) { const e = new Error(method + ': ' + j.error.message); e.rpc = j.error; throw e; }
  return j.result;
}

// --- 派生 ---
const m = te.encode(MNEMONIC);
const mp = put(m);
const dn = W.mnemonic_derive(mp, m.length, 0);
W.dealloc(mp, m.length);
if (!dn) throw new Error('derive failed');
const out = result(dn);
const addr = out.slice(0, 32);
const pubkey = out.slice(32);
const ap = put(addr);
const sl = W.ss58_encode(ap, 1338);
const ss58 = td.decode(result(sl));
W.dealloc(ap, 32);
console.log('发送方 account :', '0x' + hex(addr));
console.log('发送方 ss58    :', ss58);
console.log('发送方 pubkey  :', pubkey.length, 'bytes');

const genesis = await rpc('chain_getBlockHash', [0]);
const rt = await rpc('state_getRuntimeVersion', []);
const nonce = await rpc('system_accountNextIndex', [ss58]);
console.log('genesis', genesis.slice(0, 12) + '…', 'spec', rt.specVersion, 'txv', rt.transactionVersion, 'nonce', nonce);

// --- 构造 ---
// call: pallet 2 (Balances) . 3 (transfer_keep_alive) { dest: MultiAddress::Id, value: compact }
const call = cat(new Uint8Array([2, 3, 0x00]), decodeAddress(DEST), compactU(AMOUNT));
// extra = Era(0x00 immortal) ‖ compact(nonce) ‖ compact(tip) ‖ MetadataMode(0x00 disabled)
// PhantomData 类型的扩展（Reversible / Wormhole / CheckNonZeroSender / CheckWeight …）编 0 字节。
const extra = cat(new Uint8Array([0x00]), compactU(nonce), compactU(0n), new Uint8Array([0x00]));
const g = hexToBytes(genesis.slice(2));
// SignedPayload = call ‖ extra ‖ additional_signed
// additional_signed 按 TxExtension 元组顺序：specVersion ‖ txVersion ‖ genesis ‖ genesis(Era) ‖ metadataMode
const payload = cat(call, extra, bytesLE(rt.specVersion, 4), bytesLE(rt.transactionVersion, 4), g, g, new Uint8Array([0x00]));
console.log('payload len    :', payload.length);

const m2 = te.encode(MNEMONIC);
const mp2 = put(m2), pp = put(payload);
const sn = W.sign_message(mp2, m2.length, 0, pp, payload.length);
W.dealloc(mp2, m2.length); W.dealloc(pp, payload.length);
if (!sn) throw new Error('sign failed');
const sig = result(sn);
console.log('signature len  :', sig.length, '（应为 4627）');

// inner = preamble ‖ call，preamble = 0x84(signed v4) ‖ Address ‖ Signature ‖ Extension
const inner = cat(
  new Uint8Array([0x84, 0x00]),   // signed v4 + MultiAddress::Id
  addr,
  new Uint8Array([0x00]),         // DilithiumSignatureScheme::Dilithium87
  sig, pubkey,
  extra, call,
);
const framed = cat(compactU(inner.length), inner);
console.log('inner len      :', inner.length, '/ 帧后', framed.length);

// --- 提交：先按 Decode::decode 需要的带前缀形式 ---
let hash;
try {
  hash = await rpc('author_submitExtrinsic', ['0x' + hex(framed)]);
  console.log('✅ 带长度前缀提交成功:', hash);
} catch (e) {
  console.log('带长度前缀失败:', e.message);
  try {
    hash = await rpc('author_submitExtrinsic', ['0x' + hex(inner)]);
    console.log('✅ 裸提交成功:', hash);
  } catch (e2) {
    console.log('裸提交也失败:', e2.message);
    process.exit(1);
  }
}

// --- 等待上链 ---
for (let i = 0; i < 30; i++) {
  await new Promise(r => setTimeout(r, 2000));
  const h = await rpc('chain_getHeader', []);
  const num = parseInt(h.number, 16);
  const blk = await rpc('chain_getBlock', []);
  const found = blk.block.extrinsics.find(x => x.toLowerCase().includes(hex(inner).slice(0, 40)));
  const pending = await rpc('author_pendingExtrinsics', []);
  console.log(`  块 #${num}  pending=${pending.length}${found ? '  ← 已进块' : ''}`);
  if (found) { console.log('🎉 转账已上链，块 #' + num); break; }
  if (pending.length === 0 && i > 2) { console.log('⚠️ 池已空但没找到该交易，可能被丢弃'); break; }
}
