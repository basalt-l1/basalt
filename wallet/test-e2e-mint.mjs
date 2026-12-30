// 增发（mint）端到端测试：走钱包真实 UI，判定标准一律是链上总量/余额真的变了。
//
// 前提：临时 dev 链跑在 127.0.0.1:9955（spec 154），创世已给测试账户注入 100 万 BSLT。
// 助记词来自 .tmp/test-wallet.json，本地生成，不涉及真实资产。
import { createServer } from 'node:http';
import { readFileSync, existsSync, mkdtempSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';

const ROOT = process.cwd();
const PORT = 8981;
const CDP_PORT = 9338;
const RPC = 'http://127.0.0.1:9955';
const CHROME = process.env.CHROME || (process.platform === 'win32' ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');

const wallet = JSON.parse(readFileSync(join(ROOT, '.tmp/test-wallet.json'), 'utf8'));
const PHRASE = wallet.phrase;
const ACCT0 = wallet.accounts[0].s1338 || wallet.accounts[0].ss58;
const ACCT2 = wallet.accounts[2].s1338 || wallet.accounts[2].ss58;
const ACCT3 = wallet.accounts[3].s1338 || wallet.accounts[3].ss58;

const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' };
const sleep = ms => new Promise(r => setTimeout(r, ms));

// ---------- 链上 ----------
async function rpc(method, params = []) {
  const r = await fetch(RPC, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }),
  });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
const leU128 = b => { let v = 0n; for (let i = b.length - 1; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const leU32 = b => (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;

const PREFIX_ASSET = '682a59d51ab9e48a8c8cc418ff9708d2d34371a193a751eea5883e9553457b2e';
const PREFIX_ASSET_ACCT = '682a59d51ab9e48a8c8cc418ff9708d2b99d880ec681799c0cf30e8886371da9';

let evalJs = null;   // 由下面的 CDP 部分赋值

/* Assets[id]：owner(32) | issuer(32) | admin(32) | supply(16) | ... */
async function readSupply(id) {
  const key = await evalJs(`mapKeyRaw('${PREFIX_ASSET}', u32le(${id}))`);
  const v = await rpc('state_getStorage', [key, null]);
  if (!v) return null;
  return leU128(Buffer.from(v.slice(2), 'hex').slice(128, 144));
}
/* Assets.Account[(id, who)]：balance(16) | status(1) | ... */
async function readAssetBalance(id, ss58) {
  const key = await evalJs(`(() => {
    const k1 = mapKeyRaw('${PREFIX_ASSET_ACCT}', u32le(${id}));
    return mapKeyRaw(k1, decodeAddress('${ss58}'));
  })()`);
  const v = await rpc('state_getStorage', [key, null]);
  if (!v) return 0n;
  return leU128(Buffer.from(v.slice(2), 'hex').slice(0, 16));
}
async function blockNumber() {
  const h = await rpc('chain_getHeader', []);
  return parseInt(h.number, 16);
}
async function waitUntil(label, fn, timeoutMs = 120000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (await fn()) return true;
    await sleep(2500);
  }
  console.log(`    [超时] ${label} 等了 ${Math.round((Date.now() - t0) / 1000)}s`);
  return false;
}

// ---------- 静态服务器 ----------
const server = createServer((req, res) => {
  const p = req.url === '/' ? '/index.html' : req.url.split('?')[0];
  const file = join(ROOT, p);
  if (!existsSync(file)) { res.writeHead(404); return res.end('404'); }
  res.writeHead(200, { 'Content-Type': MIME[extname(file)] || 'application/octet-stream' });
  res.end(readFileSync(file));
});
await new Promise(r => server.listen(PORT, '127.0.0.1', r));

// ---------- Chrome ----------
const profile = mkdtempSync(join(tmpdir(), 'basalt-mint-'));
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, `--user-data-dir=${profile}`,
  '--no-first-run', '--no-default-browser-check', '--disable-gpu', '--disable-extensions',
  'about:blank',
], { stdio: 'ignore' });

async function getJson(path) {
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch(`http://127.0.0.1:${CDP_PORT}${path}`);
      if (r.ok) return await r.json();
    } catch {}
    await sleep(250);
  }
  throw new Error('连不上 Chrome DevTools');
}
await getJson('/json/version');

