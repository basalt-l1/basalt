// Agent 会话密钥端到端测试：走钱包真实 UI + wasm，验证链上状态真的变了。
//
// 前提：临时 dev 链跑在 127.0.0.1:9955，spec 154（含 pallet_agent_account），
// 创世已给测试账户注入 100 万 BSLT。测试助记词由 .tmp/test-wallet.json 提供，
// 是本地生成的，不涉及任何真实资产。
//
// 判定标准一律是「链上存储真的变了」，不看 toast 文案。
import { createServer } from 'node:http';
import { readFileSync, existsSync, mkdtempSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';

const ROOT = process.cwd();
const PORT = 8979;
const CDP_PORT = 9336;
const RPC = 'http://127.0.0.1:9955';
/* 测试自己直连节点（要 state_getKeys 做链上断言）；页面可以用别的端点，
   比如 tools/rpc-proxy.mjs 的白名单代理，用来验证「公网 RPC 下的降级路径」。 */
const PAGE_RPC = process.env.BASALT_PAGE_RPC || RPC;
const CHROME = process.env.CHROME || (process.platform === 'win32' ? 'C:/Program Files/Google/Chrome/Application/chrome.exe' : 'google-chrome');

const wallet = JSON.parse(readFileSync(join(ROOT, '.tmp/test-wallet.json'), 'utf8'));
const PHRASE = wallet.phrase;
const ACCT0 = wallet.accounts[0];
const MERCHANT = wallet.accounts[1].s1338 || wallet.accounts[1].ss58;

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
const leU128 = b => { let v = 0n; for (let i = 15; i >= 0; i--) v = (v << 8n) | BigInt(b[i]); return v; };
const leU32 = b => (b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)) >>> 0;
const fmt = v => (Number(v) / 1e12).toFixed(4);

// twox128("AgentAccount") ‖ twox128("Sessions")
const AGENT_SESSIONS = '0xa38ebae192cb5f6ea7fc98acec8446a5028685274e698e781f7f2766cba0cc83';

async function sessionKeys() {
  return (await rpc('state_getKeys', [AGENT_SESSIONS, null])) || [];
}
async function readSession(key) {
  const v = await rpc('state_getStorage', [key, null]);
  if (!v) return null;
  const b = Buffer.from(v.slice(2), 'hex');
  if (b.length < 93) return null;
  return {
    len: b.length,
    expiresAt: leU32(b.slice(32, 36)),
    perTx: leU128(b.slice(36, 52)),
    windowLimit: leU128(b.slice(52, 68)),
    windowBlocks: leU32(b.slice(68, 72)),
    windowStart: leU32(b.slice(72, 76)),
    spent: leU128(b.slice(76, 92)),
  };
}
async function blockNumber() {
  const h = await rpc('chain_getHeader', []);
  return parseInt(h.number, 16);
}

/* 余额必须自己算，不能问钱包 —— 否则钱包读错了我也会跟着信。
   存储键的派生借钱包的 wasm（那是 wasm 的职责，不是判定），值自己解。
   AccountInfo: nonce u32 | consumers u32 | providers u32 | sufficients u32 | free u128 | ... */
const PREFIX_ACCOUNT = '26aa394eea5630e07c48ae0c9558cef7b99d880ec681799c0cf30e8886371da9';
async function freeBalance(ss58) {
  const key = await evalJs(`mapKey('${PREFIX_ACCOUNT}', decodeAddress('${ss58}'))`);
  const v = await rpc('state_getStorage', [key, null]);
  if (!v) return 0n;
  const b = Buffer.from(v.slice(2), 'hex');
  return leU128(b.slice(16, 32));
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
const profile = mkdtempSync(join(tmpdir(), 'basalt-agent-'));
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
  source: `try { localStorage.setItem('basalt.rpc', '${PAGE_RPC}'); localStorage.removeItem('basalt.index'); } catch (e) {}`,
});
await send('Page.navigate', { url: `http://127.0.0.1:${PORT}/index.html` });
await sleep(3000);

