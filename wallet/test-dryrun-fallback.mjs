// 验证 app.html 里新的 dryRunExtrinsic 降级逻辑：system_dryRun 被节点拒绝时
// 不能抛错，要退化成只查手续费。逻辑逐行照抄自 src/app.html。
import { readFileSync } from 'node:fs';

const RPC = 'http://127.0.0.1:9944';
const WASM = (process.env.BASALT_WASM || 'wasm-src/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm');

const hex = b => [...b].map(x => x.toString(16).padStart(2, '0')).join('');
const fromHex = h => Uint8Array.from((h.replace(/^0x/, '')).match(/../g) || [], x => parseInt(x, 16));

async function rpc(method, params = []) {
  const res = await fetch(RPC, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }),
  });
  if (!res.ok) throw new Error('HTTP ' + res.status);
  const j = await res.json();
  if (j.error) throw new Error(j.error.message || JSON.stringify(j.error));
  return j.result;
}

const DISPATCH_ERROR_NAMES = ['Other', 'CannotLookup', 'BadOrigin', 'Module'];
function decodeApplyResult(hexStr) {
  const b = fromHex(hexStr);
  if (b.length >= 2 && b[0] === 0 && b[1] === 0) return null;
  if (b.length >= 2 && b[0] === 0 && b[1] === 1) return '执行失败：Module(' + b[3] + ',' + b[4] + ')';
  if (b.length >= 2 && b[0] === 1) return '交易被拒绝';
  return '未知结果 0x' + hex(b.slice(0, 8));
}

let DRYRUN_OK = true;
let degraded = false;

async function queryFee(framed) {
  try {
    const info = await rpc('payment_queryInfo', ['0x' + hex(framed)]);
    return info && info.partialFee ? BigInt(info.partialFee) : 0n;
  } catch (e) { return 0n; }
}

async function dryRunExtrinsic(framed) {
  const h = '0x' + hex(framed);
  if (DRYRUN_OK) {
    try {
      const err = decodeApplyResult(await rpc('system_dryRun', [h]));
      if (err) throw new Error(err);
    } catch (e) {
      const m = String((e && e.message) || e);
      if (/unsafe|not found|not supported|-32601|-32600/i.test(m)) {
        DRYRUN_OK = false;
        degraded = true;
      } else {
        throw e;
      }
    }
  }
  return await queryFee(framed);
}

// 用一笔无签名领取交易当样本：它是合法的、可解码的 extrinsic，节点能算手续费
const { instance } = await WebAssembly.instantiate(readFileSync(WASM), {});
const W = instance.exports;
const mem = () => new Uint8Array(W.memory.buffer);
const who = new Uint8Array(32).fill(0x11);
const ap = W.alloc(32); mem().set(who, ap);
const n = W.build_unsigned_claim(ap, 0);
const xt = Uint8Array.from(mem().slice(W.result_ptr(), W.result_ptr() + n));
W.dealloc(ap, 32);

console.log('样本交易长度:', xt.length, 'B');
try {
  const fee = await dryRunExtrinsic(xt);
  console.log('dryRunExtrinsic 返回:', fee, '（没有抛错 = 降级生效）');
  console.log('DRYRUN_OK 变成  :', DRYRUN_OK, degraded ? '（已记录节点不开放，后续不再重试）' : '');
} catch (e) {
  console.log('❌ 仍然抛错，降级失败:', e.message);
  process.exit(1);
}

// 第二次调用应该完全跳过 system_dryRun（不再白试）
const t0 = Date.now();
await dryRunExtrinsic(xt);
console.log('第二次调用耗时  :', Date.now() - t0, 'ms（只剩 payment_queryInfo）');
