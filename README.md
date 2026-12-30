# Basalt（玄武）· Post-Quantum Layer 1

> 抗量子一层公链。账户签名从创世第一天起就是 **ML-DSA-87**，Aura 12 秒出块 + GRANDPA 最终确认，总量恒定 16,800,000 BSLT。
> **主网已上线运行**：RPC `https://rpc.basaltpq.com` · 官网 `https://basaltpq.com`

> ⚠️ **重要声明**：本仓库是 **Basalt（玄武）· basaltpq.com** 的官方源码。GitHub 上同名的
> [`Basalt-Foundation/basalt`](https://github.com/Basalt-Foundation/basalt)（.NET / C#，法国，EVM 桥，MiCA/GDPR 合规方向）
> 与本项目**没有任何关系**，不是同一条链、不是同一个团队、代码库也不共享。详见 [DISCLAIMER.md](./DISCLAIMER.md)。

---

## 主网现状（2026-12-30 实测）

| 项 | 值 |
|---|---|
| 链名 / 节点名 | `Basalt` / `Basalt Node` |
| 节点版本 | `1.0.5-dbe23fbc160` |
| 创世哈希 | `0x3b121d1033a1bc80129b1c6c74ed2bd91052ac2e37e0c33aa43e88605d932a4f` |
| Runtime | `basalt-runtime` specVersion **154**，transactionVersion **6** |
| 共识 | Aura（12 秒出块）+ GRANDPA 最终确认 |
| 账户签名 | ML-DSA-87（CRYSTALS-Dilithium，NIST FIPS 204），Poseidon2 派生地址 |
| 地址格式 | SS58 prefix **1338**，代币 `BSLT`，精度 12 |
| 总量 | 16,800,000 BSLT（恒定，无通胀） |
| 当前验证人 | 1 个（早期主网），另有 1 个全节点 |
| 公开 RPC | `https://rpc.basaltpq.com` |
| P2P | `/dns4/p2p.basaltpq.com/tcp/443/wss/p2p/QmWCPNu9Hc1UJTUtskiDs2Brag3g2xqA2t6E6be5PVeAhT` |

实时数据以链上为准；浏览器、钱包、市场、开发者文档见官网。

## 仓库结构

```
.
├── chain/                 Rust / Substrate 链源码（node、runtime、pallets、primitives、client、frame）
│   ├── pallets/           含自研 pallet：freeclaim、validator-set、agent-account 等
│   └── runtime/           basalt-runtime：pallet 组装、创世配置、主网验证人公钥
├── wallet/                抗量子钱包（单文件网页版 + Chrome MV3 扩展）
│   ├── src/app.html       钱包 UI 与逻辑（助记词、ML-DSA-87 签名、资产发行、领取）
│   ├── wasm-src/          钱包密码学核心（Rust → wasm32）
│   ├── build.mjs          把 wasm 内嵌进单文件 index.html 并生成 ext/
│   └── test-*.mjs         端到端 / 冒烟测试（助记词从环境变量读取，不入库）
├── site/                  官网 basaltpq.com（中英双语，静态生成）
│   ├── _src/              页面片段（zh）与 _src/en（en）
│   ├── assets/            site.css / site.js（含链上读取：资产、AMM 池、浏览器）
│   └── build.py           构建：片段 + 导航/页脚 + 白皮书 → 根目录 html
├── docs/                  白皮书 v1.0 中英文 Markdown
└── chain-spec/            主网 raw chain spec（gzip）
```

## 验证主网

不需要信任官网，直接查公开 RPC：

```sh
RPC=https://rpc.basaltpq.com
call() { curl -s -H 'Content-Type: application/json' \
  -d "{\"id\":1,\"jsonrpc\":\"2.0\",\"method\":\"$1\",\"params\":$2}" "$RPC"; echo; }

call chain_getBlockHash '[0]'      # 创世哈希，应等于上表 0x3b121d10…932a4f
call system_chain '[]'             # "Basalt"
call system_version '[]'           # 1.0.5-dbe23fbc160
call state_getRuntimeVersion '[]'  # specVersion 154 / transactionVersion 6
call system_health '[]'            # 当前节点健康状态
```

主网 raw spec 在 [`chain-spec/basalt-mainnet-spec.json.gz`](./chain-spec/basalt-mainnet-spec.json.gz)，
解压后可用 `basalt-node build-spec` / 任意 Substrate 工具核对创世配置。

## 构建

**链节点**（Rust 1.93.0，工具链固定在 `chain/rust-toolchain`，含 `wasm32v1-none` target）：

```sh
cd chain
cargo build --release -p basalt-node      # 产物 target/release/basalt-node
```

**钱包**（先编 wasm，再打包单文件 HTML 与扩展）：

```sh
cd wallet/wasm-src
cargo build --release --target wasm32-unknown-unknown
cd ..
node build.mjs        # 生成 wallet/index.html 与 wallet/ext/（可用 BASALT_WASM 指定 wasm 路径）
```

**官网**：

```sh
python site/build.py  # 重新生成 site/*.html 与 site/en/*.html
```

## 安全与密钥

- 本仓库**不包含任何私钥、助记词、节点 keystore 或部署凭据**；`.secrets/`、`*.mnemonic`、`**/keystore/` 已在 `.gitignore` 中排除。
- 测试脚本需要助记词时从 `BASALT_MNEMONIC_FILE`（默认 `.secrets/e2e.mnemonic`，本地文件）读取，不会把助记词写进代码。
- 链上主网验证人的**公钥**写在 `chain/runtime/src/genesis_config_presets/mod.rs`（公钥是公开信息，对应私钥离线保存在验证人手中）。
- `chain/` 中出现的 `//Alice` 等开发密钥仅用于本地开发链与单元测试，**不控制主网**。
- 安全问题请勿公开提 issue，先通过官网公布的联系渠道私下报告。

## 来源与许可证

- `chain/` 基于 [Quantus Network](https://github.com/Quantus-Network/chain) 的 Substrate 代码库（MIT）改造而来，保留其 `LICENSE`；部分 crate 标识符（如 `quantus-runtime`）仍沿用上游命名。
- 其余代码（`wallet/`、`site/`、`docs/`）同为 MIT，见 [LICENSE](./LICENSE)。
- 本项目与 Quantus Network、Basalt Foundation 均无隶属或背书关系。

## 链接

- 官网（中/英）：https://basaltpq.com · https://basaltpq.com/en/
- 区块浏览器：https://basaltpq.com/explorer.html
- 钱包：https://basaltpq.com/wallet.html
- 资产中心 / 发射台：https://basaltpq.com/assets.html
- 市场（链上 AMM，只读展示）：https://basaltpq.com/dex.html
- 开发者文档：https://basaltpq.com/developers.html
- 白皮书：[docs/whitepaper-zh.md](./docs/whitepaper-zh.md) · [docs/whitepaper-en.md](./docs/whitepaper-en.md)
- X：https://x.com/basalt_l1 · Telegram：https://t.me/basalt_l1

---

## English summary

**Basalt** is a post-quantum Layer 1 blockchain. Account signatures are **ML-DSA-87** from genesis; blocks are produced by Aura (12 s) and finalised by GRANDPA. Fixed supply: 16,800,000 BSLT. Mainnet is live with public RPC `https://rpc.basaltpq.com` (genesis `0x3b121d10…932a4f`, runtime specVersion 154, SS58 prefix 1338).

This repository contains the chain (`chain/`, Rust/Substrate), the post-quantum wallet (`wallet/`, single-file web app + Chrome MV3 extension, wasm crypto core), the bilingual website (`site/`) and the whitepaper (`docs/`).

**Not affiliated with [`Basalt-Foundation/basalt`](https://github.com/Basalt-Foundation/basalt)** — a different project written in C#/.NET. See [DISCLAIMER.md](./DISCLAIMER.md). No private keys or mnemonics are stored in this repository. MIT licensed; `chain/` is derived from Quantus Network's MIT-licensed Substrate codebase.
