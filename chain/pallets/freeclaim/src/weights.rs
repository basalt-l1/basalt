//! `pallet-freeclaim` 的权重定义。
//!
//! 所有 call 的权重都通过 [`Config::WeightInfo`](crate::Config::WeightInfo) 注入：
//! runtime 用 [`SubstrateWeight`]，mock/测试用 `()`。
//!
//! # 当前数值来源（2026-12-16）
//!
//! 这些数字**不是** benchmark 实测值，而是把原先写在 `#[pallet::weight]` 注解里的
//! 估算常量原样搬过来，先把接口（`WeightInfo` trait）接通。
//!
//! benchmark 本体已可用（`basalt-node benchmark pallet --chain dev --pallet
//! pallet_freeclaim --extrinsic '*'` 在 dev 链上 5 个 call 全部跑通），但那次跑的是
//! **debug 构建**（debug wasm + debug wasmtime），量出来的 `claim` 约 1958 µs，
//! 比 release 下同类转账（agent-account `execute` 63.6 µs）高一个数量级，**不能当
//! 权重用**。要拿到可用的真值，必须用 `--release` 编带 `runtime-benchmarks` 的
//! `basalt-node` 再跑同一条命令，然后把本文件整体替换（不要手改单个数字）。

use core::marker::PhantomData;
use frame_support::{
	traits::Get,
	weights::{constants::RocksDbWeight, Weight},
};

pub trait WeightInfo {
	fn claim() -> Weight;
	fn claim_promoted() -> Weight;
	fn grant_promotion() -> Weight;
	fn claim_to() -> Weight;
	fn claim_promoted_to() -> Weight;
	fn grant_claim_credit() -> Weight;
}

/// runtime 使用的权重实现（读 runtime 自己的 `DbWeight`）。
pub struct SubstrateWeight<T>(PhantomData<T>);

impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
	/// 估算：45 µs，读 8 写 6。
	fn claim() -> Weight {
		Weight::from_parts(45_000_000, 5_000)
			.saturating_add(T::DbWeight::get().reads_writes(8, 6))
	}

	/// 估算：50 µs，读 9 写 7。
	fn claim_promoted() -> Weight {
		Weight::from_parts(50_000_000, 5_000)
			.saturating_add(T::DbWeight::get().reads_writes(9, 7))
	}

	/// 估算：20 µs，读 1 写 1。
	fn grant_promotion() -> Weight {
		Weight::from_parts(20_000_000, 2_000)
			.saturating_add(T::DbWeight::get().reads_writes(1, 1))
	}

	/// 估算：45 µs，读 8 写 6（与 `claim` 同一段 `settle`）。
	fn claim_to() -> Weight {
		Weight::from_parts(45_000_000, 5_000)
			.saturating_add(T::DbWeight::get().reads_writes(8, 6))
	}

	/// 估算：50 µs，读 9 写 7（与 `claim_promoted` 同一段 `settle`）。
	fn claim_promoted_to() -> Weight {
		Weight::from_parts(50_000_000, 5_000)
			.saturating_add(T::DbWeight::get().reads_writes(9, 7))
	}

	/// 估算：20 µs，读 1 写 1（与 `grant_promotion` 同构）。
	fn grant_claim_credit() -> Weight {
		Weight::from_parts(20_000_000, 2_000)
			.saturating_add(T::DbWeight::get().reads_writes(1, 1))
	}
}

impl WeightInfo for () {
	fn claim() -> Weight {
		Weight::from_parts(45_000_000, 5_000)
			.saturating_add(RocksDbWeight::get().reads_writes(8, 6))
	}

	fn claim_promoted() -> Weight {
		Weight::from_parts(50_000_000, 5_000)
			.saturating_add(RocksDbWeight::get().reads_writes(9, 7))
	}

	fn grant_promotion() -> Weight {
		Weight::from_parts(20_000_000, 2_000)
			.saturating_add(RocksDbWeight::get().reads_writes(1, 1))
	}

	fn claim_to() -> Weight {
		Weight::from_parts(45_000_000, 5_000)
			.saturating_add(RocksDbWeight::get().reads_writes(8, 6))
	}

	fn claim_promoted_to() -> Weight {
		Weight::from_parts(50_000_000, 5_000)
			.saturating_add(RocksDbWeight::get().reads_writes(9, 7))
	}

	fn grant_claim_credit() -> Weight {
		Weight::from_parts(20_000_000, 2_000)
			.saturating_add(RocksDbWeight::get().reads_writes(1, 1))
	}
}
