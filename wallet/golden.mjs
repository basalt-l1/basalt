// 抓取现有 wasm 二进制里 map_key / build_unsigned_claim 的输出，作为重建 wasm 后的对照基准。
import { readFileSync, writeFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');
const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const put = (b) => { const p = W.alloc(b.length); mem().set(b, p); return p; };
const result = (n) => { const p = W.result_ptr(); return mem().slice(p, p + n); };
const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from(h.replace(/^0x/, '').match(/../g) || [], x => parseInt(x, 16));

const TEAM = fromHex('eeaf28d159c9915e47fd0032ba3ed23dce506885286b011950e8580a504efff1');
const PREFIX_ACCOUNT = '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';

// map_key(prefix32, account32)
const pp = put(fromHex(PREFIX_ACCOUNT)), ap = put(TEAM);
const n = W.map_key(pp, ap);
const key = result(n);
W.dealloc(pp, 32); W.dealloc(ap, 32);
console.log('map_key 返回长度 :', n);
console.log('map_key 输出     : 0x' + hex(key));

// build_unsigned_claim(addr32, promoted)
for (const promoted of [0, 1]) {
  const a = put(TEAM);
  const len = W.build_unsigned_claim(a, promoted);
  const out = len ? result(len) : null;
  W.dealloc(a, 32);
  console.log(`build_unsigned_claim(promoted=${promoted}) 长度 ${len} : ` + (out ? '0x' + hex(out) : 'null'));
}

// 顺带核对 abi_version 与几个长度常量
console.log('abi_version      :', W.abi_version());
console.log('address_len      :', W.address_len());
console.log('public_key_len   :', W.public_key_len());
console.log('signature_len    :', W.signature_len());
