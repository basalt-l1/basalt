// 给推广验证热钱包（PromotionAuthority）补手续费。
// 用法：node tools/fund.mjs 30
// 从团队冷钱包（e2e.mnemonic 的 index 0）转 BSLT 到 promotion.mnemonic 的地址。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  initWasm, deriveAccount, readAccount, transferKeepAlive, UNIT, rpc,
} from '../basalt.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');
const RPC = process.env.RPC_URL || 'https://rpc.basaltpq.com';
const TEAM_FILE = process.env.TEAM_MNEMONIC_FILE || 'C:/Users/bo/pqif/.secrets/e2e.mnemonic';
const PROMO_FILE = process.env.PROMO_MNEMONIC_FILE || path.join(ROOT, 'promotion.mnemonic');

const amountB = Number(process.argv[2] || 30);
if (!(amountB > 0)) { console.error('用法: node tools/fund.mjs <BSLT 金额>'); process.exit(1); }

await initWasm(path.join(ROOT, 'basalt_wallet_wasm.wasm'));
const teamM = fs.readFileSync(TEAM_FILE, 'utf8').trim();
const promoM = fs.readFileSync(PROMO_FILE, 'utf8').trim();
const team = deriveAccount(teamM, 0);
const promo = deriveAccount(promoM, 0);

console.log('团队钱包 :', team.ss58);
console.log('热钱包   :', promo.ss58);
const before = await readAccount(RPC, promo.addr);
console.log('热钱包余额(转前):', Number(before.free) / 1e12, 'BSLT');
const teamBal = await readAccount(RPC, team.addr);
console.log('团队余额(转前):', Number(teamBal.free) / 1e12, 'BSLT');

const amount = BigInt(Math.round(amountB * 1e12));
if (BigInt(teamBal.free) < amount + UNIT) { console.error('团队余额不足'); process.exit(1); }

const tx = await transferKeepAlive(RPC, teamM, team, promo.addr, amount);
const after = await readAccount(RPC, promo.addr);
console.log('转账已确认 tx:', tx);
console.log('热钱包余额(转后):', Number(after.free) / 1e12, 'BSLT');
