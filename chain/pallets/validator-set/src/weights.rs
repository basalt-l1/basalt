//! `pallet-validator-set` 的权重定义。
//!
//! 权重通过 [`Config::WeightInfo`](crate::Config::WeightInfo) 注入：runtime 用
//! [`SubstrateWeight`]，mock/测试用 `()`。
//!
//! # 当前数值来源（2026-12-16）
//!
//! 这些数字**不是** benchmark 实测值，而是把原先写在 `#[pallet::weight]` 注解里的
//! 估算常量搬过来，先把接口接通。
//!
//! benchmark 本体已可用（`basalt-node benchmark pallet --chain dev --pallet
//! pallet_validator_set --extrinsic '*' --steps 20 --repeat 20` 在 dev 链上跑通，
//! `set_validators` 的 `n` 分量线性回归正常），但那次跑的是 **debug 构建**
//! （debug wasm + debug wasmtime），量出 `set_validators` ≈ 451.7 + 71.34·n µs、
//! `cancel_queued` ≈ 334.8 µs，比 release 下预期高约一个数量级，**不能当权重用**。
//! 要拿真值必须用 `--release` 编带 `runtime-benchmarks` 的 `basalt-node` 再跑同一条
//! 命令，然后把本文件整体替换（不要手改单个数字）。

use core::marker::PhantomData;
use frame_support::{
	traits::Get,
	weights::{constants::RocksDbWeight, Weight},
};

pub trait WeightInfo {
	/// `set_validators` 的成本随名单长度 `n` 线性增长（每个验证人一次 `NextKeys` 读）。
	fn set_validators(n: u32) -> Weight;
	fn cancel_queued() -> Weight;
}

/// runtime 使用的权重实现（读 runtime 自己的 `DbWeight`）。
pub struct SubstrateWeight<T>(PhantomData<T>);

impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
	/// 估算：基础 40 µs + 每人 8 µs；读 1 + n，写 2。
	fn set_validators(n: u32) -> Weight {
		Weight::from_parts(40_000_000u64.saturating_add(8_000_000u64.saturating_mul(n as u64)), 0)
			.saturating_add(T::DbWeight::get().reads(1u64.saturating_add(n as u64)))
			.saturating_add(T::DbWeight::get().writes(2))
	}

	/// 估算：读 1 写 2。
	fn cancel_queued() -> Weight {
		T::DbWeight::get().reads(1).saturating_add(T::DbWeight::get().writes(2))
	}
}

impl WeightInfo for () {
	fn set_validators(n: u32) -> Weight {
		Weight::from_parts(40_000_000u64.saturating_add(8_000_000u64.saturating_mul(n as u64)), 0)
			.saturating_add(RocksDbWeight::get().reads(1u64.saturating_add(n as u64)))
			.saturating_add(RocksDbWeight::get().writes(2))
	}

	fn cancel_queued() -> Weight {
		RocksDbWeight::get().reads(1).saturating_add(RocksDbWeight::get().writes(2))
	}
}
