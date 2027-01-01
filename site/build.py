#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Basalt 站点构建脚本：中英双语。把 _src/*.html 与 _src/en/*.html 片段套上统一导航/页脚，
并把中英文白皮书 Markdown 渲染成页面。"""
import io, os, re, html

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
EN_DIR = os.path.join(HERE, 'en')

X_URL = 'https://x.com/basalt_l1'
TG_URL = 'https://t.me/basalt_l1'
SITE_URL = 'https://basaltpq.com'
OG_IMAGE = SITE_URL + '/og-image.png'

NAV_ZH = [
    ('index.html', '首页'),
    ('intro.html', '简介'),
    ('features.html', '功能'),
    ('assets.html', '资产'),
    ('dex.html', '市场'),
    ('developers.html', '开发者'),
    ('tokenomics.html', '代币经济'),
    ('network.html', '网络'),
    ('explorer.html', '浏览器'),
    ('whitepaper.html', '白皮书'),
]
NAV_EN = [
    ('index.html', 'Home'),
    ('intro.html', 'About'),
    ('features.html', 'Features'),
    ('assets.html', 'Assets'),
    ('dex.html', 'Market'),
    ('developers.html', 'Developers'),
    ('tokenomics.html', 'Tokenomics'),
    ('network.html', 'Network'),
    ('explorer.html', 'Explorer'),
    ('whitepaper.html', 'Whitepaper'),
]

SVG_X = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M18.9 2H22l-6.8 7.8L23 22h-6.3l-4.9-6.5L6.2 22H3l7.3-8.4L1.6 2h6.4l4.4 5.9L18.9 2Zm-1.1 18h1.7L7.3 3.8H5.5L17.8 20Z"/></svg>'
SVG_TG = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21.9 3.4 18.6 20c-.2 1.1-.9 1.4-1.8.9l-4.9-3.6-2.4 2.3c-.3.3-.5.5-1 .5l.4-5 9.1-8.2c.4-.4-.1-.6-.6-.2L6.2 13.5 1.4 12c-1-.3-1-1 .2-1.5L20.5 2.6c.9-.3 1.6.2 1.4.8Z"/></svg>'

SOCIAL = f'''<div class="socials">
        <a href="{X_URL}" target="_blank" rel="noopener">{SVG_X}<span>X · @basalt_l1</span></a>
        <a href="{TG_URL}" target="_blank" rel="noopener">{SVG_TG}<span>Telegram · basalt_l1</span></a>
      </div>'''


def nav_html(active, lang):
    items = NAV_ZH if lang == 'zh' else NAV_EN
    links = ''.join(
        '<a href="./%s"%s>%s</a>' % (h, ' class="on"' if h == active else '', t)
        for h, t in items
    )
    if lang == 'zh':
        ticker_label, wallet_href, wallet_label = '主网', './wallet.html', '钱包'
        lang_href, lang_label = './en/index.html', 'EN'
    else:
        ticker_label, wallet_href, wallet_label = 'Mainnet', '../wallet.html', 'Wallet'
        lang_href, lang_label = '../index.html', '中文'
    mlinks = links + '<a href="%s">%s</a>' % (wallet_href, wallet_label)
    return f'''<nav class="top">
  <div class="wrap">
    <a class="brand" href="./index.html">
      <span class="mark"></span>
      <span class="bname">BASALT<i>玄武</i></span>
    </a>
    <div class="links">{links}</div>
    <div class="right">
      <div class="ticker"><span class="dot" data-live="dot"></span>{ticker_label} <b data-live="block">—</b></div>
      <a class="lang-btn" href="{lang_href}">{lang_label}</a>
      <a class="btn sm primary" href="{wallet_href}">{wallet_label} <span class="arw">→</span></a>
      <details class="mnav"><summary>☰</summary><div class="panel">{mlinks}</div></details>
    </div>
  </div>
</nav>'''


def footer_html(lang):
    if lang == 'zh':
        cols = f'''
      <div>
        <div class="fh">站点</div>
        <a class="fl" href="./intro.html">项目简介</a>
        <a class="fl" href="./features.html">功能全集</a>
        <a class="fl" href="./assets.html">资产中心 · 发射台</a>
        <a class="fl" href="./dex.html">市场 · AMM</a>
        <a class="fl" href="./developers.html">开发者文档</a>
        <a class="fl" href="./tokenomics.html">代币经济</a>
        <a class="fl" href="./whitepaper.html">白皮书 v1.0</a>
      </div>
      <div>
        <div class="fh">网络</div>
        <a class="fl" href="./network.html">网络参数</a>
        <a class="fl" href="./explorer.html">区块浏览器</a>
        <a class="fl" href="./wallet.html">抗量子钱包</a>
        <a class="fl" href="./network.html#rpc">RPC 接入</a>
      </div>
      <div>
        <div class="fh">声明</div>
        <a class="fl" href="./whitepaper.html#risk">风险与免责</a>
        <a class="fl" href="./whitepaper.html#security">安全模型</a>
        <a class="fl" href="./whitepaper.html#roadmap">路线图</a>
        <a class="fl" href="./whitepaper.html#params">主网参数</a>
        <a class="fl" href="./privacy.html">隐私政策</a>
      </div>
      <div>
        <div class="fh">社区</div>
        <a class="fl" href="{X_URL}" target="_blank" rel="noopener">X / Twitter · @basalt_l1</a>
        <a class="fl" href="{TG_URL}" target="_blank" rel="noopener">Telegram · basalt_l1</a>
        <a class="fl" href="./en/index.html">English Site</a>
        <a class="fl" href="./explorer.html">区块浏览器</a>
      </div>'''
        brand_p = '''抗量子一层公链。账户签名从创世第一天起就是 ML-DSA-87，总量恒定 16,800,000 BSLT，
          Aura 12 秒出块 + GRANDPA 最终确认。'''
        fb_l = 'BASALT · 玄武 — 抗量子一层公链 · 主网运行中'
    else:
        cols = f'''
      <div>
        <div class="fh">Site</div>
        <a class="fl" href="./intro.html">About</a>
        <a class="fl" href="./features.html">Features</a>
        <a class="fl" href="./assets.html">Assets · Launchpad</a>
        <a class="fl" href="./dex.html">Market · AMM</a>
        <a class="fl" href="./developers.html">Developer Docs</a>
        <a class="fl" href="./tokenomics.html">Tokenomics</a>
        <a class="fl" href="./whitepaper.html">Whitepaper v1.0</a>
      </div>
      <div>
        <div class="fh">Network</div>
        <a class="fl" href="./network.html">Parameters</a>
        <a class="fl" href="./explorer.html">Explorer</a>
        <a class="fl" href="../wallet.html">Wallet</a>
        <a class="fl" href="./network.html#rpc">RPC Access</a>
      </div>
      <div>
        <div class="fh">Legal</div>
        <a class="fl" href="./whitepaper.html#risk">Risks &amp; Disclaimer</a>
        <a class="fl" href="./whitepaper.html#security">Security Model</a>
        <a class="fl" href="./whitepaper.html#roadmap">Roadmap</a>
        <a class="fl" href="./whitepaper.html#params">Mainnet Parameters</a>
        <a class="fl" href="./privacy.html">Privacy Policy</a>
      </div>
      <div>
        <div class="fh">Community</div>
        <a class="fl" href="{X_URL}" target="_blank" rel="noopener">X / Twitter · @basalt_l1</a>
        <a class="fl" href="{TG_URL}" target="_blank" rel="noopener">Telegram · basalt_l1</a>
        <a class="fl" href="../index.html">中文站点</a>
        <a class="fl" href="./explorer.html">Block Explorer</a>
      </div>'''
        brand_p = '''A post-quantum Layer 1. Account signatures have been ML-DSA-87 since genesis.
          Fixed supply of 16,800,000 BSLT. Aura 12-second blocks with GRANDPA finality.'''
        fb_l = 'BASALT · 玄武 — Post-Quantum Layer 1 · Mainnet Live'
    return f'''<footer class="site">
  <div class="wrap">
    <div class="cols">
      <div>
        <a class="brand" href="./index.html" style="margin-bottom:14px">
          <span class="mark"></span>
          <span class="bname">BASALT<i>玄武</i></span>
        </a>
        <p class="small mute" style="max-width:30em;margin:14px 0 0">
          {brand_p}
        </p>
        {SOCIAL}
      </div>
{cols}
    </div>
    <div class="fb">
      <div>{fb_l}</div>
      <div>RPC <a href="https://rpc.basaltpq.com" target="_blank" rel="noopener">rpc.basaltpq.com</a> · P2P p2p.basaltpq.com</div>
    </div>
  </div>
</footer>'''


def _asset_ver(rel):
    """静态资源版本号 = 内容 md5 前 10 位。Cloudflare 对 css/js 默认缓存 4 小时，
    改完不换 URL 用户会一直拿到旧文件；带上 ?v= 后 HTML 一刷新就会拉新资源。"""
    import hashlib
    try:
        with open(os.path.join(HERE, rel), 'rb') as f:
            return hashlib.md5(f.read()).hexdigest()[:10]
    except Exception:
        return '0'


def layout(title, desc, body, active, lang='zh', scripts=''):
    prefix = './' if lang == 'zh' else '../'
    v_css = _asset_ver('assets/site.css')
    v_js = _asset_ver('assets/site.js')
    v_bg = _asset_ver('assets/bg.js')
    v_fx = _asset_ver('assets/fx.js')
    v_ico = _asset_ver('favicon.svg')
    canonical = SITE_URL + ('/' if lang == 'zh' else '/en/') + active
    q_title = html.escape(title, quote=True)
    q_desc = html.escape(desc, quote=True)
    locale = 'zh_CN' if lang == 'zh' else 'en_US'
    return f'''<!DOCTYPE html>
<html lang="{'zh-CN' if lang == 'zh' else 'en'}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,viewport-fit=cover">
<title>{title}</title>
<meta name="description" content="{desc}">
<meta name="theme-color" content="#03060C">
<link rel="canonical" href="{canonical}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="BASALT 玄武">
<meta property="og:locale" content="{locale}">
<meta property="og:url" content="{canonical}">
<meta property="og:title" content="{q_title}">
<meta property="og:description" content="{q_desc}">
<meta property="og:image" content="{OG_IMAGE}">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="BASALT 玄武 — Post-Quantum Layer 1">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{q_title}">
<meta name="twitter:description" content="{q_desc}">
<meta name="twitter:image" content="{OG_IMAGE}">
<link rel="icon" href="{prefix}favicon.ico" sizes="any">
<link rel="icon" href="{prefix}favicon.svg?v={v_ico}" type="image/svg+xml">
<link rel="icon" type="image/png" sizes="32x32" href="{prefix}favicon-32.png?v={v_ico}">
<link rel="apple-touch-icon" href="{prefix}apple-touch-icon.png?v={v_ico}">
<link rel="alternate" hreflang="{'en' if lang == 'zh' else 'zh-CN'}" href="{'en/index.html' if lang == 'zh' else '../index.html'}">
<link rel="stylesheet" href="{prefix}assets/site.css?v={v_css}">
</head>
<body>
{nav_html(active, lang)}
{body}
{footer_html(lang)}
<script src="{prefix}assets/site.js?v={v_js}" defer></script>
<script src="{prefix}assets/bg.js?v={v_bg}" defer></script>
<script src="{prefix}assets/fx.js?v={v_fx}" defer></script>{scripts}
</body>
</html>
'''


# ---------------- Markdown 渲染（白皮书用，够用即可） ----------------
def esc(s):
    return html.escape(s, quote=False)

def inline(s):
    s = esc(s)
    s = re.sub(r'`([^`]+)`', lambda m: '<code>%s</code>' % m.group(1), s)
    s = re.sub(r'\*\*([^*]+)\*\*', r'<strong>\1</strong>', s)
    return s

FIXED_IDS = [
    ('风险', 'risk'), ('risk', 'risk'),
    ('安全模型', 'security'), ('security model', 'security'),
    ('路线图', 'roadmap'), ('roadmap', 'roadmap'),
    ('网络参数', 'params'), ('network parameters', 'params'),
    ('代币经济', 'tokenomics'), ('token economics', 'tokenomics'), ('tokenomics', 'tokenomics'),
    ('功能层', 'features'), ('features', 'features'),
    ('密码学', 'crypto'), ('cryptograph', 'crypto'),
    ('共识与出块', 'consensus'), ('consensus and', 'consensus'),
    ('背景', 'background'), ('background', 'background'),
    ('摘要', 'abstract'), ('abstract', 'abstract'),
]

def slugify(text, seen):
    low = text.lower()
    for kw, fid in FIXED_IDS:
        if kw in low and fid not in seen:
            seen[fid] = 1
            return fid
    base = re.sub(r'[^\w\u4e00-\u9fff]+', '-', text).strip('-').lower() or 'sec'
    base = 'wp-' + base
    if base in seen:
        seen[base] += 1
        base = '%s-%d' % (base, seen[base])
    else:
        seen[base] = 1
    return base

def md_to_html(md):
    lines = md.replace('\r\n', '\n').split('\n')
    out, toc = [], []
    seen = {}
    i = 0
    n = len(lines)
    in_list = None
    para = []

    def flush_para():
        nonlocal para
        if para:
            out.append('<p>' + inline(' '.join(x.strip() for x in para)) + '</p>')
            para = []

    def close_list():
        nonlocal in_list
        if in_list:
            out.append('</%s>' % in_list)
            in_list = None

    while i < n:
        line = lines[i]
        st = line.strip()
        if st.startswith('```'):
            flush_para(); close_list()
            i += 1
            buf = []
            while i < n and not lines[i].strip().startswith('```'):
                buf.append(lines[i]); i += 1
            i += 1
            out.append('<pre>' + esc('\n'.join(buf)) + '</pre>')
            continue
        if not st:
            flush_para(); close_list(); i += 1; continue
        if st == '---':
            flush_para(); close_list(); out.append('<hr>'); i += 1; continue
        m = re.match(r'^(#{1,3})\s+(.*)$', st)
        if m:
            flush_para(); close_list()
            lvl = len(m.group(1)); txt = m.group(2).strip()
            hid = slugify(txt, seen)
            if lvl == 1:
                out.append('<h1 id="%s">%s</h1>' % (hid, inline(txt)))
            else:
                out.append('<h%d id="%s">%s</h%d>' % (lvl, hid, inline(txt), lvl))
                toc.append((lvl, hid, txt))
            i += 1; continue
        if st.startswith('|') and i + 1 < n and re.match(r'^\|[\s:\-|]+\|$', lines[i + 1].strip()):
            flush_para(); close_list()
            head = [c.strip() for c in st.strip('|').split('|')]
            i += 2
            rows = []
            while i < n and lines[i].strip().startswith('|'):
                rows.append([c.strip() for c in lines[i].strip().strip('|').split('|')])
                i += 1
            t = ['<table><thead><tr>' + ''.join('<th>%s</th>' % inline(c) for c in head) + '</tr></thead><tbody>']
            for r in rows:
                t.append('<tr>' + ''.join('<td>%s</td>' % inline(c) for c in r) + '</tr>')
            t.append('</tbody></table>')
            out.append(''.join(t))
            continue
        if st.startswith('> '):
            flush_para(); close_list()
            buf = []
            while i < n and lines[i].strip().startswith('> '):
                buf.append(lines[i].strip()[2:]); i += 1
            out.append('<blockquote>' + inline(' '.join(buf)) + '</blockquote>')
            continue
        m = re.match(r'^([-*])\s+(.*)$', st)
        mo = re.match(r'^(\d+)\.\s+(.*)$', st)
        if m or mo:
            flush_para()
            kind = 'ul' if m else 'ol'
            if in_list != kind:
                close_list(); out.append('<%s>' % kind); in_list = kind
            item = m.group(2) if m else mo.group(2)
            out.append('<li>' + inline(item) + '</li>')
            i += 1; continue
        para.append(line); i += 1
    flush_para(); close_list()
    return '\n'.join(out), toc

def build_whitepaper(lang):
    if lang == 'zh':
        md_path = os.path.join(ROOT, 'docs', 'whitepaper-zh.md')
        head = '''<div class="pagehead">
  <div class="wrap">
    <div class="kicker">Whitepaper · v1.0 · 2026-12-30</div>
    <h1>Basalt（玄武）白皮书</h1>
    <p class="lede">抗量子一层公链 · 从创世第一天起使用格签名。<b>主网已上线运行</b>，公开 RPC <code>https://rpc.basaltpq.com</code>。本文档描述协议设计、密码学、共识、代币经济、功能层、安全模型与路线图。</p>
    <div class="cta">
      <a class="btn" href="./whitepaper.md" download>下载 Markdown <span class="arw">↓</span></a>
      <a class="btn" href="./features.html">功能全集</a>
      <a class="btn" href="./explorer.html">查看链上实时数据</a>
    </div>
  </div>
</div>'''
        title = '白皮书 · Basalt 玄武 抗量子一层公链'
        desc = 'Basalt（玄武）白皮书 v1.0：抗量子签名 ML-DSA-87、Aura + GRANDPA 共识、代币经济、功能层、安全模型与路线图。'
        toc_head = '目录'
        prev_link = '<a href="./index.html">← 返回首页</a>'
        next_link = '<a href="./features.html">功能全集 →</a>'
    else:
        md_path = os.path.join(ROOT, 'docs', 'whitepaper-en.md')
        head = '''<div class="pagehead">
  <div class="wrap">
    <div class="kicker">Whitepaper · v1.0 · 2026-12-30</div>
    <h1>Basalt Whitepaper</h1>
    <p class="lede">A post-quantum Layer 1 · lattice signatures from genesis. <b>Mainnet is live</b> with public RPC <code>https://rpc.basaltpq.com</code>. This document covers protocol design, cryptography, consensus, token economics, the feature layer, security model and roadmap.</p>
    <div class="cta">
      <a class="btn" href="./whitepaper.md" download>Download Markdown <span class="arw">↓</span></a>
      <a class="btn" href="./features.html">All Features</a>
      <a class="btn" href="./explorer.html">Live Chain Data</a>
    </div>
  </div>
</div>'''
        title = 'Whitepaper · Basalt — Post-Quantum Layer 1'
        desc = 'Basalt Whitepaper v1.0: ML-DSA-87 post-quantum signatures, Aura + GRANDPA consensus, tokenomics, feature layer, security model and roadmap.'
        toc_head = 'Contents'
        prev_link = '<a href="./index.html">← Back to Home</a>'
        next_link = '<a href="./features.html">All Features →</a>'
    md = io.open(md_path, encoding='utf-8').read()
    body_html, toc = md_to_html(md)
    body_html = re.sub(r'^<h1[^>]*>.*?</h1>\s*<p>.*?</p>\s*', '', body_html, count=1, flags=re.S)
    body_html = re.sub(r'^<p>(Version|版本) ', r'<p class="meta">\1 ', body_html, count=1)
    toc_html = '<div class="th">%s</div>' % toc_head + ''.join(
        '<a class="%s" href="#%s">%s</a>' % ('lv3' if lvl == 3 else 'lv2', hid, esc(txt))
        for lvl, hid, txt in toc
    )
    body = f'''{head}
<div class="wrap">
  <div class="doc">
    <aside class="toc">{toc_html}</aside>
    <article class="body">
{body_html}
      <div class="docnav">
        {prev_link}
        {next_link}
      </div>
    </article>
  </div>
</div>'''
    return layout(title, desc, body, 'whitepaper.html', lang)

PAGES_ZH = {
    'index.html': ('Basalt 玄武 · 抗量子一层公链 · 主网运行中',
                   'Basalt（玄武）是一条抗量子的一层公链：账户签名 ML-DSA-87，Aura 12 秒出块 + GRANDPA 最终确认，总量恒定 16,800,000 BSLT，内置资产、治理、AI Agent 会话密钥与隐私池。',
                   'index.html'),
    'intro.html': ('项目简介 · Basalt 玄武',
                   'Basalt（玄武）简介：为什么现在必须换抗量子签名，我们和传统 ECC 链、纯 PoW 抗量子链的差别，以及三条同时成立的设计。',
                   'intro.html'),
    'features.html': ('功能全集 · Basalt 玄武',
                   'Basalt 的全部原生功能：抗量子钱包、领取、资产发行、无 sudo 治理、AI Agent 会话密钥账户、高安全账户、隐私池与 ZK、多签、Vesting、定时任务、链上治理升级、验证人集合与区块浏览器。',
                   'features.html'),
    'tokenomics.html': ('代币经济 · Basalt 玄武',
                   'BSLT 代币经济：总量 16,800,000，75% 领取池 / 12.5% 团队 / 12.5% 生态，无预挖无通胀，领取规则、出块报酬与手续费模型。',
                   'tokenomics.html'),
    'network.html': ('网络与接入 · Basalt 玄武',
                   'Basalt 主网参数与接入方式：RPC https://rpc.basaltpq.com、P2P p2p.basaltpq.com、节点角色、链规格与实时网络状态。',
                   'network.html'),
    'explorer.html': ('区块浏览器 · Basalt 玄武',
                   'Basalt 区块浏览器：按区块高度、区块哈希或 SS58 地址查询主网实时数据。',
                   'explorer.html'),
    'assets.html': ('资产中心 · 发射台 · Basalt 玄武',
                   'Basalt 链上资产总览与发行发射台：实时读取 Assets 存储项，填名称/符号/精度生成发行链接，跳转钱包签名发行；说明资产押金、元数据押金与参数规则。',
                   'assets.html'),
    'dex.html': ('市场 · 链上 AMM · Basalt 玄武',
                   'Basalt 链上原生 AMM 市场：实时展示 AssetConversion 交易池、储备与价格（当前只读展示），0.3% Swap 手续费，LP 代币由 PoolAssets 管理，最多 3 跳路径。',
                   'dex.html'),
    'developers.html': ('开发者 · DApp 接入 · Basalt 玄武',
                   'Basalt DApp 开发文档：公开 RPC、账户与 SS58、存储键规则、签名交易字节格式、28 个 pallet 的调用索引、钱包深链与错误码速查。',
                   'developers.html'),
    'privacy.html': ('隐私政策 · Basalt 玄武',
                   'Basalt 隐私政策：私钥不出设备，钱包本地处理；领取服务收集的数据（地址/设备指纹/IP/推文）范围、保留期与删除请求方式。',
                   'privacy.html'),
}

PAGES_EN = {
    'index.html': ('Basalt — Post-Quantum Layer 1 · Mainnet Live',
                   'Basalt is a post-quantum Layer 1: ML-DSA-87 account signatures from genesis, Aura 12-second blocks + GRANDPA finality, fixed supply of 16,800,000 BSLT, native assets, governance, AI-agent session keys and a ZK privacy pool.',
                   'index.html'),
    'intro.html': ('About · Basalt',
                   'What Basalt is, why signatures must move to post-quantum now, and how Basalt compares with ECC chains and PoW-based quantum-resistant chains.',
                   'intro.html'),
    'features.html': ('Features · Basalt',
                   'Every native feature of Basalt: post-quantum wallet, public claim, asset issuance, sudo-free governance, AI-agent session keys, high-security accounts, ZK privacy pool, multisig, vesting, scheduler, on-chain upgrades and the block explorer.',
                   'features.html'),
    'tokenomics.html': ('Tokenomics · Basalt',
                   'BSLT tokenomics: 16,800,000 fixed supply, 75% claim pool / 12.5% team / 12.5% ecosystem, no premine and no inflation, claim rules, block rewards and fee model.',
                   'tokenomics.html'),
    'network.html': ('Network · Basalt',
                   'Basalt mainnet parameters and access: RPC https://rpc.basaltpq.com, P2P p2p.basaltpq.com, node roles, chain spec and live network status.',
                   'network.html'),
    'explorer.html': ('Block Explorer · Basalt',
                   'Basalt block explorer: query live mainnet data by block height, block hash or SS58 address.',
                   'explorer.html'),
    'assets.html': ('Assets · Launchpad · Basalt',
                   'Basalt on-chain assets and launchpad: live Assets storage, fill in name/symbol/decimals to generate a wallet issuance link, plus deposits, metadata rules and parameters.',
                   'assets.html'),
    'dex.html': ('Market · On-chain AMM · Basalt',
                   'Basalt native on-chain AMM market: live AssetConversion pools, reserves and prices (read-only for now), 0.3% swap fee, PoolAssets LP tokens and up to 3-hop paths.',
                   'dex.html'),
    'developers.html': ('Developers · DApp Integration · Basalt',
                   'Basalt DApp developer docs: public RPC, accounts and SS58, storage key rules, signed extrinsic byte layout, call indices for all 28 pallets, wallet deep links and error codes.',
                   'developers.html'),
    'privacy.html': ('Privacy Policy · Basalt',
                   'Basalt privacy policy: keys never leave your device, wallet is local-only; what the claim service processes (address / deviceId / IP / tweet), retention and deletion requests.',
                   'privacy.html'),
}

def build_pages():
    src = os.path.join(HERE, '_src')
    for out_name, (title, desc, active) in PAGES_ZH.items():
        frag = io.open(os.path.join(src, out_name), encoding='utf-8').read()
        io.open(os.path.join(HERE, out_name), 'w', encoding='utf-8').write(layout(title, desc, frag, active, 'zh'))
    os.makedirs(EN_DIR, exist_ok=True)
    for out_name, (title, desc, active) in PAGES_EN.items():
        frag = io.open(os.path.join(src, 'en', out_name), encoding='utf-8').read()
        io.open(os.path.join(EN_DIR, out_name), 'w', encoding='utf-8').write(layout(title, desc, frag, active, 'en'))

def build_seo():
    """生成 sitemap.xml、robots.txt 与 404.html。"""
    import datetime
    today = datetime.date.today().isoformat()
    urls = []
    for name in list(PAGES_ZH) + ['wallet.html', 'whitepaper.html']:
        prio = '1.0' if name == 'index.html' else '0.8'
        urls.append((SITE_URL + '/' + name, prio))
    for name in list(PAGES_EN) + ['whitepaper.html']:
        prio = '0.9' if name == 'index.html' else '0.7'
        urls.append((SITE_URL + '/en/' + name, prio))
    sm = ['<?xml version="1.0" encoding="UTF-8"?>',
          '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">']
    for loc, prio in urls:
        sm.append('  <url><loc>%s</loc><lastmod>%s</lastmod><changefreq>weekly</changefreq><priority>%s</priority></url>'
                  % (loc, today, prio))
    sm.append('</urlset>')
    io.open(os.path.join(HERE, 'sitemap.xml'), 'w', encoding='utf-8').write('\n'.join(sm) + '\n')
    io.open(os.path.join(HERE, 'robots.txt'), 'w', encoding='utf-8').write(
        'User-agent: *\nAllow: /\nSitemap: %s/sitemap.xml\n' % SITE_URL)

    body = '''<section class="tight" style="padding:90px 0 110px">
  <div class="wrap" style="text-align:center;max-width:640px">
    <div class="kicker" style="font-size:72px;font-weight:800;line-height:1;color:#3FC8FF;letter-spacing:.06em">404</div>
    <h1 style="margin:18px 0 10px">页面不存在 · Page not found</h1>
    <p class="sub" style="margin:0 0 26px">你要找的地址不在 Basalt 官网上。可以回到首页，或用区块浏览器查询链上数据。</p>
    <div class="cta" style="justify-content:center">
      <a class="btn primary" href="./index.html">返回首页 <span class="arw">→</span></a>
      <a class="btn" href="./explorer.html">区块浏览器</a>
      <a class="btn" href="./en/index.html">English</a>
    </div>
  </div>
</section>'''
    io.open(os.path.join(HERE, '404.html'), 'w', encoding='utf-8').write(
        layout('404 · 页面不存在 · Basalt 玄武', '访问的页面不存在。', body, '404.html', 'zh'))


if __name__ == '__main__':
    build_pages()
    io.open(os.path.join(HERE, 'whitepaper.html'), 'w', encoding='utf-8').write(build_whitepaper('zh'))
    io.open(os.path.join(EN_DIR, 'whitepaper.html'), 'w', encoding='utf-8').write(build_whitepaper('en'))
    io.open(os.path.join(HERE, 'whitepaper.md'), 'w', encoding='utf-8').write(
        io.open(os.path.join(ROOT, 'docs', 'whitepaper-zh.md'), encoding='utf-8').read())
    io.open(os.path.join(EN_DIR, 'whitepaper.md'), 'w', encoding='utf-8').write(
        io.open(os.path.join(ROOT, 'docs', 'whitepaper-en.md'), encoding='utf-8').read())
    build_seo()
    print('built zh + en + seo')
