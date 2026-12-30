#![cfg_attr(not(feature = "std"), no_std)]

pub use pallet::*;

#[cfg(test)]
mod mock;

#[cfg(test)]
mod tests;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
pub mod weights;
pub use weights::*;

#[frame_support::pallet]
pub mod pallet {
	use super::*;
	use core::marker::PhantomData;
	use frame_support::{
		pallet_prelude::*,
		traits::{
			fungible::{Inspect, Mutate},
			tokens::{Fortitude, Preservation},
			Get, Imbalance, OnUnbalanced,
		},
	};
	use frame_system::pallet_prelude::*;
	use qp_wormhole::TransferProofRecorder;
	use sp_runtime::traits::Saturating;

	pub(crate) type BalanceOf<T> =
		<<T as Config>::Currency as Inspect<<T as frame_system::Config>::AccountId>>::Balance;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	/// Fees and failed-mint retries awaiting distribution by `on_finalize`.
	#[pallet::storage]
	#[pallet::getter(fn collected_fees)]
	pub(super) type CollectedFees<T: Config> = StorageValue<_, BalanceOf<T>, ValueQuery>;

	#[pallet::config]
	pub trait Config: frame_system::Config {
		/// Weight information for extrinsics in this pallet.
		type WeightInfo: WeightInfo;

		/// Currency type for minting rewards
		type Currency: Mutate<Self::AccountId>;

		/// Asset ID type for the proof recorder
		type AssetId: Default;

		/// Proof recorder for storing wormhole transfer proofs
		type ProofRecorder: qp_wormhole::TransferProofRecorder<
			Self::AccountId,
			Self::AssetId,
			BalanceOf<Self>,
		>;

		/// The maximum total supply of tokens
		#[pallet::constant]
		type MaxSupply: Get<BalanceOf<Self>>;

		/// The divisor used to calculate block rewards from remaining supply
		#[pallet::constant]
		type EmissionDivisor: Get<BalanceOf<Self>>;

		/// The base unit for token amounts (e.g., 1e12 for 12 decimals)
		#[pallet::constant]
		type Unit: Get<BalanceOf<Self>>;

		/// Account ID used as the "from" account when creating transfer proofs for minted tokens
		#[pallet::constant]
		type MintingAccount: Get<Self::AccountId>;

		/// 手续费回流的领取池账户。
		///
		/// 收费时 `TransactionFeesCollector` 拿到的是 `NegativeImbalance`，drop 掉就
		/// 已经销毁（发行量减少）。`on_finalize` 按原额铸回这里，净效果是「从付款人
		/// 转给池子」，总量不变。这样手续费不再消失，而是变成空投预算。
		#[pallet::constant]
		type ClaimPool: Get<Self::AccountId>;

		/// 出块津贴的资金来源账户（生态池）。
		#[pallet::constant]
		type EcosystemReserve: Get<Self::AccountId>;

		/// 每块津贴 = 生态池余额 / 该除数。
		///
		/// 用「比例」而不是「定额」，是为了让补贴指数衰减、**永不枯竭**：
		/// 定额会在某一天突然归零（作者收入断崖），比例则永远只剩一半、
		/// 再一半，平滑地把接力棒交给手续费。除数取
		/// `块数(半衰期) / ln2`，例如 3 年半衰期 → 7200*365*3/0.693 ≈ 11_375_000。
		#[pallet::constant]
		type AuthorStipendDivisor: Get<BalanceOf<Self>>;

