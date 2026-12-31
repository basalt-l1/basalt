// 验证服务自测：node test-verifier.mjs
// 1) 纯函数测试（链接解析 / 地址提取 / 内容核对）
// 2) 起一个 DRY_RUN 服务，走 HTTP 验证错误码与健康检查
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  initWasm, deriveAccount, decodeAddress, findBasaltAddresses,
} from './basalt.mjs';
import { parseTweetUrl, checkTweetContent, fetchTweet, cooldownInfo, waitZh } from './verifier.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
await initWasm(path.join(HERE, 'basalt_wallet_wasm.wasm'));
const promoM = fs.readFileSync(path.join(HERE, 'promotion.mnemonic'), 'utf8').trim();
const ADDR = deriveAccount(promoM, 77).ss58;
const OTHER = deriveAccount(promoM, 78).ss58;
const ADDR_HEX = Buffer.from(decodeAddress(ADDR)).toString('hex');

const out = [];
const check = (name, ok, extra = '') => out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);

/* ---------- 链接解析 ---------- */
check('解析 x.com', parseTweetUrl('https://x.com/foo_bar/status/1234567890123456789')?.id === '1234567890123456789');
check('解析 twitter.com 带参数', parseTweetUrl('https://twitter.com/foo/status/12345?s=20')?.url === 'https://x.com/foo/status/12345');
check('解析 mobile.twitter.com', parseTweetUrl('https://mobile.twitter.com/foo/status/99999')?.id === '99999');
check('拒绝非 X 域名', parseTweetUrl('https://evil.com/foo/status/12345') === null);
check('拒绝无 status 链接', parseTweetUrl('https://x.com/foo') === null);
check('拒绝非 http 协议', parseTweetUrl('ftp://x.com/foo/status/12345') === null);

/* ---------- 地址提取 ---------- */
check('提取单个地址', findBasaltAddresses(`官网 https://basaltpq.com 地址 ${ADDR}`).join() === ADDR);
check('提取多个地址', findBasaltAddresses(`${ADDR} 和 ${OTHER}`).length === 2);
check('乱码不算地址', findBasaltAddresses('basaltpq.com 12345 hello').length === 0);

/* ---------- 内容核对 ---------- */
const now = Math.floor(Date.now() / 1000);
const good = {
  handle: 'alice', text: `我在领取 Basalt 免费 BSLT\n官网：https://basaltpq.com\n地址：${ADDR}\n#Basalt`,
  createdTs: now - 3600, isRetweet: false,
};
const expectErr = (fn, code) => { try { fn(); return false; } catch (e) { return e.code === code; } };
check('正常推文通过', (() => { try { checkTweetContent(good, ADDR, ADDR_HEX, 'alice'); return true; } catch { return false; } })());
check('缺地址被拒', expectErr(() => checkTweetContent({ ...good, text: '官网 basaltpq.com' }, ADDR, ADDR_HEX, 'alice'), 'MISSING_ADDRESS'));
check('缺官网被拒', expectErr(() => checkTweetContent({ ...good, text: `地址 ${ADDR}` }, ADDR, ADDR_HEX, 'alice'), 'MISSING_SITE'));
check('地址不符被拒', expectErr(() => checkTweetContent({ ...good, text: `官网 basaltpq.com 地址 ${OTHER}` }, ADDR, ADDR_HEX, 'alice'), 'ADDRESS_MISMATCH'));
check('多地址被拒', expectErr(() => checkTweetContent({ ...good, text: `官网 basaltpq.com ${ADDR} ${OTHER}` }, ADDR, ADDR_HEX, 'alice'), 'MULTIPLE_ADDRESSES'));
check('作者不符被拒', expectErr(() => checkTweetContent(good, ADDR, ADDR_HEX, 'bob'), 'TWEET_AUTHOR_MISMATCH'));
check('转推被拒', expectErr(() => checkTweetContent({ ...good, isRetweet: true }, ADDR, ADDR_HEX, 'alice'), 'TWEET_IS_RETWEET'));
check('超 7 天被拒', expectErr(() => checkTweetContent({ ...good, createdTs: now - 8 * 86400 }, ADDR, ADDR_HEX, 'alice'), 'TWEET_TOO_OLD'));
check('地址校验位错误被拒', (() => { try { decodeAddress(ADDR.slice(0, -1) + (ADDR.endsWith('a') ? 'b' : 'a')); return false; } catch { return true; } })());

/* ---------- 冷却 / 等待时间 ---------- */
check('冷却：未领过 = 0', cooldownInfo(1000, null).left === 0 && cooldownInfo(1000, null).endsAt === null);
check('冷却：还剩 7100 块', cooldownInfo(1000, 900).left === 7100 && cooldownInfo(1000, 900).endsAt === 8100);
check('冷却：已过 = 0', cooldownInfo(8200, 900).left === 0);
check('等待时间：长等待用小时', waitZh(6500) === '21 小时 40 分钟' && waitZh(10) === '2 分钟', waitZh(6500));

/* ---------- 真实推文抓取 ---------- */
try {
  const tw = await fetchTweet('20');
  check('抓取真实推文', tw.handle.toLowerCase() === 'jack' && /just setting up/i.test(tw.text) && tw.createdTs > 0,
    `source=${tw.source} handle=@${tw.handle} ts=${tw.createdTs}`);
} catch (e) {
  check('抓取真实推文', false, String(e && e.message || e));
}

