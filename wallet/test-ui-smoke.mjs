// 钱包 UI 冒烟测试：无浏览器自动化依赖，直接用 Chrome 的 CDP。
// 只做只读/本地操作：建一个临时钱包、看页面有没有报错、核对渲染结果。
// 不会提交任何链上交易。
import { createServer } from 'node:http';
import { readFileSync, existsSync, mkdtempSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';

const ROOT = process.cwd();
const PORT = 8977;
const CDP_PORT = 9334;
const CHROME = process.env.CHROME || (process.platform === 'win32' ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');

const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png' };

// ---------- 静态服务器 ----------
const server = createServer((req, res) => {
  const p = req.url === '/' ? '/index.html' : req.url.split('?')[0];
  const file = join(ROOT, p);
  if (!existsSync(file)) { res.writeHead(404); return res.end('404'); }
  res.writeHead(200, { 'Content-Type': MIME[extname(file)] || 'application/octet-stream' });
  res.end(readFileSync(file));
});
await new Promise(r => server.listen(PORT, '127.0.0.1', r));

// ---------- 启动 Chrome ----------
const profile = mkdtempSync(join(tmpdir(), 'basalt-smoke-'));
const chrome = spawn(CHROME, [
  '--headless=new', `--remote-debugging-port=${CDP_PORT}`, `--user-data-dir=${profile}`,
  '--no-first-run', '--no-default-browser-check', '--disable-gpu', '--disable-extensions',
  'about:blank',
], { stdio: 'ignore' });

const sleep = ms => new Promise(r => setTimeout(r, ms));

async function getJson(path) {
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch(`http://127.0.0.1:${CDP_PORT}${path}`);
      if (r.ok) return await r.json();
    } catch {}
    await sleep(250);
  }
  throw new Error('连不上 Chrome DevTools：' + path);
}

await getJson('/json/version');

// 新建一个标签页指向钱包
const target = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/new?http://127.0.0.1:${PORT}/index.html`, { method: 'PUT' })).json();

// ---------- CDP 客户端 ----------
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });

let msgId = 0;
const pending = new Map();
const errors = [];
const logs = [];

ws.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pending.has(m.id)) {
    const { res, rej } = pending.get(m.id);
    pending.delete(m.id);
    m.error ? rej(new Error(JSON.stringify(m.error))) : res(m.result);
    return;
  }
  if (m.method === 'Runtime.exceptionThrown') {
    const d = m.params.exceptionDetails;
    errors.push('未捕获异常: ' + (d.exception?.description || d.text));
  }
  if (m.method === 'Runtime.consoleAPICalled') {
    const txt = m.params.args.map(a => a.value ?? a.description ?? '').join(' ');
    logs.push(m.params.type + ': ' + txt);
    if (m.params.type === 'error') errors.push('console.error: ' + txt);
  }
  if (m.method === 'Log.entryAdded' && m.params.entry.level === 'error') {
    errors.push('浏览器日志: ' + m.params.entry.text);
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
await send('Log.enable');
await send('Page.enable');
await send('Page.navigate', { url: `http://127.0.0.1:${PORT}/index.html` });
await sleep(2500);

/* 默认端点是 9944（主网节点）。开发/CI 环境通常只起 dev 链，
   所以允许用 BASALT_RPC 覆盖 —— 写进 localStorage 后刷新，钱包就会用它。 */
const RPC = process.env.BASALT_RPC || '';
if (RPC) {
  await evalJs(`localStorage.setItem('basalt.rpc', ${JSON.stringify(RPC)})`);
  await send('Page.reload');
  await sleep(2500);
}

const out = [];
const check = (name, ok, extra = '') => out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);

// 1. wasm 初始化
const pklen = await evalJs(`document.getElementById('pklen').textContent`);
check('wasm 初始化（公钥长度已填充）', pklen !== '—' && /\d/.test(pklen), pklen);

// 2. 首屏是欢迎页
check('首屏 = 欢迎页', await evalJs(`document.querySelector('.screen.active').id === 's-welcome'`));

// 3. 创建钱包 → 助记词页
await evalJs(`document.getElementById('btn-create').click()`);
await sleep(400);
const words = await evalJs(`document.querySelectorAll('#words .word').length`);
check('助记词渲染 24 个词', words === 24, words + ' 个');
check('未勾选时「我已抄好」禁用', await evalJs(`document.getElementById('btn-mnemonic-done').disabled`));

// 4. 勾选后解禁
await evalJs(`document.getElementById('mn-backup').checked = true; document.getElementById('mn-backup').dispatchEvent(new Event('change'))`);
check('勾选后「我已抄好」可点', !(await evalJs(`document.getElementById('btn-mnemonic-done').disabled`)));

// 5. 设密码 → 进钱包
await evalJs(`document.getElementById('btn-mnemonic-done').click()`);
await sleep(300);
check('进入设密码页', await evalJs(`document.querySelector('.screen.active').id === 's-password'`));
await evalJs(`
  document.getElementById('pw1').value = 'smoketest123';
  document.getElementById('pw2').value = 'smoketest123';
  document.getElementById('btn-pw-save').click();
`);
await sleep(3000);
check('加密后进入钱包页', await evalJs(`document.querySelector('.screen.active').id === 's-wallet'`));