		/// 当块出块人。
		///
		/// Aura 链由 `pallet_authorship` 提供（见运行时里的 `BlockAuthor`）；
		/// 单元测试与遗留 QPoW 链返回 `None`，此时回退到 digest 提取。
		type BlockAuthor: Get<Option<Self::AccountId>>;
	}

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		/// A miner has been identified for a block
		MinerRewarded {
			/// Miner account
			miner: T::AccountId,
			/// Quantized reward (block reward + fees, aligned to the wormhole quantum)
			reward: BalanceOf<T>,
		},
		/// Transaction fees were collected for later distribution
		FeesCollected {
			/// The amount collected
			amount: BalanceOf<T>,
			/// Total fees waiting for distribution
			total: BalanceOf<T>,
		},
		/// No miner in the digest; the credit stays in `CollectedFees` for the next block.
		PayoutDeferred {
			/// Amount held for the next miner
			amount: BalanceOf<T>,
		},
		/// Miner mint failed; the credit stays in `CollectedFees` for retry.
		MinerMintFailed {
			/// The miner who should have received the reward
			miner: T::AccountId,
			/// The reward amount retained
			reward: BalanceOf<T>,
		},
		/// 本块手续费中超出津贴的部分，已铸回领取池。
		FeesRoutedToPool {
			/// 回流金额
			amount: BalanceOf<T>,
		},
		/// 本块出块人报酬已结算。
		AuthorStipendPaid {
			/// 出块人
			who: T::AccountId,
			/// 本块实发总额（手续费部分 + 生态池补差部分）
			amount: BalanceOf<T>,
		},
	}

	#[pallet::hooks]
	impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
		fn integrity_test() {
			assert!(!T::EmissionDivisor::get().is_zero(), "EmissionDivisor must be non-zero");
			assert!(!T::MaxSupply::get().is_zero(), "MaxSupply must be non-zero");
			assert!(
				Self::leaf_quantum() > BalanceOf::<T>::zero(),
				"ZK-tree amount scale factor must fit in Balance and be non-zero"
			);
		}

		fn on_initialize(_block_number: BlockNumberFor<T>) -> Weight {
			// Return weight consumed for on finalize hook
			<T as crate::pallet::Config>::WeightInfo::on_finalize_rewarded_miner()
		}

		fn on_finalize(_block_number: BlockNumberFor<T>) {
			let tx_fees = <CollectedFees<T>>::take();

			// ── 1) 本块的目标津贴：生态池余额的一个固定比例 ──────────────
			// 比例发放 → 指数衰减，永不归零；池子越空发得越少，但不会断崖。
			let reserve = T::EcosystemReserve::get();
			let divisor = T::AuthorStipendDivisor::get();
			let target = if divisor.is_zero() {
				BalanceOf::<T>::zero()
			} else {
				T::Currency::reducible_balance(
					&reserve,
					Preservation::Expendable,
					Fortitude::Polite,
				) / divisor
			};

			// ── 2) 定位当块出块人 ──────────────────────────────────────────
			let Some(author) = T::BlockAuthor::get().or_else(Self::extract_miner_from_digest)
			else {
				// 没有作者：手续费全部进领取池，津贴不发。
				Self::route_fees_to_pool(tx_fees);
				return;
			};

			// ── 3) 结算：手续费先付，不够由生态池补差，超出部分进池 ────────
			//
			//   作者实得 = target（手续费贡献 from_fees + 生态池补差 shortfall）
			//   领取池   = max(0, fees - target)
			//
			// 这样用量涨上来以后，手续费会逐步替生态池买单，池子自然少掏钱；
			// 池子衰减到很小的时候，作者收入主要由手续费支撑——接力是无缝的。
			let from_fees = tx_fees.min(target);
			let surplus = tx_fees.saturating_sub(from_fees);
			let shortfall = target.saturating_sub(from_fees);

			// 手续费那部分：收费时已被销毁，这里按原额铸给作者，总量守恒。
			if !from_fees.is_zero() {
				if T::Currency::mint_into(&author, from_fees).is_err() {
					// 铸不出去就退回手续费池，下一块重试；也不再发补差，
					// 避免「作者没拿到、生态池却已经付了」的半截状态。
					log::warn!(
						target: "mining-rewards",
						"手续费转付作者失败，退回 CollectedFees 重试"
					);
					Self::retain_unminted(from_fees);
					Self::route_fees_to_pool(surplus);
					return;
				}
			}

			// 生态池补差：真金白银的转账，池子不够就发多少算多少。
			if !shortfall.is_zero() {
				let available = T::Currency::reducible_balance(
					&reserve,
					Preservation::Expendable,
					Fortitude::Polite,
				);
				let amount = shortfall.min(available);
				if amount.is_zero() {
					log::warn!(
						target: "mining-rewards",
						"生态池余额不足以补差，本块津贴打折发放"
					);
				} else if let Err(e) =
					T::Currency::transfer(&reserve, &author, amount, Preservation::Expendable)
				{
					log::warn!(target: "mining-rewards", "津贴补差转账失败：{:?}", e);
				}
			}

			let paid = from_fees.saturating_add(shortfall);
			if !paid.is_zero() {
				Self::deposit_event(Event::AuthorStipendPaid { who: author.clone(), amount: paid });
			}

			// 超出津贴的手续费回流领取池。
			Self::route_fees_to_pool(surplus);

			// ── 4) 区块奖励（`EmissionDivisor = u128::MAX` 时恒为 0）────────
			let max_supply = T::MaxSupply::get();
			let current_supply = T::Currency::total_issuance();
			let remaining_supply = max_supply.saturating_sub(current_supply);

			if remaining_supply.is_zero() {
				log::warn!(
					"💰 Emission completed: current supply has reached the configured maximum, \
					 no further block rewards will be minted."
				);
			}

			let total_reward = remaining_supply
				.checked_div(&T::EmissionDivisor::get())
				.unwrap_or_else(BalanceOf::<T>::zero);

			if total_reward.is_zero() {
				return;
			}

			// 只发整量子，余数不另存：剩余发行量因此保持不变，下一块会重新算出
			// 略大一点的奖励，余数自然被带上，不会丢。
			let (quantized, _dust) = Self::quantize(total_reward);
			Self::mint_reward(&author, quantized);
		}
	}

	impl<T: Config> Pallet<T> {
		/// Extract miner wormhole address by hashing the preimage from pre-runtime digest
		fn extract_miner_from_digest() -> Option<T::AccountId> {
			let digest = <frame_system::Pallet<T>>::digest();
			qp_wormhole::extract_author_from_digest(digest.logs.iter())
		}

		pub fn collect_transaction_fees(fees: BalanceOf<T>) {
			<CollectedFees<T>>::mutate(|total_fees| {
				*total_fees = total_fees.saturating_add(fees);
			});
			Self::deposit_event(Event::FeesCollected {
				amount: fees,
				total: <CollectedFees<T>>::get(),
			});
		}

		/// The amount quantum the ZK leaf actually commits: `hash_leaf` stores
		/// `amount / AMOUNT_SCALE_DOWN_FACTOR`. Miner credits must be multiples of this
		/// or the remainder is unexitable.
		fn leaf_quantum() -> BalanceOf<T> {
			pallet_zk_tree::tree::AMOUNT_SCALE_DOWN_FACTOR
				.try_into()
				.unwrap_or_else(|_| BalanceOf::<T>::zero())
		}

		/// Round down to a multiple of the leaf quantum. Returns `(aligned, remainder)`.
		fn quantize(amount: BalanceOf<T>) -> (BalanceOf<T>, BalanceOf<T>) {
			let remainder = amount % Self::leaf_quantum();
			(amount.saturating_sub(remainder), remainder)
		}

		fn mint_reward(miner: &T::AccountId, reward: BalanceOf<T>) {
			if reward.is_zero() {
				return;
			}

			debug_assert!(
				(reward % Self::leaf_quantum()).is_zero(),
				"miner credits must be leaf-quantum aligned"
			);

			match T::Currency::mint_into(miner, reward) {
				Ok(_) => {
					T::ProofRecorder::record_transfer_proof(
						None, // Native token
						T::MintingAccount::get(),
						miner.clone(),
						reward,
					);
					Self::deposit_event(Event::MinerRewarded { miner: miner.clone(), reward });
				},
				Err(e) => {
					// 不把失败的奖励塞回 `CollectedFees`：那个池子现在只装手续费，
					// 混进去会被当成手续费转给领取池。区块奖励本来就是按
					// `剩余发行量 / EmissionDivisor` 现算的，这一块没铸出去，
					// 剩余量自然变大，下一块会补上。
					log::warn!(
						target: "mining-rewards",
						"区块奖励铸给 {:?} 失败：{:?}，留给后续区块重新计算",
						miner, e
					);
					Self::deposit_event(Event::MinerMintFailed { miner: miner.clone(), reward });
				},
			}
		}

		/// 把铸不出去的手续费记回 `CollectedFees`，下一块重试。
		fn retain_unminted(reward: BalanceOf<T>) {
			<CollectedFees<T>>::mutate(|pending| {
				*pending = pending.saturating_add(reward);
			});
		}

		/// 手续费回流领取池。收费时已销毁，这里按原额铸回，总量守恒。
		fn route_fees_to_pool(amount: BalanceOf<T>) {
			if amount.is_zero() {
				return;
			}
			let pool = T::ClaimPool::get();
			match T::Currency::mint_into(&pool, amount) {
				Ok(_) => Self::deposit_event(Event::FeesRoutedToPool { amount }),
				Err(e) => {
					log::warn!(
						target: "mining-rewards",
						"手续费回流领取池失败（{:?}），暂存到下块重试", e
					);
					Self::retain_unminted(amount);
				},
			}
		}
	}

	pub struct TransactionFeesCollector<T>(PhantomData<T>);

	impl<T, I> OnUnbalanced<I> for TransactionFeesCollector<T>
	where
		T: Config,
		I: Imbalance<BalanceOf<T>>,
	{
		fn on_nonzero_unbalanced(amount: I) {
			Pallet::<T>::collect_transaction_fees(amount.peek());
		}
	}
}
