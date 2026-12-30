//! # Agent Account
//!
//! 给 AI agent 用的受限代理账户。
//!
//! ## 为什么不是 `high-security`
//!
//! 链上已经有一套 `qp_high_security` 机制：高安全账户只能发延迟 1 天的
//! `schedule_transfer`，由 guardian 拦截。它的目标是「私钥被偷也不至于全损」，
//! 靠的是**延迟**。
//!
//! agent 用不了这套：一笔付款等一天，业务已经结束了。agent 要的是**即时执行
//! + 额度约束** —— 被 prompt injection 攻破时，最坏损失是额度内的钱，而不是
//! 让 agent 停下来等人工审核。
//!
//! 两者不冲突，可以叠加：一个账户既可以是 `high-security`（额外一层延迟保护），
//! 也可以用本 pallet 的会话密钥（日常按额度花钱）。
//!
//! ## 模型
//!
//! ```text
//! 主密钥（ML-DSA-87，冷存）
//!   └─ create_session → 会话密钥（独立账户，自己签名、自己付 gas）
//!        ├─ 到期块高
//!        ├─ 单笔上限
//!        ├─ 窗口累计上限（window_blocks 个块滚动）
//!        └─ 收款地址白名单
//!   └─ revoke_session → 立刻失效，不需要 agent 配合
//! ```
//!
//! 会话密钥调 [`Call::execute`]，pallet 逐条校验后以 owner 身份 dispatch 内部
//! call。会话密钥**不能**直接调业务 call —— 它的权限只存在于 `execute` 里。
//!
//! ## 安全取舍
//!
//! - **失败即回滚**：内部 call dispatch 失败时整笔交易回滚，额度一并回滚 ——
//!   这是 Substrate 的原子性语义，不做例外。探测额度的成本是手续费，不是额度。
//! - **只认转账类 call**：`CallInspector::transfer_parts` 返回 `None` 一律拒绝。
//!   这同时挡住了嵌套 `execute` 和 `batch_all` 包装 —— 它们都不是转账，拿不到
//!   `(dest, amount)`。
//! - **gas 由会话密钥自己付**：所以会话密钥被攻破，损失上限是「它自己的 gas +
//!   额度内的转账」，owner 的主账户余额不动。
//! - **v1 只管原生币**：`Balances::transfer_keep_alive`。代币（`Assets`）的金额
//!   精度不同，用同一个 `per_tx_limit` 约束会算错，留到 v2 用按资产分开的额度表。

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub use pallet::*;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
pub mod weights;

use alloc::boxed::Box;
use frame_support::{
	dispatch::{GetDispatchInfo, PostDispatchInfo},
	pallet_prelude::*,
};
use frame_system::pallet_prelude::*;
use sp_runtime::traits::{Dispatchable, Saturating, Zero};

pub use weights::WeightInfo;

/// 从 `RuntimeCall` 里识别「agent 允许的转账意图」。
///
/// 由 runtime 实现，因为只有 runtime 知道 `RuntimeCall` 的具体形状。
///
/// # 契约
///
/// 返回 `Some((收款方, 金额))` 表示「这是一笔允许的转账」。返回 `None` 表示
/// **拒绝**，不是「不检查」。所以实现里除了白名单内的转账 call，其余一律
/// `None` —— 包括 `Utility::batch_all`、`Proxy::proxy`、嵌套的 `execute`。
pub trait CallInspector<AccountId, Balance, RuntimeCall> {
	fn transfer_parts(call: &RuntimeCall) -> Option<(AccountId, Balance)>;
}

/// 仅 benchmark 用：构造一个 `CallInspector` 会放行的真实转账 call。
///
/// 为什么必须由 runtime 提供：`execute` 的权重只有在**真的 dispatch 一次内层
/// 转账**时才能测准（读会话、遍历白名单、写回额度、再跑一遍 balances 的转账
/// 逻辑）。而 pallet 是泛型的，自己不知道该用哪个 call 变体。
///
/// 这个 trait 用 `#[cfg(feature = "runtime-benchmarks")]` 挂载，
/// 生产编译里根本不存在，不占字节、不影响 Wasm 体积。
#[cfg(feature = "runtime-benchmarks")]
pub trait BenchmarkHelper<AccountId, Balance, RuntimeCall> {
	/// 构造「给 `dest` 转 `amount`」的 call。
	fn transfer_call(dest: AccountId, amount: Balance) -> RuntimeCall;
}

pub type BalanceOf<T> =
	<<T as Config>::Currency as frame_support::traits::Currency<
		<T as frame_system::Config>::AccountId,
	>>::Balance;

