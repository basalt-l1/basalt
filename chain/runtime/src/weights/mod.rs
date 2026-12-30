//! 本链实测权重（benchmark 生成，不要手改）。
//!
//! 生成命令（在 `chain-src` 根目录）：
//!
//! ```text
//! basalt-node benchmark pallet --chain dev --pallet <crate名> \
//!     --extrinsic '*' --steps 50 --repeat 20 --output runtime/src/weights/
//! ```
//!
//! 这里的文件覆盖 runtime 里对应 pallet 的 `type WeightInfo`，替代上游的
//! `pallet_xxx::weights::SubstrateWeight<Runtime>`。上游权重是 Polkadot 参考硬件
//! 上测出来的，与本机 CPU 有差异；更重要的是几个本地 fork 的 pallet（wormhole、
//! reversible-transfers、mining-rewards、treasury）逻辑改过而权重没跟着改。
//!
//! # 没有包含进来的 pallet
//!
//! 下面这些**继续用上游权重**，不是漏了：
//!
//! - `pallet_referenda` / `pallet_ranked_collective`：benchmark 跑不通。
//!   我们的治理 origin 比上游严 —— 提案/晋升要求现任技术委员会成员
//!   （`SubmitOrigin` / `PromoteOrigin`），而上游 benchmark 用 `whitelisted_caller()`
//!   直接提交，于是返回 `BadOrigin`；另外上游 `do_add_member` 断言
//!   `MemberCount == 1`，而 dev 创世已塞 5 名委员，断言直接 panic。
//!   要跑通得临时放宽 origin 或改创世，那会污染测量环境，不如保持上游值。
//! - `pallet_freeclaim` / `pallet_validator_set`：2026-12-16 已补 `benchmarking.rs`、
//!   把注解改成 `T::WeightInfo::xxx()` 并注册进 `benchmarks.rs`，benchmark 在 dev 链上
//!   能跑通；但当前 `pallets/*/src/weights.rs` 里的数值仍是原注解估算值（不是实测），
//!   因为只跑过 debug 构建的 benchmark（量出来高一个数量级，不能用）。用 `--release`
//!   编带 `runtime-benchmarks` 的节点重跑后，把实测值搬进 `pallets/*/src/weights.rs`。
//! - `pallet_zk_tree`：没有 `benchmarking.rs`，权重仍是注解常量。
//! - `pallet_assets` / `pallet_asset_conversion` / `pallet_session` /
//!   `pallet_grandpa`：用上游 crate，未 fork，上游权重即为准。

pub mod pallet_balances;
pub mod pallet_migrations;
pub mod pallet_mining_rewards;
pub mod pallet_multisig;
pub mod pallet_preimage;
pub mod pallet_reversible_transfers;
pub mod pallet_scheduler;
pub mod pallet_timestamp;
pub mod pallet_treasury;
pub mod pallet_utility;
pub mod pallet_vesting;
pub mod pallet_wormhole;