/* ---------- HTTP 接口 ---------- */
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'basalt-verifier-'));
const STATE_FILE = path.join(tmp, 'state.json');
const OTHER_HEX = Buffer.from(decodeAddress(OTHER)).toString('hex');
const DEV_BOUND = 'dev-prebound-0001-aabbccddeeff';
const DEV_OTHER = 'dev-prebound-0002-001122334455';
fs.writeFileSync(STATE_FILE, JSON.stringify({
  devices: { [DEV_BOUND]: { address: ADDR_HEX, ss58: ADDR, lastAt: Date.now(), txHash: '0x00' } },
  credAddresses: {
    [OTHER_HEX]: { deviceId: DEV_OTHER, ss58: OTHER, lastAt: Date.now(), txHash: '0x00' },
  },
  stats: { verified: 0, rejected: 0, credentials: 0, startedAt: new Date().toISOString() },
}));
const PORT = 8097;
const child = spawn(process.execPath, [path.join(HERE, 'verifier.mjs')], {
  env: {
    ...process.env, PORT: String(PORT), DRY_RUN: '1', RPC_URL: 'https://rpc.basaltpq.com',
    STATE_FILE, LOG_FILE: path.join(tmp, 'verifier.log'),
    MNEMONIC_FILE: path.join(HERE, 'promotion.mnemonic'),
  },
  stdio: 'ignore',
});
const sleep = ms => new Promise(r => setTimeout(r, ms));
let health = null;
for (let i = 0; i < 40; i++) {
  try { const r = await fetch(`http://127.0.0.1:${PORT}/api/health`); if (r.ok) { health = await r.json(); break; } } catch { /* 等启动 */ }
  await sleep(250);
}
check('服务启动 + 健康检查', !!health && health.ok === true && health.authority === 'bajwQ9CvuiTSJ3oqm9G2Mi2jH531iwffKyskrknVJwgsAAki5',
  health ? `block=${health.block} hot=${health.hotBalance}` : 'no response');

const post = async (body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}/api/verify`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body),
  });
  return { status: r.status, body: await r.json() };
};
let r1 = await post({ tweetUrl: 'https://x.com/jack/status/20', address: ADDR });
check('真实推文缺地址 → 422 MISSING_ADDRESS', r1.status === 422 && r1.body.code === 'MISSING_ADDRESS', JSON.stringify(r1.body).slice(0, 120));
let r2 = await post({ tweetUrl: 'https://evil.com/a/status/12345', address: ADDR });
check('非法链接 → 400 INVALID_URL', r2.status === 400 && r2.body.code === 'INVALID_URL');
let r3 = await post({ tweetUrl: 'https://x.com/a/status/20', address: 'notanaddress' });
check('非法地址 → 400 INVALID_ADDRESS', r3.status === 400 && r3.body.code === 'INVALID_ADDRESS');
let r4 = await fetch(`http://127.0.0.1:${PORT}/api/status?address=${ADDR}`);
let j4 = await r4.json();
check('状态接口可读', r4.status === 200 && j4.ok === true && typeof j4.live === 'boolean', `live=${j4.live}`);
let r5 = await fetch(`http://127.0.0.1:${PORT}/api/verify`, { method: 'OPTIONS' });
check('CORS 预检', r5.status === 204 && r5.headers.get('access-control-allow-origin') === '*');

/* ---------- 领取凭证 /api/claim-credit ---------- */
const credit = async (body) => {
  const r = await fetch(`http://127.0.0.1:${PORT}/api/claim-credit`, {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body),
  });
  return { status: r.status, body: await r.json() };
};
const DEV_FRESH = 'dev-fresh-0001-998877665544';
let c1 = await credit({ address: ADDR, deviceId: 'bad' });
check('凭证：非法设备标识 → 400 INVALID_DEVICE', c1.status === 400 && c1.body.code === 'INVALID_DEVICE', JSON.stringify(c1.body));
let c2 = await credit({ address: 'notanaddress', deviceId: DEV_FRESH });
check('凭证：非法地址 → 400 INVALID_ADDRESS', c2.status === 400 && c2.body.code === 'INVALID_ADDRESS');
let c3 = await credit({ address: OTHER, deviceId: DEV_BOUND });
check('凭证：设备已绑定其他地址 → 409 DEVICE_BOUND', c3.status === 409 && c3.body.code === 'DEVICE_BOUND', JSON.stringify(c3.body));
let c4 = await credit({ address: OTHER, deviceId: DEV_FRESH });
check('凭证：地址已绑定其他设备 → 409 ADDRESS_BOUND', c4.status === 409 && c4.body.code === 'ADDRESS_BOUND', JSON.stringify(c4.body));
let c5 = await credit({ address: ADDR, deviceId: DEV_FRESH });
check('凭证：链上已有有效额度 → already=true 不重复签发',
  c5.status === 200 && c5.body.ok === true && c5.body.already === true && c5.body.granted === true,
  JSON.stringify(c5.body).slice(0, 160));
check('健康检查含设备与凭证统计', health.stats && health.stats.credentials !== undefined && health.stats.devices === 1,
  JSON.stringify(health.stats));

child.kill();
console.log(out.join('\n'));
console.log(`通过 ${out.filter(x => x.startsWith('✓')).length}/${out.length}`);
process.exit(out.some(x => x.startsWith('✗')) ? 1 : 0);