/// 一个会话密钥的全部约束。
#[derive(Encode, Decode, Clone, PartialEq, Eq, RuntimeDebug, TypeInfo, MaxEncodedLen)]
pub struct Session<AccountId, Balance, BlockNumber, DestList> {
	/// 会话密钥地址。独立账户，自己签名、自己付 gas。
	pub key: AccountId,
	/// 到期块高。`now >= expires_at` 即失效。
	pub expires_at: BlockNumber,
	/// 单笔转账上限。
	pub per_tx_limit: Balance,
	/// 一个窗口内的累计上限。
	pub window_limit: Balance,
	/// 窗口长度（块）。
	pub window_blocks: BlockNumber,
	/// 当前窗口起点。
	pub window_start: BlockNumber,
	/// 本窗口已用额度。
	pub spent_in_window: Balance,
	/// 允许的收款地址。
	pub allowed_dests: DestList,
}

#[frame_support::pallet]
pub mod pallet {
	use super::*;

	#[pallet::config]
	pub trait Config: frame_system::Config {
		type RuntimeEvent: From<Event<Self>> + IsType<<Self as frame_system::Config>::RuntimeEvent>;

		/// 被代理执行的 call 类型（即 runtime 的 `RuntimeCall`）。
		type RuntimeCall: Parameter
			+ Dispatchable<RuntimeOrigin = Self::RuntimeOrigin, PostInfo = PostDispatchInfo>
			+ GetDispatchInfo
			+ From<Call<Self>>;

		/// 余额类型。只用来约束金额，不实际划转 —— 划转发生在内部 call 里。
		type Currency: frame_support::traits::Currency<Self::AccountId>;

		/// 每个 owner 最多几个活跃会话密钥。
		#[pallet::constant]
		type MaxSessionsPerOwner: Get<u32>;

		/// 每个会话最多几个白名单地址。
		#[pallet::constant]
		type MaxAllowedDests: Get<u32>;

		/// 会话最短有效期（块）。
		#[pallet::constant]
		type MinSessionBlocks: Get<BlockNumberFor<Self>>;

		/// 会话最长有效期（块）。
		#[pallet::constant]
		type MaxSessionBlocks: Get<BlockNumberFor<Self>>;

		/// 从 call 里提取转账意图。
		type CallInspector: CallInspector<
			Self::AccountId,
			BalanceOf<Self>,
			<Self as Config>::RuntimeCall,
		>;

		/// 仅 benchmark 用，见 `BenchmarkHelper` 的文档。
		#[cfg(feature = "runtime-benchmarks")]
		type BenchmarkHelper: BenchmarkHelper<
			Self::AccountId,
			BalanceOf<Self>,
			<Self as Config>::RuntimeCall,
		>;

		type WeightInfo: WeightInfo;
	}

	pub type DestListOf<T> = BoundedVec<
		<T as frame_system::Config>::AccountId,
		<T as Config>::MaxAllowedDests,
	>;

	pub type SessionOf<T> = Session<
		<T as frame_system::Config>::AccountId,
		BalanceOf<T>,
		BlockNumberFor<T>,
		DestListOf<T>,
	>;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	/// 会话密钥表：`(owner, session_key) -> Session`。
	#[pallet::storage]
	pub type Sessions<T: Config> = StorageDoubleMap<
		_,
		Blake2_128Concat,
		T::AccountId,
		Blake2_128Concat,
		T::AccountId,
		SessionOf<T>,
		OptionQuery,
	>;

