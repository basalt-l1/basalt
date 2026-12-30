# Basalt chain（Rust / Substrate）

Basalt（玄武）主网节点与运行时源码。基于 [Quantus Network](https://github.com/Quantus-Network/chain) 的 MIT 许可 Substrate 代码库改造。

- 运行时：`runtime/`（`basalt-runtime`，specVersion 154）
- 节点：`node/`（二进制 `basalt-node`）
- 自研 pallet：`pallets/freeclaim`、`pallets/validator-set`、`pallets/agent-account`、`pallets/reversible-transfers` 等
- 主网验证人**公钥**与创世配置：`runtime/src/genesis_config_presets/mod.rs`
- 主网 raw spec：`../chain-spec/basalt-mainnet-spec.json.gz`

构建（Rust 1.93.0，工具链见 `rust-toolchain`）：

```sh
cargo build --release -p basalt-node
# 产物：target/release/basalt-node
```

完整说明、主网参数与验证方式见仓库根目录 [README.md](../README.md)；名称与许可声明见 [DISCLAIMER.md](../DISCLAIMER.md)。

> 本目录**不包含**任何私钥、助记词或 keystore。`//Alice` 等为公开开发密钥，仅用于开发链与测试。
