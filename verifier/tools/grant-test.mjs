// 手工触发一次 grant_promotion（排障 / 演练用）。
// 用法：node tools/grant-test.mjs <目标地址>      开通额度
//       node tools/grant-test.mjs --read <目标地址> 只读链上额度状态
//       node tools/grant-test.mjs --test-addr      打印一个临时测试地址
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  initWasm, deriveAccount, decodeAddress, grantPromotion, readPromotion, readAccount,
  currentBlock, ss58Encode, PROMO_TTL,
} from '../basalt.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const RPC = process.env.RPC_URL || 'https://rpc.basaltpq.com';
const PROMO_FILE = process.env.PROMO_MNEMONIC_FILE || path.join(ROOT, 'promotion.mnemonic');

await initWasm(path.join(ROOT, 'basalt_wallet_wasm.wasm'));
const promoM = fs.readFileSync(PROMO_FILE, 'utf8').trim();
const promo = deriveAccount(promoM, 0);
const args = process.argv.slice(2);

if (args[0] === '--test-addr') {
  const t = deriveAccount(promoM, 77);
  console.log(t.ss58);
  process.exit(0);
}

if (args[0] === '--read') {
  const addr = decodeAddress(args[1]);
  const g = await readPromotion(RPC, addr);
  const blk = await currentBlock(RPC);
  console.log('promotionCredit =', g, 'block =', blk, 'live =', g !== null && blk <= g + PROMO_TTL);
  process.exit(0);
}

const target = String(args[0] || '').trim();
if (!target) { console.error('用法: node tools/grant-test.mjs <地址> | --read <地址> | --test-addr'); process.exit(1); }
const addr = decodeAddress(target);
const hot = await readAccount(RPC, promo.addr);
console.log('热钱包', promo.ss58, '余额', Number(hot.free) / 1e12, 'BSLT');
const res = await grantPromotion(RPC, promoM, promo, addr, m => console.log('[note]', m));
console.log('已开通：', JSON.stringify(res));