	/// 每个 owner 当前的会话数量，用于卡 `MaxSessionsPerOwner`。
	#[pallet::storage]
	pub type SessionCount<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		/// 新建了一个会话密钥。
		SessionCreated {
			owner: T::AccountId,
			key: T::AccountId,
			expires_at: BlockNumberFor<T>,
		},
		/// 会话密钥被撤销（立即失效）。
		SessionRevoked {
			owner: T::AccountId,
			key: T::AccountId,
		},
		/// 会话密钥的额度或有效期被调整。
		SessionUpdated {
			owner: T::AccountId,
			key: T::AccountId,
		},
		/// 会话密钥成功代理执行了一笔转账。
		Executed {
			owner: T::AccountId,
			key: T::AccountId,
			dest: T::AccountId,
			amount: BalanceOf<T>,
		},
		/// 窗口到期，已用额度归零。
		WindowReset {
			owner: T::AccountId,
			key: T::AccountId,
		},
	}

	#[pallet::error]
	pub enum Error<T> {
		/// 会话数量已达 `MaxSessionsPerOwner`。
		TooManySessions,
		/// 该 `(owner, key)` 已存在，先撤销或换密钥。
		SessionExists,
		/// 没有这个会话。
		NoSuchSession,
		/// 会话已过期。
		SessionExpired,
		/// 有效期短于 `MinSessionBlocks`。
		ExpiryTooSoon,
		/// 有效期超过 `MaxSessionBlocks`。
		ExpiryTooFar,
		/// 这个 call 不是允许的转账类型。
		CallNotAllowed,
		/// 收款方不在白名单里。
		DestNotAllowed,
		/// 超过单笔上限。
		PerTxLimitExceeded,
		/// 超过本窗口累计上限。
		WindowLimitExceeded,
		/// 白名单地址数量超限。
		TooManyDests,
		/// 额度不能为 0，且窗口上限不能小于单笔上限。
		InvalidLimit,
		/// 窗口长度必须大于 0。
		WindowTooShort,
		/// 会话密钥不能等于 owner 自己。
		KeyIsOwner,
		/// 只能调整自己的会话。
		NotOwner,
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		/// 主密钥签发一个会话密钥。
		///
		/// `allowed_dests` 是收款地址白名单。传空表示「任何地址都能收」——
		/// 这时额度是唯一的约束，适合小额高频场景。
		#[pallet::call_index(0)]
		#[pallet::weight(T::WeightInfo::create_session())]
		#[allow(clippy::too_many_arguments)]
		pub fn create_session(
			origin: OriginFor<T>,
			key: T::AccountId,
			expires_at: BlockNumberFor<T>,
			per_tx_limit: BalanceOf<T>,
			window_limit: BalanceOf<T>,
			window_blocks: BlockNumberFor<T>,
			allowed_dests: DestListOf<T>,
		) -> DispatchResult {
			let owner = ensure_signed(origin)?;
			let now = frame_system::Pallet::<T>::block_number();

			ensure!(key != owner, Error::<T>::KeyIsOwner);
			ensure!(
				!Sessions::<T>::contains_key(&owner, &key),
				Error::<T>::SessionExists
			);
			ensure!(
				expires_at >= now.saturating_add(T::MinSessionBlocks::get()),
				Error::<T>::ExpiryTooSoon
			);
			ensure!(
				expires_at <= now.saturating_add(T::MaxSessionBlocks::get()),
				Error::<T>::ExpiryTooFar
			);
			ensure!(!per_tx_limit.is_zero(), Error::<T>::InvalidLimit);
			ensure!(window_limit >= per_tx_limit, Error::<T>::InvalidLimit);
			ensure!(!window_blocks.is_zero(), Error::<T>::WindowTooShort);

			let count = SessionCount::<T>::get(&owner);
			ensure!(
				count < T::MaxSessionsPerOwner::get(),
				Error::<T>::TooManySessions
			);

			Sessions::<T>::insert(
				&owner,
				&key,
				Session {
					key: key.clone(),
					expires_at,
					per_tx_limit,
					window_limit,
					window_blocks,
					window_start: now,
					spent_in_window: Zero::zero(),
					allowed_dests,
				},
			);
			SessionCount::<T>::insert(&owner, count.saturating_add(1));

			Self::deposit_event(Event::SessionCreated {
				owner,
				key,
				expires_at,
			});
			Ok(())
		}

		/// 撤销一个会话密钥。立即失效，不需要 agent 配合。
		#[pallet::call_index(1)]
		#[pallet::weight(T::WeightInfo::revoke_session())]
		pub fn revoke_session(origin: OriginFor<T>, key: T::AccountId) -> DispatchResult {
			let owner = ensure_signed(origin)?;
			ensure!(
				Sessions::<T>::contains_key(&owner, &key),
				Error::<T>::NoSuchSession
			);

			Sessions::<T>::remove(&owner, &key);
			SessionCount::<T>::mutate(&owner, |c| *c = c.saturating_sub(1));

			Self::deposit_event(Event::SessionRevoked { owner, key });
			Ok(())
		}

		/// 调整额度、有效期和白名单，**不重置**本窗口已用额度。
		///
		/// 想立刻清零已用额度，撤销后重建。这样设计是为了防止 agent 说服
		/// owner 频繁 `update` 来绕过窗口上限。
		#[pallet::call_index(2)]
		#[pallet::weight(T::WeightInfo::update_session())]
		pub fn update_session(
			origin: OriginFor<T>,
			key: T::AccountId,
			expires_at: BlockNumberFor<T>,
			per_tx_limit: BalanceOf<T>,
			window_limit: BalanceOf<T>,
			allowed_dests: DestListOf<T>,
		) -> DispatchResult {
			let owner = ensure_signed(origin)?;
			let now = frame_system::Pallet::<T>::block_number();

			let mut session =
				Sessions::<T>::get(&owner, &key).ok_or(Error::<T>::NoSuchSession)?;

			ensure!(
				expires_at >= now.saturating_add(T::MinSessionBlocks::get()),
				Error::<T>::ExpiryTooSoon
			);
			ensure!(
				expires_at <= now.saturating_add(T::MaxSessionBlocks::get()),
				Error::<T>::ExpiryTooFar
			);
			ensure!(!per_tx_limit.is_zero(), Error::<T>::InvalidLimit);
			ensure!(window_limit >= per_tx_limit, Error::<T>::InvalidLimit);

			session.expires_at = expires_at;
			session.per_tx_limit = per_tx_limit;
			session.window_limit = window_limit;
			session.allowed_dests = allowed_dests;
			Sessions::<T>::insert(&owner, &key, &session);

			Self::deposit_event(Event::SessionUpdated { owner, key });
			Ok(())
		}

		/// 会话密钥代理 owner 执行一笔转账。
		///
		/// 逐条校验：会话存在 → 未过期 → 窗口滚动 → 是转账 → 收款方在白名单
		/// → 单笔未超限 → 窗口累计未超限。全部通过后记账并以 owner 身份 dispatch。
		/// 内部 call 失败则整笔交易回滚（额度一并回滚），手续费照付。
		///
		/// # 权重为什么不叠加 `call.get_dispatch_info().call_weight`
		///
		/// 成功路径上的内层 call **必然是**一笔转账 —— `CallInspector::transfer_parts`
		/// 返回 `None` 就直接 `CallNotAllowed` 失败，压根不会 dispatch。而
		/// `WeightInfo::execute()` 是 benchmark 真的 dispatch 一次内层转账测出来的，
		/// 已经把那次转账算进去了。再叠加一次就是重复计费（实测会多收约 20 µs）。
		///
		/// ⚠ 前提：`CallInspector` 只放行「一种、权重可代表最坏情况」的转账 call。
		/// 如果将来扩成多种（比如同时放行 `Assets::transfer_keep_alive`），
		/// **必须重新 benchmark**，否则轻的那种会替重的那种付钱。
		#[pallet::call_index(3)]
		#[pallet::weight(T::WeightInfo::execute())]
		pub fn execute(
			origin: OriginFor<T>,
			owner: T::AccountId,
			call: Box<<T as Config>::RuntimeCall>,
		) -> DispatchResultWithPostInfo {
			let key = ensure_signed(origin)?;
			let now = frame_system::Pallet::<T>::block_number();

			let mut session =
				Sessions::<T>::get(&owner, &key).ok_or(Error::<T>::NoSuchSession)?;
			ensure!(now < session.expires_at, Error::<T>::SessionExpired);

			if now >= session.window_start.saturating_add(session.window_blocks) {
				session.window_start = now;
				session.spent_in_window = Zero::zero();
				Self::deposit_event(Event::WindowReset {
					owner: owner.clone(),
					key: key.clone(),
				});
			}

			let (dest, amount) =
				T::CallInspector::transfer_parts(&call).ok_or(Error::<T>::CallNotAllowed)?;

			if !session.allowed_dests.is_empty() {
				ensure!(
					session.allowed_dests.contains(&dest),
					Error::<T>::DestNotAllowed
				);
			}
			ensure!(amount <= session.per_tx_limit, Error::<T>::PerTxLimitExceeded);

			let new_spent = session.spent_in_window.saturating_add(amount);
			ensure!(
				new_spent <= session.window_limit,
				Error::<T>::WindowLimitExceeded
			);

			session.spent_in_window = new_spent;
			Sessions::<T>::insert(&owner, &key, &session);

			call.dispatch(frame_system::RawOrigin::Signed(owner.clone()).into())?;

			Self::deposit_event(Event::Executed {
				owner,
				key,
				dest,
				amount,
			});
			Ok(().into())
		}
	}
}

impl<T: Config> Pallet<T> {
	/// 查询一个会话当前的剩余额度（窗口内）。返回 `None` 表示会话不存在或已过期。
	pub fn remaining_quota(owner: &T::AccountId, key: &T::AccountId) -> Option<BalanceOf<T>> {
		let session = Sessions::<T>::get(owner, key)?;
		let now = frame_system::Pallet::<T>::block_number();
		if now >= session.expires_at {
			return None;
		}
		// 窗口已滚动，额度是满的
		if now >= session.window_start.saturating_add(session.window_blocks) {
			return Some(session.window_limit);
		}
		Some(session.window_limit.saturating_sub(session.spent_in_window))
	}

	/// 该账户是否在某个 owner 名下持有活跃会话。给其他 pallet 查询用。
	pub fn is_active_session(owner: &T::AccountId, key: &T::AccountId) -> bool {
		Self::remaining_quota(owner, key).is_some()
	}
}
