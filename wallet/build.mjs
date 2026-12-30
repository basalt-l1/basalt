// 构建产物：
//   1) index.html  —— 单文件网页版（wasm 内嵌 base64，零外部依赖）
//   2) ext/        —— Chrome MV3 扩展（拆出 app.js / app.css，因为 MV3 禁止内联脚本）
// 两者都来自同一个模板 src/app.html，改界面只改那一处。
//
// 用法：node build.mjs
import { readFileSync, writeFileSync, mkdirSync, existsSync } from 'node:fs';
import { deflateSync, deflateRawSync } from 'node:zlib';

const WASM = 'C:/Users/bo/pqif/target/wasm32-unknown-unknown/release/basalt_wallet_wasm.wasm';
const TPL = new URL('./src/app.html', import.meta.url);
const OUT = new URL('./index.html', import.meta.url);
const EXT = new URL('./ext/', import.meta.url);

const wasm = readFileSync(WASM);
const b64 = wasm.toString('base64');
const tpl = readFileSync(TPL, 'utf8');

if (!tpl.includes('__WASM_BASE64__')) throw new Error('模板里找不到 __WASM_BASE64__ 占位符');

// ---------- 1. 单文件网页版 ----------
const html = tpl.replace('__WASM_BASE64__', b64);
writeFileSync(OUT, html);

// 官网那份是同一个文件。以前靠手工复制，源码一改就忘，官网钱包停在旧版
// （踩过一次：三项修复全都没进 site/wallet.html）。这里直接写，不再手工同步。
const SITE = new URL('../site/wallet.html', import.meta.url);
mkdirSync(new URL('../site/', import.meta.url), { recursive: true });
writeFileSync(SITE, html);

const kb = (n) => (n / 1024).toFixed(0) + ' KB';
console.log('wasm  ', kb(wasm.length));
console.log('base64', kb(b64.length));
console.log('html  ', kb(html.length), '-> index.html + site/wallet.html');

// ---------- 2. 扩展 ----------
const styleMatch = tpl.match(/<style>([\s\S]*?)<\/style>/);
const scriptMatch = tpl.match(/<script>([\s\S]*?)<\/script>/);
if (!styleMatch) throw new Error('模板里找不到 <style>');
if (!scriptMatch) throw new Error('模板里找不到 <script>');

const css = styleMatch[1];
const js = scriptMatch[1].replace('__WASM_BASE64__', b64);

// MV3 禁止内联脚本，改成外链；样式也外链，顺便省一次解析
const popup = tpl
  .replace(/<style>[\s\S]*?<\/style>/, '<link rel="stylesheet" href="app.css">')
  .replace(/<script>[\s\S]*?<\/script>/, '<script src="app.js"></script>');

// 弹窗尺寸：模板里 html,body{height:100%} 在弹窗里撑不开，这里覆盖掉
const popupCss = `
/* ---------- Chrome 扩展弹窗尺寸 ---------- */
html,body{width:380px;min-width:380px;min-height:560px;height:auto}
body{min-height:560px}
`;

if (!existsSync(EXT)) mkdirSync(EXT, { recursive: true });
writeFileSync(new URL('./popup.html', EXT), popup);
writeFileSync(new URL('./app.css', EXT), css + popupCss);
writeFileSync(new URL('./app.js', EXT), js);

const manifest = {
  manifest_version: 3,
  name: 'Basalt 玄武 · 抗量子钱包',
  version: '0.4.0',
  description: 'Basalt 链的抗量子（ML-DSA-87）钱包：转账、发行与管理链上资产、领取空投。',
  // clipboardWrite：扩展弹窗里 navigator.clipboard.writeText 需要该权限，否则「复制地址/验证信息」会被拒。
  permissions: ['clipboardWrite'],
  action: {
    default_popup: 'popup.html',
    default_title: 'Basalt 钱包',
    default_icon: { 16: 'icons/icon16.png', 32: 'icons/icon32.png', 48: 'icons/icon48.png', 128: 'icons/icon128.png' },
  },
  icons: { 16: 'icons/icon16.png', 32: 'icons/icon32.png', 48: 'icons/icon48.png', 128: 'icons/icon128.png' },
  // 主网 RPC 直接给权限：默认节点就是 https://rpc.basaltpq.com，装上就能用，不需要再点授权。
  // 本地节点也保留，方便自建节点调试；其他自定义节点通过 optional_host_permissions 在用户保存时申请。
  host_permissions: ['https://rpc.basaltpq.com/*', 'https://basaltpq.com/*', 'http://127.0.0.1/*', 'http://localhost/*'],
  optional_host_permissions: ['http://*/*', 'https://*/*'],
  content_security_policy: {
    extension_pages: "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'",
  },
  minimum_chrome_version: '103',
};
writeFileSync(new URL('./manifest.json', EXT), JSON.stringify(manifest, null, 2) + '\n');

// ---------- 3. 图标 ----------
const CRC_TABLE = (() => {
  const t = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xEDB88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c;
  }
  return t;
})();
function crc32(buf) {
  let c = -1;
  for (let i = 0; i < buf.length; i++) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const t = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(Buffer.concat([t, data])));
  return Buffer.concat([len, t, data, crc]);
}
function encodePng(size, rgba) {
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; ihdr[9] = 6;                       // 8bit, RGBA
  const stride = size * 4 + 1;
  const raw = Buffer.alloc(stride * size);
  for (let y = 0; y < size; y++) {
    raw[y * stride] = 0;                          // filter: none
    rgba.copy(raw, y * stride + 1, y * size * 4, (y + 1) * size * 4);
  }
  return Buffer.concat([sig, chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw, { level: 9 })), chunk('IEND', Buffer.alloc(0))]);
}

