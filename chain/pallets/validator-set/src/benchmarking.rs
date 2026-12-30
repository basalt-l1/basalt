//! Benchmarking setup for `pallet-validator-set`.
//!
//! 覆盖 2 个 call：`set_validators`（含 `n` 分量：名单长度）与 `cancel_queued`。
//!
//! `set_validators` 要求名单里每个账户都已登记 session keys，而构造
//! `pallet_session::Config::Keys` 只有 runtime 做得到，所以通过
//! [`BenchmarkHelper`](crate::BenchmarkHelper)（runtime 实现）来登记。

use super::*;
use alloc::vec::Vec;
use frame_benchmarking::v2::*;
use frame_system::RawOrigin;

#[benchmarks]
mod benchmarks {
	use super::*;

	/// 造 `n` 个已登记会话密钥的验证人账户。
	fn registered_validators<T: Config>(n: u32) -> Vec<T::AccountId> {
		let mut validators = Vec::with_capacity(n as usize);
		for i in 0..n {
			let who: T::AccountId = account("validator", i, 0);
			T::BenchmarkHelper::register_keys(&who, i as u8);
			validators.push(who);
		}
		validators
	}

	#[benchmark]
	fn set_validators(n: Linear<1, 32>) {
		let validators = registered_validators::<T>(n);

		#[extrinsic_call]
		set_validators(RawOrigin::Root, validators);

		assert!(Queued::<T>::exists(), "新名单必须进入队列");
	}

	#[benchmark]
	fn cancel_queued() {
		let validators = registered_validators::<T>(1);
		let bounded: ValidatorSetOf<T> =
			validators.try_into().expect("1 个验证人不会超过 MaxValidators");
		Queued::<T>::put(&bounded);
		QueuedAt::<T>::put(frame_system::Pallet::<T>::block_number());

		#[extrinsic_call]
		cancel_queued(RawOrigin::Root);

		assert!(!Queued::<T>::exists(), "队列必须被清空");
	}
}