// 6. 账户切换控件
check('账户标签显示 #0', (await evalJs(`document.getElementById('acct-label').textContent`)) === '账户 #0');
const addr0 = await evalJs(`document.getElementById('addr-ss58').textContent`);
await evalJs(`document.getElementById('btn-acct-next').click()`);
await sleep(2500);
const addr1 = await evalJs(`document.getElementById('addr-ss58').textContent`);
check('切到 #1 后地址变化', addr0 !== addr1 && addr1.startsWith('b'), addr0.slice(0, 8) + '… → ' + addr1.slice(0, 8) + '…');
check('账户标签变成 #1', (await evalJs(`document.getElementById('acct-label').textContent`)) === '账户 #1');
await evalJs(`document.getElementById('btn-acct-prev').click()`);
await sleep(2000);
check('切回 #0 地址复原', (await evalJs(`document.getElementById('addr-ss58').textContent`)) === addr0);

// 7. 链上代币列表（真实节点，只读）
await sleep(1500);
const assetRows = await evalJs(`document.querySelectorAll('#asset-list .arow').length`);
const assetTxt = await evalJs(`document.getElementById('asset-list').textContent.trim().slice(0, 80)`);
check('代币列表渲染出行', assetRows >= 1, assetRows + ' 行：' + assetTxt);
check('别人的代币不显示销毁按钮', (await evalJs(`document.querySelectorAll('#asset-list [data-destroy]').length`)) === 0);

// 7b. 销毁按钮接线：注入一个「自己发的」假代币，只测渲染 + 事件委托 + 提前返回。
//     把 confirm 换成恒 false，保证既不会弹框也不会发交易。
const injected = await evalJs(`
  (() => {
    ASSETS.push({ id: 999, name: 'Smoke', symbol: 'SMK', decimals: 6, balance: 0n,
      supply: 0n, deposit: 10n * 1000000000000n, metaDeposit: 0n,
      owner: S.addr, accounts: 0, approvals: 0, status: 0 });
    renderAssets();
    return document.querySelectorAll('#asset-list [data-destroy]').length;
  })()
`);
check('自己发的代币显示销毁按钮', injected === 1, injected + ' 个');

const clicked = await evalJs(`
  (() => {
    const realConfirm = window.confirm;
    window.confirm = () => false;
    try {
      document.querySelector('#asset-list [data-destroy]').click();
      return S.busy ? 'busy（居然发了交易）' : 'ok';
    } catch (e) { return 'throw: ' + e.message; }
    finally { window.confirm = realConfirm; }
  })()
`);
check('点销毁后被 confirm 拦下、没有发交易', clicked === 'ok', clicked);

// 8. 领取页区间
await evalJs(`document.querySelectorAll('.tabs button')[1].click()`);
await sleep(400);
check('领取页区间不是空', (await evalJs(`document.getElementById('claim-range-base').textContent`)).includes('BSLT'));

// 8.5 Agent 会话密钥面板
await evalJs(`document.querySelector('[data-tab="asset"]').click()`);
await sleep(200);
await evalJs(`document.getElementById('agent-box').open = true`);
await sleep(600);
check('Agent 面板可展开', (await evalJs(`document.getElementById('agent-box').open`)) === true);
const agentList = await evalJs(`document.getElementById('agent-list').textContent.trim()`);
check('Agent 列表有初始文案', agentList.length > 0, agentList.slice(0, 30));

// 版本守卫：spec<154 的链没有 pallet 32，创建必须被本地拦下，不能白签一笔。
// spec≥154 时守卫不该拦；这条测试钱包是新建的、零余额，所以应该被
// 「余额不足付不起手续费」明确拦下，而不是含糊的 Other。
await evalJs(`document.getElementById('btn-agent-create').click()`);
await sleep(1800);
const agentToast = await evalJs(`document.getElementById('toast').textContent`);
const specVer = await evalJs(`(S.rt && S.rt.specVersion) || 0`);
if (specVer < 154) {
  check('spec<154 时创建被拦下', /spec 154|升级/.test(agentToast), agentToast.slice(0, 40));
} else {
  check('spec≥154 不误拦版本、失败原因可读',
    !/spec 154|升级/.test(agentToast) && !/Other$/.test(agentToast),
    `spec=${specVer} ${agentToast.slice(0, 40)}`);
}

// 9. 换助记词入口
await evalJs(`document.getElementById('btn-lock').click()`);
await sleep(400);
check('锁定后回到解锁页', await evalJs(`document.querySelector('.screen.active').id === 's-unlock'`));
check('解锁页有「导入其他助记词」', await evalJs(`!!document.getElementById('btn-switch-wallet')`));
await evalJs(`document.getElementById('btn-switch-wallet').click()`);
await sleep(300);
check('进入导入页并显示覆盖警告',
  await evalJs(`document.getElementById('import-warn').style.display !== 'none'`));
await evalJs(`document.getElementById('btn-import-back').click()`);
await sleep(300);
check('从导入页返回解锁页', await evalJs(`document.querySelector('.screen.active').id === 's-unlock'`));

console.log('\n===== 冒烟测试结果 =====');
out.forEach(l => console.log(l));
console.log('\n控制台错误：' + (errors.length ? '\n  ' + errors.join('\n  ') : '无'));
const failed = out.filter(l => l.startsWith('✗')).length;
console.log(`\n通过 ${out.length - failed}/${out.length}，未捕获异常 ${errors.length} 条`);

ws.close();
chrome.kill();
server.close();
process.exit(failed || errors.length ? 1 : 0);
