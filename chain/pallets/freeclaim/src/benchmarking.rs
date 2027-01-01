//! Benchmarking setup for `pallet-freeclaim`.
//!
//! 覆盖全部 6 个 call：`claim` / `claim_promoted` / `grant_promotion` /
//! `claim_to` / `claim_promoted_to` / `grant_claim_credit`。
//!
//! 每个 benchmark 都从空账户开始，池子在本 benchmark 的 externalities 里现充，
//! 所以不依赖创世里池子有多少钱。

use super::*;
use crate::Pallet as FreeClaim;
use frame_benchmarking::v2::*;
use frame_support::traits::{fungible::Mutate, Get};
use frame_system::RawOrigin;
use sp_runtime::traits::Saturating;

#[benchmarks]
mod benchmarks {
	use super::*;

	/// 往池子账户里充一笔足够大的钱，保证一次 payout 不会因 `PoolDepleted` 失败。
	fn fund_pool<T: Config>() {
		let pool = FreeClaim::<T>::pool_account();
		// 用倍增而不是乘法：`BalanceOf<T>` 只保证有 saturating 算术，没有 `Mul<u32>` 约束。
		let mut amount: BalanceOf<T> = T::BaseClaimMax::get();
		for _ in 0..10 {
			amount = amount.saturating_add(amount);
		}
		let _ = T::Currency::mint_into(&pool, amount);
	}

	#[benchmark]
	fn claim() {
		fund_pool::<T>();
		let caller: T::AccountId = whitelisted_caller();
		let now = frame_system::Pallet::<T>::block_number();
		ClaimCredit::<T>::insert(&caller, now);

		#[extrinsic_call]
		claim(RawOrigin::Signed(caller.clone()));

		assert!(LastClaim::<T>::contains_key(&caller), "claim 必须记下冷却起点");
	}

	#[benchmark]
	fn claim_promoted() {
		fund_pool::<T>();
		let caller: T::AccountId = whitelisted_caller();
		let now = frame_system::Pallet::<T>::block_number();
		PromotionCredit::<T>::insert(&caller, now);

		#[extrinsic_call]
		claim_promoted(RawOrigin::Signed(caller.clone()));

		assert!(!PromotionCredit::<T>::contains_key(&caller), "推广额度必须被消费掉");
	}

	#[benchmark]
	fn grant_promotion() {
		let authority = T::PromotionAuthority::get();
		let who: T::AccountId = account("claimant", 0, 0);

		#[extrinsic_call]
		grant_promotion(RawOrigin::Signed(authority), who.clone());

		assert!(PromotionCredit::<T>::contains_key(&who), "授权必须落库");
	}

	#[benchmark]
	fn claim_to() {
		fund_pool::<T>();
		let who: T::AccountId = account("claimant", 0, 0);
		let now = frame_system::Pallet::<T>::block_number();
		ClaimCredit::<T>::insert(&who, now);

		#[extrinsic_call]
		claim_to(RawOrigin::None, who.clone());

		assert!(LastClaim::<T>::contains_key(&who), "claim_to 必须记下冷却起点");
	}

	#[benchmark]
	fn claim_promoted_to() {
		fund_pool::<T>();
		let who: T::AccountId = account("claimant", 0, 0);
		let now = frame_system::Pallet::<T>::block_number();
		PromotionCredit::<T>::insert(&who, now);

		#[extrinsic_call]
		claim_promoted_to(RawOrigin::None, who.clone());

		assert!(!PromotionCredit::<T>::contains_key(&who), "推广额度必须被消费掉");
	}

	#[benchmark]
	fn grant_claim_credit() {
		let authority = T::PromotionAuthority::get();
		let who: T::AccountId = account("claimant", 0, 0);

		#[extrinsic_call]
		grant_claim_credit(RawOrigin::Signed(authority), who.clone());

		assert!(ClaimCredit::<T>::contains_key(&who), "凭证必须落库");
	}
}