const target = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });

let msgId = 0;
const pending = new Map();
const errors = [];
ws.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pending.has(m.id)) {
    const { res, rej } = pending.get(m.id); pending.delete(m.id);
    m.error ? rej(new Error(JSON.stringify(m.error))) : res(m.result);
    return;
  }
  if (m.method === 'Runtime.exceptionThrown') {
    const d = m.params.exceptionDetails;
    errors.push('未捕获异常: ' + (d.exception?.description || d.text));
  }
  if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') {
    errors.push('console.error: ' + m.params.args.map(a => a.value ?? a.description ?? '').join(' '));
  }
};
function send(method, params = {}) {
  const id = ++msgId;
  ws.send(JSON.stringify({ id, method, params }));
  return new Promise((res, rej) => pending.set(id, { res, rej }));
}
evalJs = async (expr) => {
  const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
  return r.result.value;
};
async function waitIdle(label, timeoutMs = 180000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (!(await evalJs('S.busy'))) return true;
    await sleep(1000);
  }
  console.log(`    [超时] ${label} 一直 busy`);
  return false;
}

await send('Runtime.enable');
await send('Page.enable');
await send('Page.addScriptToEvaluateOnNewDocument', {
  source: `try { localStorage.setItem('basalt.rpc', '${RPC}'); localStorage.removeItem('basalt.index'); } catch (e) {}`,
});
await send('Page.navigate', { url: `http://127.0.0.1:${PORT}/index.html` });
await sleep(3000);