/* 深色圆角底 + 天蓝色菱形环。用 4x 超采样做抗锯齿，16px 下也不糊。 */
function drawIcon(size) {
  const SS = 4;
  const buf = Buffer.alloc(size * size * 4);
  const cx = (size - 1) / 2, cy = (size - 1) / 2;
  const rBg = size * 0.5 - 0.5;
  const rOuter = size * 0.40, rInner = size * 0.21;
  const BG = [0x07, 0x0B, 0x12], CYAN = [0x3F, 0xC8, 0xFF];

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let r = 0, g = 0, b = 0, a = 0;
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const px = x + (sx + 0.5) / SS, py = y + (sy + 0.5) / SS;
          const nx = Math.abs(px - cx) / rBg, ny = Math.abs(py - cy) / rBg;
          if (Math.pow(nx, 6) + Math.pow(ny, 6) > 1) continue;    // 圆角外
          const d = Math.abs(px - cx) + Math.abs(py - cy);
          const inRing = d <= rOuter && d > rInner;
          const inCore = d <= rInner * 0.5;
          const c = (inRing || inCore) ? CYAN : BG;
          r += c[0]; g += c[1]; b += c[2]; a += 255;
        }
      }
      const n = SS * SS;
      const i = (y * size + x) * 4;
      buf[i] = Math.round(r / n); buf[i + 1] = Math.round(g / n);
      buf[i + 2] = Math.round(b / n); buf[i + 3] = Math.round(a / n);
    }
  }
  return encodePng(size, buf);
}

const ICONS = new URL('./icons/', EXT);
if (!existsSync(ICONS)) mkdirSync(ICONS, { recursive: true });
for (const s of [16, 32, 48, 128]) {
  writeFileSync(new URL(`./icon${s}.png`, ICONS), drawIcon(s));
}

console.log('ext   ', 'popup.html / app.js ' + kb(js.length) + ' / app.css ' + kb(css.length) + ' / manifest.json / 4 个图标');

// ---------- 4. 扩展 zip ----------
/* 自己打 zip：本机没有 zip 命令，PowerShell 的 Compress-Archive 会写成
   `icons\icon16.png` 这种反斜杠路径，Chrome 加载时直接报错。
   这里统一用正斜杠，并置 UTF-8 文件名标志位（0x0800）。
   以前 zip 是单独用临时脚本打的，源码一改就忘 —— 现在跟构建绑在一起。 */
function zipStore(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;

  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, 'utf8');
    const crc = crc32(data);
    // ZIP method 8 要求**裸 deflate**。deflateSync 产出的是带 zlib 头的流，
    // 用它打出来的包 Python/Chrome 解压会报 "invalid stored block lengths"。
    const comp = deflateRawSync(data, { level: 9 });
    const useDeflate = comp.length < data.length;
    const body = useDeflate ? comp : data;
    const method = useDeflate ? 8 : 0;

    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);              // version needed
    lh.writeUInt16LE(0x0800, 6);          // UTF-8 文件名
    lh.writeUInt16LE(method, 8);
    lh.writeUInt16LE(0, 10);              // mod time
    lh.writeUInt16LE(0x21, 12);           // mod date: 1980-01-01
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(body.length, 18);
    lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(nameBuf.length, 26);
    lh.writeUInt16LE(0, 28);
    locals.push(lh, nameBuf, body);

    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);              // version made by
    ch.writeUInt16LE(20, 6);              // version needed
    ch.writeUInt16LE(0x0800, 8);
    ch.writeUInt16LE(method, 10);
    ch.writeUInt16LE(0, 12);
    ch.writeUInt16LE(0x21, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(body.length, 20);
    ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(nameBuf.length, 28);
    ch.writeUInt16LE(0, 30);              // extra len
    ch.writeUInt16LE(0, 32);              // comment len
    ch.writeUInt16LE(0, 34);              // disk number
    ch.writeUInt16LE(0, 36);              // internal attrs
    ch.writeUInt32LE(0, 38);              // external attrs
    ch.writeUInt32LE(offset, 42);
    centrals.push(ch, nameBuf);

    offset += lh.length + nameBuf.length + body.length;
  }

  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(0, 4);
  eocd.writeUInt16LE(0, 6);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  eocd.writeUInt16LE(0, 20);
  return Buffer.concat([...locals, cd, eocd]);
}

const ZIP_FILES = ['manifest.json', 'popup.html', 'app.js', 'app.css',
  'icons/icon16.png', 'icons/icon32.png', 'icons/icon48.png', 'icons/icon128.png'];
const zipBuf = zipStore(ZIP_FILES.map(name => ({ name, data: readFileSync(new URL('./' + name, EXT)) })));
writeFileSync(new URL('./basalt-wallet-ext.zip', import.meta.url), zipBuf);
console.log('zip   ', kb(zipBuf.length), '-> basalt-wallet-ext.zip（' + ZIP_FILES.length + ' 个文件）');
