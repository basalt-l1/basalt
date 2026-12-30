// 主网钱包冒烟测试：连隧道 RPC，导入 e2e 助记词，核对余额，真实转 1 BSLT。
// 不依赖 dev 链，不创建资产（避免主网留垃圾），只读 + 一笔自转。
import { createServer } from 'node:http';
import { readFileSync, existsSync, mkdtempSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';

const ROOT = process.cwd();
const PORT = 8979;
const CDP_PORT = 9336;
const RPC = process.env.RPC_URL || 'https://rpc.basaltpq.com';
const CHROME = process.env.CHROME || (process.platform === 'win32' ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');
const PHRASE = readFileSync((process.env.BASALT_MNEMONIC_FILE || '.secrets/e2e.mnemonic'), 'utf8').trim();

const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' };
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function rpc(method, params = []) {
  const r = await fetch(RPC, {
    method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id: 1, jsonrpc: '2.0', method, params }),
  });
  const j = await r.json();
  if (j.error) throw new Error(method + ': ' + j.error.message);
  return j.result;
}
const SYS_ACC = '0x26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';
async function accountFree(hex) {
  const keys = await rpc('state_getKeys', [SYS_ACC, null]);
  const k = keys.find(x => x.slice(-64) === hex.replace(/^0x/, ''));
  if (!k) return 0n;
  const v = await rpc('state_getStorage', [k, null]);
  if (!v) return 0n;
  const b = Buffer.from(v.slice(2), 'hex');
  let n = 0n; for (let i = 31; i >= 16; i--) n = (n << 8n) | BigInt(b[i]);
  return n;
}
const fmt = v => (Number(v) / 1e12).toFixed(4);
const blockNumber = async () => parseInt((await rpc('chain_getHeader', [])).number, 16);
const SYS_EVENTS = '0x26aa394eea5630e07c48ae0c9558cef780d41e5e16056765bc8461851072c9d7';
async function transferEventSeen(fromHex, toHex, amount, fromBlock) {
  let amt = '', v = amount;
  for (let i = 0; i < 16; i++) { amt += (v & 0xffn).toString(16).padStart(2, '0'); v >>= 8n; }
  const pat = '0202' + fromHex.replace(/^0x/, '') + toHex.replace(/^0x/, '') + amt;
  const cur = await blockNumber();
  for (let n = fromBlock; n <= cur; n++) {
    const bh = await rpc('chain_getBlockHash', [n]);
    if (!bh) continue;
    const ev = await rpc('state_getStorage', [SYS_EVENTS, bh]);
    if (ev && ev.toLowerCase().includes(pat)) return true;
  }
  return false;
}

const server = createServer((req, res) => {
  const p = req.url === '/' ? '/index.html' : req.url.split('?')[0];
  const file = join(ROOT, p);
  if (!existsSync(file)) { res.writeHead(404); return res.end('404'); }
  res.writeHead(200, { 'Content-Type': MIME[extname(file)] || 'application/octet-stream' });
  res.end(readFileSync(file));
});
await new Promise(r => server.listen(PORT, '127.0.0.1', r));

const profile = mkdtempSync(join(tmpdir(), 'basalt-mainnet-'));
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, `--user-data-dir=${profile}`,
  '--no-first-run', '--no-default-browser-check', '--disable-gpu', '--disable-extensions', 'about:blank',
], { stdio: 'ignore' });

async function getJson(path) {
  for (let i = 0; i < 60; i++) {
    try { const r = await fetch(`http://127.0.0.1:${CDP_PORT}${path}`); if (r.ok) return await r.json(); } catch {}
    await sleep(250);
  }
  throw new Error('连不上 Chrome DevTools');
}
await getJson('/json/version');
const target = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/new?about:blank`, { method: 'PUT' })).json();
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });
let msgId = 0; const pending = new Map(); const errors = []; const toasts = [];
ws.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pending.has(m.id)) { const { res, rej } = pending.get(m.id); pending.delete(m.id); m.error ? rej(new Error(JSON.stringify(m.error))) : res(m.result); return; }
  if (m.method === 'Runtime.exceptionThrown') errors.push('未捕获异常: ' + (m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text));
  if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') errors.push('console.error: ' + m.params.args.map(a => a.value ?? a.description ?? '').join(' '));
};
function send(method, params = {}) { const id = ++msgId; ws.send(JSON.stringify({ id, method, params })); return new Promise((res, rej) => pending.set(id, { res, rej })); }
async function evalJs(expr) {
  const r = await send('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || r.exceptionDetails.text);
  return r.result.value;
}
await send('Runtime.enable'); await send('Page.enable');
await send('Page.addScriptToEvaluateOnNewDocument', { source: `try { localStorage.setItem('basalt.rpc', ${JSON.stringify(RPC)}); localStorage.removeItem('basalt.index'); } catch (e) {}` });
await send('Page.navigate', { url: `http://127.0.0.1:${PORT}/index.html` });
await sleep(3000);
await evalJs(`window.__toasts = []; const _t = window.toast; window.toast = function (m, e) { window.__toasts.push(String(m)); return _t.call(window, m, e); }; 'hooked';`);

const out = [];
const check = (name, ok, extra = '') => { out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`); console.log(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`); };
const waitUntil = async (label, fn, timeoutMs = 120000) => { const t0 = Date.now(); while (Date.now() - t0 < timeoutMs) { if (await fn()) return true; await sleep(2000); } console.log(`    [超时] ${label}`); return false; };
const waitIdle = async (timeoutMs = 120000) => { const t0 = Date.now(); while (Date.now() - t0 < timeoutMs) { if (!(await evalJs('S.busy'))) return true; await sleep(1000); } return false; };

