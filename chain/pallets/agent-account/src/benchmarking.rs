//! Benchmarking setup for pallet-agent-account
//!
//! 覆盖全部 4 个 call。
//!
//! `execute` 需要真的 dispatch 一次内层转账才测得准，而 pallet 是泛型的、
//! 不知道 `RuntimeCall` 的具体形状，所以通过 `BenchmarkHelper`（runtime 实现，
//! 仅 `runtime-benchmarks` feature 下存在）拿到一笔真实转账 call。

use super::*;
use crate::Pallet as AgentAccount;
use frame_benchmarking::v2::*;
use frame_support::traits::Currency;
use frame_system::RawOrigin;

#[benchmarks]
mod benchmarks {
	use super::*;

	/// 把白名单填满，测最坏情况的编码长度。
	fn full_dests<T: Config>() -> DestListOf<T> {
		let mut list: DestListOf<T> = Default::default();
		for i in 0..T::MaxAllowedDests::get() {
			if list.try_push(account("dest", i, 0)).is_err() {
				break;
			}
		}
		list
	}

	/// 一组合法的参数。`expires_at` 取上限，覆盖最长的 `Session` 编码。
	fn params<T: Config>() -> (BlockNumberFor<T>, BalanceOf<T>, BalanceOf<T>, BlockNumberFor<T>) {
		let now = frame_system::Pallet::<T>::block_number();
		(
			now + T::MaxSessionBlocks::get(),
			1_000u32.into(),
			10_000u32.into(),
			100u32.into(),
		)
	}

	#[benchmark]
	fn create_session() {
		let owner: T::AccountId = whitelisted_caller();
		let key: T::AccountId = account("agent", 0, 0);
		let (expires_at, per_tx, window, blocks) = params::<T>();
		let list = full_dests::<T>();

		#[extrinsic_call]
		create_session(RawOrigin::Signed(owner), key, expires_at, per_tx, window, blocks, list);
	}

	#[benchmark]
	fn revoke_session() {
		let owner: T::AccountId = whitelisted_caller();
		let key: T::AccountId = account("agent", 0, 0);
		let (expires_at, per_tx, window, blocks) = params::<T>();
		let list = full_dests::<T>();

		AgentAccount::<T>::create_session(
			RawOrigin::Signed(owner.clone()).into(),
			key.clone(),
			expires_at,
			per_tx,
			window,
			blocks,
			list,
		)
		.expect("会话创建成功");

		#[extrinsic_call]
		revoke_session(RawOrigin::Signed(owner), key);
	}

	#[benchmark]
	fn update_session() {
		let owner: T::AccountId = whitelisted_caller();
		let key: T::AccountId = account("agent", 0, 0);
		let (expires_at, per_tx, window, blocks) = params::<T>();
		let list = full_dests::<T>();

		AgentAccount::<T>::create_session(
			RawOrigin::Signed(owner.clone()).into(),
			key.clone(),
			expires_at,
			per_tx,
			window,
			blocks,
			list.clone(),
		)
		.expect("会话创建成功");

		#[extrinsic_call]
		update_session(RawOrigin::Signed(owner), key, expires_at, per_tx, window, list);
	}

	/// 测「会话密钥代理一笔转账」的完整开销。
	///
	/// 必须真的 dispatch 一次内层转账才算准：读会话、遍历白名单、写回额度，
	/// 再加上 balances 自己的转账逻辑。所以 `execute` 的权重**不叠加**
	/// `call.get_dispatch_info().call_weight`（详见 `execute` 的文档注释）。
	///
	/// 内层转账金额取 `per_tx`，正好等于单笔上限 —— 即最坏情况下仍能通过的边界值。
	///
	/// 注意金额不能随手写个小数：`transfer_keep_alive` 给新账户转账必须 ≥ ED，
	/// 而 benchmark 环境的 `whitelisted_caller` 余额也未必够。所以这里按 ED 的倍数
	/// 定额度，并显式给 owner 充值。
	#[benchmark]
	fn execute() {
		let owner: T::AccountId = whitelisted_caller();
		let key: T::AccountId = account("agent", 0, 0);
		let dest: T::AccountId = account("dest", 0, 0);
		let (expires_at, _, _, blocks) = params::<T>();

		let per_tx: BalanceOf<T> = T::Currency::minimum_balance().saturating_mul(10u32.into());
		let window: BalanceOf<T> = per_tx.saturating_mul(10u32.into());
		// 给 owner 足够余额：单笔额度 ×1000，覆盖转账 + 手续费绰绰有余。
		let _ = T::Currency::make_free_balance_be(&owner, per_tx.saturating_mul(1000u32.into()));

		let list = full_dests::<T>();

		AgentAccount::<T>::create_session(
			RawOrigin::Signed(owner.clone()).into(),
			key.clone(),
			expires_at,
			per_tx,
			window,
			blocks,
			list,
		)
		.expect("会话创建成功");

		let call = T::BenchmarkHelper::transfer_call(dest, per_tx);

		#[extrinsic_call]
		execute(RawOrigin::Signed(key), owner, Box::new(call));
	}
}
