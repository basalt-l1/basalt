// 钱包端到端交易测试：真实链上转账 / 发币 / 销毁，全程走钱包自己的 UI 与 wasm。
//
// 前提：临时 dev 链跑在 127.0.0.1:9955，且创世已给测试账户注入 100 万 BSLT。
// 不使用任何真实助记词 —— 测试助记词由 .tmp/test-wallet.json 提供，是本地生成的。
//
// 判定标准一律是「链上状态真的变了」，不看 toast 文案。
import { createServer } from 'node:http';
import { readFileSync, existsSync, mkdtempSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';

const ROOT = process.cwd();
const PORT = 8978;
const CDP_PORT = 9335;
const RPC = 'http://127.0.0.1:9955';
const CHROME = process.env.CHROME || (process.platform === 'win32' ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');

const wallet = JSON.parse(readFileSync(join(ROOT, '.tmp/test-wallet.json'), 'utf8'));
const PHRASE = wallet.phrase;
const ACCT0 = wallet.accounts[0];
const ACCT1 = wallet.accounts[1];

const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' };
const sleep = ms => new Promise(r => setTimeout(r, ms));

// ---------- 链上查询 ----------
async function rpc(method, params = []) {
  const r = await fetch(RPC, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }),
  });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
const leU128 = b => { let v = 0n; for (let i = 15; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const fmt = v => (Number(v) / 1e12).toFixed(4);

const SYS_ACC = '0x26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';
const ASSETS = '0x682a59d51ab9e48a8c8cc418ff9708d2';

async function accountFree(hex) {
  const keys = await rpc('state_getKeys', [SYS_ACC, null]);
  const k = keys.find(x => x.slice(-64) === hex.slice(2));
  if (!k) return 0n;
  const v = await rpc('state_getStorage', [k, null]);
  if (!v) return 0n;
  const b = Buffer.from(v.slice(2), 'hex');
  return leU128(b.slice(16, 32));
}
async function assetKeys() {
  return (await rpc('state_getKeys', [ASSETS, null])) || [];
}
async function blockNumber() {
  const h = await rpc('chain_getHeader', []);
  return parseInt(h.number, 16);
}
async function waitUntil(label, fn, timeoutMs = 150000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (await fn()) return true;
    await sleep(3000);
  }
  console.log(`    [超时] ${label} 等了 ${Math.round((Date.now() - t0) / 1000)}s`);
  return false;
}
// 钱包用 S.busy 防重入，上一笔没结束就点下一步会被静默吞掉。
async function waitIdle(label, timeoutMs = 200000) {
  const t0 = Date.now();
  while (Date.now() - t0 < timeoutMs) {
    if (!(await evalJs('S.busy'))) return true;
    await sleep(1000);
  }
  console.log(`    [超时] ${label} 一直 busy`);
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
const profile = mkdtempSync(join(tmpdir(), 'basalt-e2e-'));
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
async function evalJs(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
  return r.result.value;
}

await send('Runtime.enable');
await send('Page.enable');
// 关键：在页面脚本执行前把 RPC 指向临时链
await send('Page.addScriptToEvaluateOnNewDocument', {
  source: `try { localStorage.setItem('basalt.rpc', '${RPC}'); localStorage.removeItem('basalt.index'); } catch (e) {}`,
});
await send('Page.navigate', { url: `http://127.0.0.1:${PORT}/index.html` });
await sleep(3000);

// 记录每一次 toast：钱包的提示 2.6 秒后被下一条覆盖，直接读 DOM 会漏
await evalJs(`
  window.__toasts = [];
  const _origToast = window.toast;
  window.toast = function (m, e) { window.__toasts.push(String(m)); return _origToast.call(window, m, e); };
  'hooked';
`);

const out = [];
const check = (name, ok, extra = '') => {
  out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
  console.log(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
};

console.log('\n===== 钱包端到端交易测试 =====');
console.log('测试账户 #0:', ACCT0.s1338);
console.log('测试账户 #1:', ACCT1.s1338);
console.log('链上起始高度:', await blockNumber(), '\n');

// ---------- 1. 导入测试助记词 ----------
await evalJs(`document.getElementById('btn-import').click()`);
await sleep(400);
await evalJs(`
  const t = document.getElementById('import-text');
  t.value = ${JSON.stringify(PHRASE)};
  t.dispatchEvent(new Event('input'));
`);
await sleep(400);
const importOk = await evalJs(`document.getElementById('import-status').textContent.includes('合法') || document.getElementById('btn-import-go').disabled === false`);
check('助记词校验通过', importOk, await evalJs(`document.getElementById('import-status').textContent.slice(0,40)`));

await evalJs(`document.getElementById('btn-import-go').click()`);
await sleep(600);
check('进入设密码页', await evalJs(`document.querySelector('.screen.active').id === 's-password'`));

await evalJs(`
  document.getElementById('pw1').value = 'e2etest12345';
  document.getElementById('pw2').value = 'e2etest12345';
  document.getElementById('btn-pw-save').click();
`);
await sleep(4000);
check('进入钱包页', await evalJs(`document.querySelector('.screen.active').id === 's-wallet'`));

const shownAddr = await evalJs(`document.getElementById('addr-ss58').textContent`);
check('派生地址与注入创世的地址一致', shownAddr === ACCT0.s1338, shownAddr);

// ---------- 2. 余额 ----------
await waitUntil('余额加载', async () => {
  const t = await evalJs(`document.getElementById('bal').textContent`);
  return t && t !== '—';
}, 30000);
const balText = await evalJs(`document.getElementById('bal').textContent`);
const chainBefore = await accountFree(ACCT0.hex);
const uiNum = (balText.match(/[\d,]+\.?\d*/) || [''])[0].replace(/,/g, '');
check('UI 余额与链上一致', Math.abs(parseFloat(uiNum) - Number(fmt(chainBefore))) < 0.01,
  `UI ${uiNum} / 链上 ${fmt(chainBefore)} BSLT`);
check('余额 = 1,000,000 BSLT（创世注入生效）', fmt(chainBefore) === '1000000.0000', fmt(chainBefore) + ' BSLT');

// ---------- 3. 转账 1 BSLT ----------
console.log('\n--- 转账 ---');
const destBefore = await accountFree(ACCT1.hex);
const hBeforeSend = await blockNumber();

await evalJs(`
  document.getElementById('send-asset').value = 'native';
  document.getElementById('send-to').value = ${JSON.stringify(ACCT1.s1338)};
  document.getElementById('send-amt').value = '1';
  document.getElementById('btn-send').click();
`);
console.log('  已点击发送，等待上链…');

const sendOk = await waitUntil('转账上链', async () => (await accountFree(ACCT1.hex)) > destBefore, 150000);
const destAfter = await accountFree(ACCT1.hex);
const delta = destAfter - destBefore;
check('收款方余额 +1 BSLT', sendOk && delta === 1000000000000n, `+${fmt(delta)} BSLT`);
await waitIdle('转账收尾');
const sendToast = await evalJs(`(window.__toasts || []).filter(t => /已发送/.test(t)).slice(-1)[0] || ''`);
check('UI 提示发送成功', /已发送/.test(sendToast), sendToast.slice(0, 60) || '(toast 未捕获)');
const sendCleared = await evalJs(`document.getElementById('send-to').value === '' && document.getElementById('send-amt').value === ''`);
check('成功后转账表单被清空（走的是成功分支）', sendCleared);

// ---------- 4. 发币 ----------
console.log('\n--- 发币 ---');
const keysBefore = await assetKeys();
const hBeforeCreate = await blockNumber();

// 展开 create-box 会异步查链上 NextAssetId 再填 ID，必须等它填完
await evalJs(`document.getElementById('create-box').open = true;`);
const idFilled = await waitUntil('ID 自动填充', async () => {
  const v = await evalJs(`document.getElementById('new-id').value`);
  return !!(v && v.trim());
}, 15000);
const autoId = await evalJs(`document.getElementById('new-id').value`);
check('展开后自动填入链上分配的 ID', idFilled && autoId === '1', 'id=' + autoId);
check('ID 输入框被锁为只读', await evalJs(`document.getElementById('new-id').readOnly`));

await evalJs(`
  document.getElementById('new-name').value = 'E2E Test Token';
  document.getElementById('new-symbol').value = 'E2E';
  document.getElementById('new-dec').value = '6';
  document.getElementById('new-min').value = '';
  document.getElementById('btn-create-asset').click();
`);
console.log('  已点击发行，等待 create + set_metadata 两笔上链…');

const createOk = await waitUntil('资产写入链上', async () => {
  const ks = await assetKeys();
  return ks.length > keysBefore.length;
}, 180000);
const keysAfter = await assetKeys();
check('链上新增资产存储键', createOk, `${keysBefore.length} → ${keysAfter.length} 个键`);

// 读 id 1 的 metadata 确认内容
const metaKey = keysAfter.find(k => k.endsWith('01000000') && k.length > 80);
let metaTxt = '(未找到 metadata 键)';
let metaOk = false;
if (metaKey) {
  const v = await rpc('state_getStorage', [metaKey, null]);
  if (v) {
    const b = Buffer.from(v.slice(2), 'hex');
    // AssetMetadata { deposit: u128, name: BoundedVec<u8>, symbol: BoundedVec<u8>, decimals: u8, is_frozen: bool }
    // BoundedVec 的长度是 compact 编码，不是裸 u8
    const decCompact = (buf, i) => {
      const x = buf[i];
      if (x < 0x40) return { v: x >>> 2, n: 1 };
      if (x < 0x4000) return { v: ((x | (buf[i + 1] << 8)) >>> 2), n: 2 };
      return { v: ((x | (buf[i + 1] << 8) | (buf[i + 2] << 16) | (buf[i + 3] << 24)) >>> 2), n: 4 };
    };
    let off = 16;
    const n1 = decCompact(b, off); off += n1.n;
    const name = b.slice(off, off + n1.v).toString('utf8'); off += n1.v;
    const n2 = decCompact(b, off); off += n2.n;
    const sym = b.slice(off, off + n2.v).toString('utf8'); off += n2.v;
    const dec = b[off];
    metaTxt = `${name} / ${sym} / ${dec} 位`;
    metaOk = name === 'E2E Test Token' && sym === 'E2E' && dec === 6;
  }
}
check('metadata 内容逐字段正确', metaOk, metaTxt);

const balAfterCreate = await accountFree(ACCT0.hex);
const spent = chainBefore - balAfterCreate;
check('发币扣了押金 + 手续费（10 BSLT 量级）', spent > 10000000000000n, `共花 ${fmt(spent)} BSLT`);
await waitIdle('发币收尾');

// ---------- 4b. 代币转账（用创世预置的 id=100，不影响 id=1 的销毁测试）----------
console.log('\n--- 代币转账 ---');
const tokBal = async (who) =>
  BigInt(await evalJs(`readAssetBalance(100, decodeAddress('${who}')).then(x => x.toString())`));
const tok0Before = await tokBal(ACCT0.s1338);
const tok1Before = await tokBal(ACCT1.s1338);
check('测试账户持有预置代币 1000 个', tok0Before === 1000000000n, `${tok0Before} 最小单位（6 位精度）`);

await waitUntil('代币进入下拉框', async () =>
  await evalJs(`[...document.querySelectorAll('#send-asset option')].some(o => o.value === 'a100')`), 25000);
check('代币 id=100 出现在转账下拉框', await evalJs(`[...document.querySelectorAll('#send-asset option')].some(o => o.value === 'a100')`));

await evalJs(`
  document.getElementById('send-asset').value = 'a100';
  document.getElementById('send-to').value = ${JSON.stringify(ACCT1.s1338)};
  document.getElementById('send-amt').value = '100';
  document.getElementById('btn-send').click();
`);
console.log('  已点击代币转账，等待上链…');

const tokOk = await waitUntil('代币到账', async () => (await tokBal(ACCT1.s1338)) > tok1Before, 150000);
await waitIdle('代币转账收尾');
const tok1After = await tokBal(ACCT1.s1338);
const tok0After = await tokBal(ACCT0.s1338);
const tokDelta = tok1After - tok1Before;
check('收款方收到 100 个代币', tokOk && tokDelta === 100000000n, `+${Number(tokDelta) / 1e6} 个`);
check('付款方减少 100 个代币', tok0Before - tok0After === 100000000n, `-${Number(tok0Before - tok0After) / 1e6} 个`);
const tokToast = await evalJs(`(window.__toasts || []).filter(t => /已发送/.test(t)).slice(-1)[0] || ''`);
check('代币转账 UI 提示含符号 E2EP', /已发送/.test(tokToast) && /E2EP/.test(tokToast), tokToast.slice(0, 70));

// ---------- 5. 销毁资产 ----------
console.log('\n--- 销毁资产（退押金）---');
await sleep(2000);   // 等 loadAssets 把新资产渲染进列表
const balBeforeDestroy = await accountFree(ACCT0.hex);
const keysBeforeDestroy = await assetKeys();

// confirm 一律放行
await evalJs(`window.confirm = () => true;`);
// 列表里现在有两个自己的资产（id=1 和预置的 id=100），必须精确点 id=1
const destroyClicked = await evalJs(`
  (() => {
    const btn = document.querySelector('#asset-list [data-destroy="1"]');
    if (!btn) return 'no-button';
    btn.click();
    return 'clicked';
  })()
`);
check('资产 #1 出现销毁按钮并点击', destroyClicked === 'clicked', destroyClicked);
console.log('  等待销毁流程（4 笔交易）…');

const destroyOk = await waitUntil('资产从链上消失', async () => {
  const ks = await assetKeys();
  return ks.length < keysBeforeDestroy.length;
}, 420000);
check('资产已从链上销毁', destroyOk, `${keysBeforeDestroy.length} → ${(await assetKeys()).length} 个键`);

const balAfterDestroy = await accountFree(ACCT0.hex);
const refunded = balAfterDestroy - balBeforeDestroy;
check('押金退回（净变化为正）', refunded > 0n, `+${fmt(refunded)} BSLT`);

// ---------- 6. 汇总 ----------
console.log('\n===== 结果 =====');
console.log(`起始高度 ${await blockNumber()} / 转账前 ${hBeforeSend} / 发币前 ${hBeforeCreate}`);
console.log('控制台错误：' + (errors.length ? '\n  ' + errors.join('\n  ') : '无'));
const failed = out.filter(l => l.startsWith('✗')).length;
console.log(`\n通过 ${out.length - failed}/${out.length}，未捕获异常 ${errors.length} 条`);

ws.close(); chrome.kill(); server.close();
process.exit(failed || errors.length ? 1 : 0);