const out = [];
const check = (name, ok, extra = '') => {
  out.push(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
  console.log(`${ok ? '✓' : '✗'} ${name}${extra ? ' — ' + extra : ''}`);
};

console.log('\n===== Agent 会话密钥端到端测试 =====');
console.log('测试账户:', ACCT0.s1338);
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
  document.getElementById('pw1').value = 'agenttest123';
  document.getElementById('pw2').value = 'agenttest123';
  document.getElementById('btn-pw-save').click();
`);
await sleep(4500);
check('进入钱包页', await evalJs(`document.querySelector('.screen.active').id === 's-wallet'`));
check('链版本 ≥ 154', (await evalJs('S.rt && S.rt.specVersion')) >= 154, 'spec ' + await evalJs('S.rt && S.rt.specVersion'));

// ---------- 2. 创建前链上没有会话 ----------
const keysBefore = await sessionKeys();
check('创建前链上没有会话', keysBefore.length === 0, keysBefore.length + ' 个');

// ---------- 3. 通过 UI 创建 ----------
await evalJs(`
  document.getElementById('agent-box').open = true;
  document.getElementById('agent-days').value = '1';
  document.getElementById('agent-per-tx').value = '0.5';
  document.getElementById('agent-window').value = '2';
  document.getElementById('agent-window-h').value = '24';
  document.getElementById('agent-dests').value = '';
`);
await sleep(300);
const agentAddr = await evalJs(`(() => { const k = deriveAgentKey(1000); return k.ss58; })()`);
check('能派生 agent 密钥地址', /^ba[a-zA-Z0-9]{40,}$/.test(agentAddr), agentAddr);

const hBefore = await blockNumber();
await evalJs(`document.getElementById('btn-agent-create').click()`);
await waitIdle('创建会话密钥');

// ---------- 4. 链上验证 ----------
const created = await waitUntil('会话出现在链上', async () => (await sessionKeys()).length === 1, 90000);
check('链上出现 1 个会话', created, (await sessionKeys()).length + ' 个');

if (created) {
  const s = await readSession((await sessionKeys())[0]);
  const now = await blockNumber();
  check('单笔上限 = 0.5 BSLT', s && s.perTx === 500000000000n, s ? fmt(s.perTx) : 'null');
  check('周期上限 = 2 BSLT', s && s.windowLimit === 2000000000000n, s ? fmt(s.windowLimit) : 'null');
  check('周期长度 = 24 小时（7200 块）', s && s.windowBlocks === 7200, s ? String(s.windowBlocks) : 'null');
  check('到期时间在未来 1 天内', s && s.expiresAt > now && s.expiresAt <= now + 7300,
    s ? `剩 ${s.expiresAt - now} 块` : 'null');
  check('已用额度 = 0', s && s.spent === 0n);
  check('Session 编码 93 字节（空白名单）', s && s.len === 93, s ? s.len + ' B' : 'null');
  console.log('    区块：创建前', hBefore, '→ 现在', now);
}

// ---------- 5. UI 状态 ----------
const summary = await evalJs(`document.getElementById('agent-summary').textContent`);
check('面板摘要显示 1 个', /1/.test(summary), summary);
const listTxt = await evalJs(`document.getElementById('agent-list').textContent.replace(/\\s+/g,' ').trim()`);
check('列表显示剩余额度', /本周期剩/.test(listTxt), listTxt.slice(0, 60));

// ---------- 6. 补 gas（会话密钥自己付手续费，没钱就花不出去） ----------
const gasBefore = await freeBalance(agentAddr);
await evalJs(`document.querySelector('#agent-list [data-fund]').click()`);
await waitIdle('补 gas');
const gasAfter = await freeBalance(agentAddr);
check('补 gas 后会话密钥有余额', gasAfter >= 1000000000000n, `${fmt(gasBefore)} → ${fmt(gasAfter)} BSLT`);

// ---------- 7. 会话密钥自己签名花钱（execute 真实路径） ----------
const sKey = (await sessionKeys())[0];
const merchantBefore = await freeBalance(MERCHANT);
const SPEND = 300000000000n;   // 0.3 BSLT，在单笔 0.5 / 周期 2 的额度内

const execHash = await evalJs(`(async () => {
  const key = deriveAgentKey(1000);
  const acct = await readAccount(key.addr);
  const dest = decodeAddress(${JSON.stringify(MERCHANT)});
  const inner = cat(new Uint8Array([PALLET_BALANCES, CALL_TRANSFER_KEEP_ALIVE, 0x00]),
                    dest, compactU(${SPEND}n));
  // pallet_agent_account::execute(owner, call)，由会话密钥签名发起
  const call = cat(new Uint8Array([PALLET_AGENT_ACCOUNT, AGENT_EXECUTE]), S.addr, inner);
  const framed = buildExtrinsic(call, acct.nonce, { addr: key.addr, pubkey: key.pubkey, index: 1000 });
  return await rpc('author_submitExtrinsic', ['0x' + hex(framed)]);
})()`);
check('execute 交易已提交', /^0x[0-9a-f]{64}$/.test(execHash || ''), (execHash || '').slice(0, 12) + '…');

const paid = await waitUntil('收款方到账', async () => (await freeBalance(MERCHANT)) >= merchantBefore + SPEND, 90000);
check('会话密钥花出 0.3 BSLT 到账', paid,
  `${fmt(merchantBefore)} → ${fmt(await freeBalance(MERCHANT))} BSLT`);

const s2 = await readSession(sKey);
check('链上已用额度 = 0.3', s2 && s2.spent === SPEND, s2 ? fmt(s2.spent) : 'null');

// ---------- 8. 超单笔上限必须被链上拒绝 ----------
// 优先用 system_dryRun 拿具体错误；公网 RPC 会拒掉 dryRun，
// 那就真发一笔，用「收款方没收到、额度没变」来证明链上确实拒了。
const mBefore2 = await freeBalance(MERCHANT);
const over = await evalJs(`(async () => {
  const key = deriveAgentKey(1000);
  const acct = await readAccount(key.addr);
  const dest = decodeAddress(${JSON.stringify(MERCHANT)});
  const inner = cat(new Uint8Array([PALLET_BALANCES, CALL_TRANSFER_KEEP_ALIVE, 0x00]),
                    dest, compactU(600000000000n));   // 0.6 > 单笔上限 0.5
  const call = cat(new Uint8Array([PALLET_AGENT_ACCOUNT, AGENT_EXECUTE]), S.addr, inner);
  const framed = buildExtrinsic(call, acct.nonce, { addr: key.addr, pubkey: key.pubkey, index: 1000 });
  try {
    return { dry: decodeApplyResult(await rpc('system_dryRun', ['0x' + hex(framed)])) };
  } catch (e) {
    return { hash: await rpc('author_submitExtrinsic', ['0x' + hex(framed)]) };
  }
})()`);
if (over && over.dry !== undefined) {
  check('超单笔上限被链上拒绝', !!over.dry && /PerTx|limit|Limit/i.test(over.dry), String(over.dry || '没报错').slice(0, 60));
} else {
  check('超单笔上限交易已提交（dryRun 不可用，改看链上效果）',
    /^0x[0-9a-f]{64}$/.test((over && over.hash) || ''), String((over && over.hash) || '').slice(0, 12) + '…');
  await sleep(6000);
}
check('被拒后收款方没收到钱', (await freeBalance(MERCHANT)) === mBefore2);
const s3 = await readSession(sKey);
check('被拒后已用额度仍是 0.3', s3 && s3.spent === SPEND, s3 ? fmt(s3.spent) : 'null');

// ---------- 9. 撤销 ----------
await evalJs(`window.confirm = () => true;`);
await evalJs(`document.querySelector('#agent-list [data-revoke]').click()`);
await waitIdle('撤销会话');
const revoked = await waitUntil('会话从链上消失', async () => (await sessionKeys()).length === 0, 90000);
check('撤销后链上会话消失', revoked, (await sessionKeys()).length + ' 个');

console.log('\n===== 结果 =====');
out.forEach(l => console.log(l));
console.log('\n控制台错误：' + (errors.length ? '\n  ' + errors.join('\n  ') : '无'));
const failed = out.filter(l => l.startsWith('✗')).length;
console.log(`\n通过 ${out.length - failed}/${out.length}，未捕获异常 ${errors.length} 条`);

ws.close();
chrome.kill();
server.close();
process.exit(failed || errors.length ? 1 : 0);
