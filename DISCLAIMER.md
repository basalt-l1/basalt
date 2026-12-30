# Disclaimer / 免责声明

Last updated: 2026-12-30

## 1. 名称澄清：与 Basalt Foundation 无关

GitHub 上存在另一个同名项目：

- **`Basalt-Foundation/basalt`**（组织 `Basalt-Foundation`，地区 France，创建于 2026-02-15）
  - 使用 **C# / .NET 9 / NativeAOT** 实现，主打 BFT 共识、EVM 桥、MiCA/GDPR/KYC 合规
  - 仓库列表包括 `basalt`、`basalt-docs`、`basalt-contracts`、`basalt-website`、`Caldera` 等
  - 唯一公开贡献者 `0xZunia`，最后推送 2026-08-05

**本仓库（Basalt 玄武 · https://basaltpq.com）与该组织、该项目没有任何关系**：不是同一条链、不是同一个团队、不共享代码、资金或品牌授权。我们使用 **Rust / Substrate** 实现，签名算法为 **ML-DSA-87**，共识为 **Aura + GRANDPA**，主网创世哈希为 `0x3b121d1033a1bc80129b1c6c74ed2bd91052ac2e37e0c33aa43e88605d932a4f`。

任何把 `Basalt-Foundation/basalt` 的代码、提交记录、测试数量、星标数、贡献者人数当作本项目指标的说法，均属误认。

## 2. 与 Quantus Network 的关系

`chain/` 目录基于 [Quantus Network](https://github.com/Quantus-Network/chain) 的 MIT 许可 Substrate 代码库改造，保留了其 `LICENSE`。部分 crate 名称（如 `quantus-runtime`）与测试数据仍沿用上游命名。本项目与 Quantus Network 无隶属、合作或背书关系。

## 3. 主网阶段与风险

- Basalt 主网目前处于**早期阶段**：验证人数量很少（当前 1 个出块验证人 + 1 个全节点），去中心化程度有限。
- 本项目为开源软件，按“现状”提供，不附带任何明示或默示担保。使用、运行节点、发行资产或与链交互的风险由使用者自行承担。
- 本仓库中的任何内容（包括白皮书、官网文案、代币经济说明）**不构成投资建议、证券发行、要约或招揽**。BSLT 不是投资产品，不承诺任何回报或价格。
- 资产发行（`pallet-assets`）与 AMM 交易均为无许可的链上功能；第三方发行的资产与其价格、流动性、合约/参数风险与本项目无关，请自行尽调。

## 4. 密钥与资金安全

- 本仓库**不包含**任何私钥、助记词、验证人 keystore、部署凭据或 API Token。
- 链上验证人的公钥是公开信息，可写在创世配置中；对应私钥由验证人离线保管。
- 源码/测试中出现的 `//Alice`、`//Bob` 等为公开的开发测试密钥，仅用于本地开发链与单元测试，**不控制主网**。
- 钱包是纯客户端工具：助记词只保存在你的设备上（网页版存于浏览器本地存储，扩展版存于扩展存储），不会上传到任何服务器。请自行做好备份，丢失助记词即丢失资产。

## 5. 商标与第三方链接

“Basalt”“玄武”“BSLT”为本项目使用的名称。仓库中出现的其他项目名称、商标与链接仅用于说明或引用，归其各自所有者。外部链接内容不受本项目控制。

## 6. English summary

This repository is the official source of **Basalt (玄武) — https://basaltpq.com**, a post-quantum Layer 1 implemented in Rust/Substrate with ML-DSA-87 signatures, Aura + GRANDPA consensus and a fixed supply of 16,800,000 BSLT. It is **not affiliated with `Basalt-Foundation/basalt`**, a separate C#/.NET project. `chain/` is derived from Quantus Network's MIT-licensed Substrate codebase and retains its licence. No private keys, mnemonics or credentials are included. Nothing in this repository is investment advice. The software is provided "as is" without warranty of any kind.