console.log('\n===== 主网钱包冒烟测试 =====');
console.log('RPC:', RPC, ' 高度:', await blockNumber(), '\n');

// 1. 导入
await evalJs(`document.getElementById('btn-import').click()`);
await sleep(400);
await evalJs(`const t = document.getElementById('import-text'); t.value = ${JSON.stringify(PHRASE)}; t.dispatchEvent(new Event('input'));`);
await sleep(500);
const importOk = await evalJs(`document.getElementById('btn-import-go').disabled === false`);
check('助记词校验通过', importOk, await evalJs(`document.getElementById('import-status').textContent.slice(0, 40)`));
await evalJs(`document.getElementById('btn-import-go').click()`);
await sleep(600);
check('进入设密码页', await evalJs(`document.querySelector('.screen.active').id === 's-password'`));
await evalJs(`document.getElementById('pw1').value = 'mainnet-smoke-123'; document.getElementById('pw2').value = 'mainnet-smoke-123'; document.getElementById('btn-pw-save').click();`);
await sleep(4000);
check('进入钱包页', await evalJs(`document.querySelector('.screen.active').id === 's-wallet'`));
const ss58 = await evalJs(`document.getElementById('addr-ss58').textContent`);
const hex = await evalJs(`document.getElementById('addr-hex') ? document.getElementById('addr-hex').textContent : ''`);
console.log('派生地址:', ss58, hex || '(hex 未显示)');

// 2. 余额
await waitUntil('余额加载', async () => { const t = await evalJs(`document.getElementById('bal').textContent`); return /\d/.test(t || ''); }, 40000);
const balText = await evalJs(`document.getElementById('bal').textContent`);
const chainBal = await accountFree(hex || '0x');
console.log('UI 余额:', balText, ' | 链上(按显示 hex):', fmt(chainBal));
const uiNum = parseFloat((balText.match(/[\d,]+\.?\d*/) || ['0'])[0].replace(/,/g, ''));
check('余额已加载且非零', uiNum > 0);
if (hex && hex.startsWith('0x') && hex.length === 66) {
  check('UI 余额与链上一致', Math.abs(uiNum - Number(fmt(chainBal))) < 0.05, `UI ${uiNum} / 链上 ${fmt(chainBal)} BSLT`);
}
const chainnote = await evalJs(`document.getElementById('chainnote').textContent`);
console.log('链提示:', chainnote.slice(0, 120));

// 3. 切到第二个派生账户拿地址
await evalJs(`document.getElementById('btn-acct-next').click()`);
await sleep(1500);
const ss58b = await evalJs(`document.getElementById('addr-ss58').textContent`);
const hexb = await evalJs(`document.getElementById('addr-hex') ? document.getElementById('addr-hex').textContent : ''`);
console.log('第二个账户:', ss58b, hexb);
await evalJs(`document.getElementById('btn-acct-prev').click()`);
await sleep(1500);
check('切回账户 0', (await evalJs(`document.getElementById('addr-ss58').textContent`)) === ss58);

// 4. 转 1 BSLT 给第二个账户
await waitUntil('余额就绪', async () => { const t = await evalJs(`document.getElementById('bal').textContent`); return /\d/.test(t || ''); }, 30000);
const before0 = await accountFree(hex);
const before1 = await accountFree(hexb);
const sendBlock = await blockNumber();
console.log(`\n转账前: #0 ${fmt(before0)}  #1 ${fmt(before1)} 块 ${sendBlock}`);
await evalJs(`
  document.getElementById('send-asset').value = 'native';
  document.getElementById('send-to').value = ${JSON.stringify(ss58b)};
  document.getElementById('send-amt').value = '1';
  document.getElementById('btn-send').click();
`);
console.log('已点击发送，等待上链…');
const ok = await waitUntil('收款到账', async () => (await accountFree(hexb)) > before1, 150000);
await waitIdle();
const after0 = await accountFree(hex);
const after1 = await accountFree(hexb);
const d1 = after1 - before1;
const evOk = await transferEventSeen(hex, hexb, 1000000000000n, sendBlock);
check('链上事件确认转账 +1 BSLT', evOk, `dest 余额净变化 ${fmt(d1)}（受每块津贴影响）`);
check('付款方净减少（1 BSLT + 手续费，扣掉期间收到的出块津贴）', before0 - after0 > 0n, `-${fmt(before0 - after0)} BSLT`);
const t = await evalJs(`(window.__toasts || []).filter(x => /已发送/.test(x)).slice(-1)[0] || ''`);
check('UI 提示发送成功', /已发送/.test(t), t.slice(0, 70));
const cleared = await evalJs(`document.getElementById('send-to').value === '' && document.getElementById('send-amt').value === ''`);
check('表单已清空', cleared);

// 5. 资产列表
await evalJs(`document.getElementById('btn-assets-refresh') && document.getElementById('btn-assets-refresh').click()`);
await sleep(4000);
const assetHtml = await evalJs(`(document.getElementById('asset-list')||{}).innerHTML || ''`);
console.log('\n资产列表长度:', assetHtml.length, ' 含 BSLT:', /BSLT/.test(assetHtml));

console.log('\n===== 结果 =====');
console.log('高度:', await blockNumber());
console.log('toasts:', JSON.stringify(await evalJs(`window.__toasts`)));
console.log('控制台错误:', errors.length ? '\n  ' + errors.join('\n  ') : '无');
const failed = out.filter(l => l.startsWith('✗')).length;
console.log(`通过 ${out.length - failed}/${out.length}，未捕获异常 ${errors.length} 条`);

ws.close(); chrome.kill(); server.close();
process.exit(failed || errors.length ? 1 : 0);
