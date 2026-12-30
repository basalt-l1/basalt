//! 权重定义。
//!
//! 四个 call 全部是 **benchmark 实测值**，由
//! `benchmark pallet --chain <spec> --pallet pallet_agent_account --extrinsic '*'`
//! 生成（2026-12-14，spec 154，steps 20 / repeat 20）。**不要手改数字**，重新跑 benchmark。
//!
//! 测量条件很重要：必须在**机器空闲**时跑。之前一轮在编译 wasm 的同时测，
//! 拿到 49/54/47 µs，比空闲时高出 2.5 倍以上 —— 那是 CPU 争抢的结果，不是真实开销。
//!
//! `execute` 的 benchmark 里包含了一次真实的 `transfer_keep_alive` dispatch，
//! 所以这个数字**已经覆盖内层 call 的开销**，`#[pallet::weight]` 不能再叠加
//! `call.get_dispatch_info().call_weight`，否则等于双重计费。

use core::marker::PhantomData;
use frame_support::{
	traits::Get,
	weights::{constants::RocksDbWeight, Weight},
};

pub trait WeightInfo {
	fn create_session() -> Weight;
	fn revoke_session() -> Weight;
	fn update_session() -> Weight;
	fn execute() -> Weight;
}

/// 本 pallet 的默认权重实现。
pub struct SubstrateWeight<T>(PhantomData<T>);

impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
	/// 实测：19.3 µs，proof 4678 B，读 2 写 2。
	fn create_session() -> Weight {
		Weight::from_parts(19_300_000, 4678)
			.saturating_add(T::DbWeight::get().reads(2))
			.saturating_add(T::DbWeight::get().writes(2))
	}

	/// 实测：18.5 µs，proof 4678 B，读 2 写 2。
	fn revoke_session() -> Weight {
		Weight::from_parts(18_500_000, 4678)
			.saturating_add(T::DbWeight::get().reads(2))
			.saturating_add(T::DbWeight::get().writes(2))
	}

	/// 实测：19.5 µs，proof 4678 B，读 1 写 1。
	fn update_session() -> Weight {
		Weight::from_parts(19_500_000, 4678)
			.saturating_add(T::DbWeight::get().reads(1))
			.saturating_add(T::DbWeight::get().writes(1))
	}

	/// 实测：63.6 µs，proof 4678 B，读 2 写 2。
	///
	/// 含一次真实转账 dispatch（会话 + 双方余额），所以不要再叠加内层 call 权重。
	fn execute() -> Weight {
		Weight::from_parts(63_600_000, 4678)
			.saturating_add(T::DbWeight::get().reads(2))
			.saturating_add(T::DbWeight::get().writes(2))
	}
}

impl WeightInfo for () {
	fn create_session() -> Weight {
		Weight::from_parts(19_300_000, 4678)
			.saturating_add(RocksDbWeight::get().reads(2))
			.saturating_add(RocksDbWeight::get().writes(2))
	}

	fn revoke_session() -> Weight {
		Weight::from_parts(18_500_000, 4678)
			.saturating_add(RocksDbWeight::get().reads(2))
			.saturating_add(RocksDbWeight::get().writes(2))
	}

	fn update_session() -> Weight {
		Weight::from_parts(19_500_000, 4678)
			.saturating_add(RocksDbWeight::get().reads(1))
			.saturating_add(RocksDbWeight::get().writes(1))
	}

	fn execute() -> Weight {
		Weight::from_parts(63_600_000, 4678)
			.saturating_add(RocksDbWeight::get().reads(2))
			.saturating_add(RocksDbWeight::get().writes(2))
	}
}
