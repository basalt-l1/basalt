// 校验钱包新的 AssetDetails 解码（190 字节布局）在真实链上是否解对。
// 只读，不上链。
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const RPC = 'http://127.0.0.1:9944';

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = b => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = n => { const p = W.result_ptr(); return mem().slice(p, p + n); };
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from((h.replace(/^0x/, '')).match(/../g) || [], x => parseInt(x, 16));
const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const leU32 = b => (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
const u32le = n => { const o = new Uint8Array(4); let v = n >>> 0; for (let i = 0; i < 4; i++) { o[i] = v & 0xff; v >>>= 8; } return o; };

const PREFIX = {
  asset: '682a59d51ab9e48a8c8cc418ff9708d2d34371a193a751eea5883e9553457b2e',
  assetMeta: '682a59d51ab9e48a8c8cc418ff9708d2b5f3822e35ca2f31ce3526eab1363fd2',
};

function mapKeyRaw(prefixHex, key) {
  const prefix = fromHex(prefixHex);
  const pp = put(prefix), kp = put(key);
  const n = W.map_key_raw(pp, prefix.length, kp, key.length);
  const k = result(n);
  W.dealloc(pp, prefix.length); W.dealloc(kp, key.length);
  return '0x' + hex(k);
}
async function rpc(method, params = []) {
  const r = await fetch(RPC, { method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
const getStorage = async k => { const r = await rpc('state_getStorage', [k, null]); return r ? fromHex(r) : null; };

const STATUS = ['Live', 'Frozen', 'Destroying'];
const ids = (await rpc('state_getKeys', [PREFIX.assetMeta, null]))
  .map(fromHex).filter(b => b.length === 52).map(b => leU32(b.slice(48, 52))).sort((a, b) => a - b);

for (const id of ids) {
  const raw = await getStorage(mapKeyRaw(PREFIX.asset, u32le(id)));
  const meta = await getStorage(mapKeyRaw(PREFIX.assetMeta, u32le(id)));
  if (!raw) { console.log(`#${id} 没有 AssetDetails`); continue; }
  console.log(`#${id}  AssetDetails 原始长度 = ${raw.length} B  (>=190 才不会被钱包丢弃: ${raw.length >= 190})`);
  console.log(`   owner      = 0x${hex(raw.slice(0, 32))}`);
  console.log(`   supply     = ${leU128(raw.slice(128, 144))}`);
  console.log(`   deposit    = ${leU128(raw.slice(144, 160))}`);
  console.log(`   minBalance = ${leU128(raw.slice(160, 176))}`);
  console.log(`   sufficient = ${raw[176]}`);
  console.log(`   accounts   = ${leU32(raw.slice(177, 181))}`);
  console.log(`   sufficients= ${leU32(raw.slice(181, 185))}`);
  console.log(`   approvals  = ${leU32(raw.slice(185, 189))}`);
  console.log(`   status     = ${raw[189]} (${STATUS[raw[189]] || '?'})`);
  if (meta) console.log(`   metadata.deposit = ${leU128(meta.slice(0, 16))}`);
}
