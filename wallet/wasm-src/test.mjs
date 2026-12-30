// 钱包 wasm 的功能自测：生成助记词 -> 派生地址 -> SS58 编码
// 运行：node test.mjs
import { readFileSync } from 'node:fs';

const WASM = (process.env.BASALT_WASM || 'target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');

const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const w = instance.exports;

const mem = () => new Uint8Array(w.memory.buffer);
const view = (ptr, len) => mem().slice(ptr, ptr + len);
const utf8 = (bytes) => new TextDecoder().decode(bytes);
const hex = (bytes) => [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');

function put(bytes) {
  const ptr = w.alloc(bytes.length);
  mem().set(bytes, ptr);
  return ptr;
}

function readResult(len) {
  return view(w.result_ptr(), len);
}

console.log('abi_version      =', w.abi_version());
console.log('address_len      =', w.address_len());
console.log('public_key_len   =', w.public_key_len());
console.log('signature_len    =', w.signature_len());

// --- 1. 用全零熵生成助记词（BIP39 标准测试向量的确定性输入）---
const entropy = new Uint8Array(32); // 全 0
const ePtr = put(entropy);
const n = w.mnemonic_from_entropy(ePtr);
w.dealloc(ePtr, 32);
if (n === 0) throw new Error('mnemonic_from_entropy 失败');
const mnemonic = utf8(readResult(n));
console.log('\n助记词 (熵=0)     =', mnemonic);
console.log('词数              =', mnemonic.split(' ').length);

// --- 2. 校验 ---
const mPtr = put(new TextEncoder().encode(mnemonic));
console.log('mnemonic_validate =', w.mnemonic_validate(mPtr, mnemonic.length));
console.log('坏助记词校验      =', w.mnemonic_validate(put(new TextEncoder().encode('not a valid phrase at all here')), 30));

// --- 3. 派生地址 ---
const dLen = w.mnemonic_derive(mPtr, mnemonic.length, 0);
if (dLen === 0) throw new Error('mnemonic_derive 失败');
const derived = readResult(dLen);
const addr = derived.slice(0, 32);
const pubkey = derived.slice(32);
console.log('\n派生结果长度      =', dLen, '(应为 32 + 2592 =', 32 + w.public_key_len(), ')');
console.log('地址 hex          = 0x' + hex(addr));
console.log('公钥前 16 字节    =', hex(pubkey.slice(0, 16)));

// --- 4. SS58 ---
const aPtr = put(addr);
const sLen = w.ss58_encode(aPtr, 189);
const ss58 = utf8(readResult(sLen));
console.log('SS58 (prefix 189) =', ss58);

// --- 5. 从公钥重算地址，必须一致 ---
const pPtr = put(pubkey);
const rLen = w.address_from_public(pPtr, pubkey.length);
const reAddr = readResult(rLen);
console.log('公钥重算地址一致  =', hex(reAddr) === hex(addr));

// --- 6. 签名 ---
const msg = new TextEncoder().encode('hello basalt');
const msgPtr = put(msg);
const sLen2 = w.sign_message(mPtr, mnemonic.length, 0, msgPtr, msg.length);
if (sLen2 === 0) throw new Error('sign_message 失败');
const sig = readResult(sLen2);
console.log('\n签名长度          =', sLen2, '(应为', w.signature_len(), ')');
console.log('签名前 16 字节    =', hex(sig.slice(0, 16)));

// --- 7. 换 index 必须换地址 ---
const dLen1 = w.mnemonic_derive(mPtr, mnemonic.length, 1);
const addr1 = readResult(dLen1).slice(0, 32);
console.log('index=1 地址不同  =', hex(addr1) !== hex(addr));
const s1 = utf8(readResult(w.ss58_encode(put(addr1), 189)));
console.log('index=1 SS58      =', s1);

// 清理
w.dealloc(mPtr, mnemonic.length);
w.dealloc(aPtr, 32);
w.dealloc(pPtr, pubkey.length);
w.dealloc(msgPtr, msg.length);