const out = [];
const check = (name, ok, extra = '') => {
  out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
  console.log(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
};

console.log('\n===== 增发（mint）端到端测试 =====');
console.log('测试账户:', ACCT0);
console.log('链上高度:', await blockNumber(), '\n');

// ---------- 1. 导入并进钱包 ----------
await evalJs(`document.getElementById('btn-import').click()`);
await sleep(400);
await evalJs(`
  const t = document.getElementById('import-text');
  t.value = ${JSON.stringify(PHRASE)};
  t.dispatchEvent(new Event('input'));
`);
await sleep(400);
await evalJs(`document.getElementById('btn-import-go').click()`);
await sleep(600);
await evalJs(`
  document.getElementById('pw1').value = 'minttest123';
  document.getElementById('pw2').value = 'minttest123';
  document.getElementById('btn-pw-save').click();
`);
await sleep(4500);
check('进入钱包页', await evalJs(`document.querySelector('.screen.active').id === 's-wallet'`));

// ---------- 2. 先发一个代币（mint 的前提） ----------
// 已知时序坑：create-box 的 toggle 监听器是 async（要先查链上 NextAssetId），
// 设 open=true 后立刻点发行会因 ID 为空被拦。要等 NEXT_ASSET_ID 有值。
await evalJs(`document.getElementById('create-box').open = true`);
await waitUntil('NextAssetId 就绪', async () => (await evalJs('NEXT_ASSET_ID')) !== null, 60000);
await evalJs(`document.getElementById('btn-next-id').click()`);
await sleep(300);
const assetId = Number(await evalJs(`document.getElementById('new-id').value`));
check('拿到可用的资产 ID', Number.isInteger(assetId) && assetId > 0, '#' + assetId);

await evalJs(`
  document.getElementById('new-name').value = 'Mint Test Token';
  document.getElementById('new-symbol').value = 'MNT';
  document.getElementById('new-dec').value = '6';
  document.getElementById('new-min').value = '';
`);
await evalJs(`document.getElementById('btn-create-asset').click()`);
await waitIdle('发行代币');
const created = await waitUntil('代币出现在链上', async () => (await readSupply(assetId)) !== null, 120000);
check('代币已发行', created);
const supply0 = created ? await readSupply(assetId) : null;
check('初始总量 = 0', supply0 === 0n, supply0 === null ? 'null' : String(supply0));

// ---------- 3. 通过 UI 增发给自己 1000 ----------
await evalJs(`document.getElementById('mint-box').open = true`);
await sleep(1200);   // toggle 里会 loadAssets()
const mintOpts = await evalJs(`[...document.querySelectorAll('#mint-id option')].map(o => o.value)`);
check('增发下拉列出刚发的代币', mintOpts.includes(String(assetId)), mintOpts.join(','));

await evalJs(`
  document.getElementById('mint-id').value = '${assetId}';
  document.getElementById('mint-amount').value = '1000';
  document.getElementById('mint-to').value = '';
`);
await evalJs(`document.getElementById('btn-mint').click()`);
await waitIdle('增发 1000');

const DEC = 6n;
const want1 = 1000n * 10n ** DEC;
const got1 = await waitUntil('链上总量涨到 1000', async () => (await readSupply(assetId)) === want1, 90000);
check('链上总量 = 1000 MNT', got1, String(await readSupply(assetId)));
check('自己余额 = 1000 MNT', (await readAssetBalance(assetId, ACCT0)) === want1,
  String(await readAssetBalance(assetId, ACCT0)));

// ---------- 4. 增发给另一个账户 500 ----------
await evalJs(`
  document.getElementById('mint-id').value = '${assetId}';
  document.getElementById('mint-amount').value = '500';
  document.getElementById('mint-to').value = ${JSON.stringify(ACCT2)};
`);
await evalJs(`document.getElementById('btn-mint').click()`);
await waitIdle('增发 500 给他人');

const want2 = 1500n * 10n ** DEC;
const got2 = await waitUntil('总量涨到 1500', async () => (await readSupply(assetId)) === want2, 90000);
check('链上总量 = 1500 MNT', got2, String(await readSupply(assetId)));
check('收款方余额 = 500 MNT', (await readAssetBalance(assetId, ACCT2)) === 500n * 10n ** DEC,
  String(await readAssetBalance(assetId, ACCT2)));
check('增发后自己余额不变（还是 1000）', (await readAssetBalance(assetId, ACCT0)) === want1,
  String(await readAssetBalance(assetId, ACCT0)));

// ---------- 5. 低于最小余额必须被链上拒绝 ----------
// 代币精度 6，默认最小余额 = 0.001 个 = 1000 最小单位。
// 给一个全新账户铸 100 最小单位（0.0001 个）会被拒，账户也不会被创建。
const errBelowMin = await evalJs(`(async () => {
  const call = cat(new Uint8Array([PALLET_ASSETS, ASSET_MINT]), u32le(${assetId}),
                   new Uint8Array([0x00]), decodeAddress(${JSON.stringify(ACCT3)}), compactU(100n));
  return decodeApplyResult(await rpc('system_dryRun', ['0x' + hex(buildExtrinsic(call))]));
})()`);
check('低于最小余额被链上拒绝', !!errBelowMin && /最小余额|BelowMinimum|NoAccount/.test(errBelowMin),
  String(errBelowMin || '没报错').slice(0, 60));
check('被拒后新账户没有被创建', (await readAssetBalance(assetId, ACCT3)) === 0n);

// ---------- 6. 非法输入必须被本地拦下，不能发交易 ----------
const beforeBad = await readSupply(assetId);
await evalJs(`window.__t = []; window.toast = ((f) => (m, e) => { window.__t.push(String(m)); return f(m, e); })(window.toast);`);
await evalJs(`
  document.getElementById('mint-amount').value = '0';
  document.getElementById('btn-mint').click();
`);
await sleep(1500);
const t1 = await evalJs(`window.__t.join(' | ')`);
check('数量 0 被本地拦下', /大于 0/.test(t1), t1.slice(0, 40));
check('拦下后链上总量没变', (await readSupply(assetId)) === beforeBad, String(await readSupply(assetId)));

await evalJs(`
  document.getElementById('mint-amount').value = '1.1234567';
  document.getElementById('btn-mint').click();
`);
await sleep(1500);
const t2 = await evalJs(`window.__t.join(' | ')`);
check('超过 6 位小数被本地拦下', /小数/.test(t2), t2.slice(-40));
check('拦下后链上总量仍未变', (await readSupply(assetId)) === beforeBad, String(await readSupply(assetId)));

console.log('\n===== 结果 =====');
out.forEach(l => console.log(l));
console.log('\n控制台错误：' + (errors.length ? '\n  ' + errors.join('\n  ') : '无'));
const failed = out.filter(l => l.startsWith('✗')).length;
console.log(`\n通过 ${out.length - failed}/${out.length}，未捕获异常 ${errors.length} 条`);

ws.close();
chrome.kill();
server.close();
