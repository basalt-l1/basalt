#![cfg_attr(not(feature = "std"), no_std)]

//! # Basalt free-claim pallet
//!
//! Two-tier, no-proof emission from a genesis-funded pool.
//!
//! Basalt does not sell tokens and does not run a validator-only mint. A fixed
//! pool sits in a pallet-owned account from genesis and is drained by anyone who
//! asks. There is no privileged caller for the base tier, no allowlist and no
//! proof of work.
//!
//! ## The two tiers
//!
//! | Tier | Call | Payout | Gate |
//! |------|------|--------|------|
//! | Base | `claim` | random in `[BaseClaimMin, BaseClaimMax]` | none |
//! | Promoted | `claim_promoted` | random in `[PromotedClaimMin, PromotedClaimMax]` | a one-shot credit |
//!
//! Both tiers share one cooldown, so an account receives at most one payout per
//! cooldown period no matter which call it uses.
//!
//! ## Where the promotion credit comes from
//!
//! The chain cannot read X/Twitter. Verifying that a tweet exists and belongs to
//! the claimer requires an off-chain oracle, so this pallet does the only thing
//! it honestly can: it lets a configured `PromotionAuthority` account mint a
//! single-use, expiring credit for a specific address.
//!
//! ```text
//! user tweets  ->  verifier service checks the tweet
//!              ->  verifier calls grant_promotion(who)   (authority origin)
//!              ->  user calls claim_promoted()           (their own origin)
//! ```
//!
//! The trust boundary is explicit: **the authority decides who gets a promoted
//! claim.** Nothing in this pallet proves a tweet happened. If the authority key
//! is compromised the attacker can hand out credits, but they still cannot
//! exceed `MaxClaimsPerBlock`, so the damage stays rate-limited.
//!
//! ## Randomness, and what it is worth
//!
//! The payout roll is `blake2_256(domain ‖ parent_hash ‖ account ‖ TotalClaims)`.
//! The parent hash is not known until the block is sealed, so a claimer cannot
//! pick the number at signing time — but they *can* compute it one block ahead
//! and skip a bad roll. That costs them a full cooldown, so the expected gain is
//! small. This is stated rather than hidden: it is not a VRF.
//!
//! ## Free-claim credential (anti-Sybil)
//!
//! Because an HD mnemonic can derive unlimited accounts and `claim_to` is
//! unsigned and feeless, per-account cooldown/cap alone cannot stop one actor
//! from farming the pool. Every claim therefore requires a one-shot,
//! expiring **credential** granted by `PromotionAuthority`
//! ([`Call::grant_claim_credit`]), which the off-chain verifier issues only
//! after binding a device to a single main account. The credential is
//! consumed on payout, so one issuance cannot fund multiple claims.
//!
//! A live `PromotionCredit` also satisfies this gate, so tweet-verified users
//! need only one credit. The authority can hand out credits, but cannot bypass
//! `Cooldown`, `LifetimeCap`, `MaxClaimsPerBlock` or the finite pool.
//!
//! ## What the no-proof design costs
//!
//! Without a proof or an identity, **Sybil resistance is impossible**. One
//! script can create a thousand accounts. The layers below do not prevent that;
//! they bound the damage:
//!
//! 1. `Cooldown` blocks between two payouts from the same account.
//! 2. `LifetimeCap` on what one account may ever receive.
//! 3. `MaxClaimsPerBlock` caps how many claims the whole chain processes per
//!    block. This is the only defence that does not depend on the attacker's
//!    account count: it turns a drain into a rate-limited trickle no matter how
//!    many keys are pointed at the pool.
//!
//! The pool is finite and every payout is a plain transfer out of it, so the 21M
//! supply ceiling is enforced by arithmetic, not by governance.

extern crate alloc;

pub use pallet::*;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
pub mod weights;
pub use weights::WeightInfo;

#[frame_support::pallet]
pub mod pallet {
	use alloc::vec::Vec;
	use crate::weights::WeightInfo;
	use frame_support::{
		pallet_prelude::*,
		traits::{
			fungible::{Inspect, Mutate},
			tokens::Preservation,
			Get,
		},
		PalletId,
	};
	use frame_system::pallet_prelude::*;
	use sp_runtime::traits::{
		AccountIdConversion, Saturating, UniqueSaturatedFrom, UniqueSaturatedInto, Zero,
	};
	use sp_runtime::transaction_validity::{
		InvalidTransaction, TransactionSource, TransactionValidity, ValidTransaction,
	};

	pub(crate) type BalanceOf<T> =
		<<T as Config>::Currency as Inspect<<T as frame_system::Config>::AccountId>>::Balance;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	#[pallet::config]
	pub trait Config: frame_system::Config {
		/// Balance operations. The pallet only ever moves value out of its own
		/// pool account, so it needs no minting rights after genesis.
		type Currency: Mutate<Self::AccountId>;

		/// The account that holds the unclaimed emission pool.
		#[pallet::constant]
		type PoolPalletId: Get<PalletId>;

		/// Minimum number of blocks between two payouts for the same account.
		/// Shared by both tiers.
		#[pallet::constant]
		type Cooldown: Get<BlockNumberFor<Self>>;

		/// Inclusive lower bound of a base-tier payout.
		#[pallet::constant]
		type BaseClaimMin: Get<BalanceOf<Self>>;

		/// Inclusive upper bound of a base-tier payout.
		#[pallet::constant]
		type BaseClaimMax: Get<BalanceOf<Self>>;

		/// Inclusive lower bound of a promoted-tier payout.
		#[pallet::constant]
		type PromotedClaimMin: Get<BalanceOf<Self>>;

		/// Inclusive upper bound of a promoted-tier payout.
		#[pallet::constant]
		type PromotedClaimMax: Get<BalanceOf<Self>>;

		/// Maximum total an account may ever receive, across both tiers.
		#[pallet::constant]
		type LifetimeCap: Get<BalanceOf<Self>>;

		/// Global limit on successful claims per block. This is the only
		/// account-count-independent bound on how fast the pool can be drained.
		#[pallet::constant]
		type MaxClaimsPerBlock: Get<u32>;

		/// Account allowed to call `grant_promotion`. This is the off-chain
		/// verifier's key, not a governance role.
		#[pallet::constant]
		type PromotionAuthority: Get<Self::AccountId>;

		/// How long a granted promotion credit stays usable. A credit is
		/// consumed on use and expires on its own otherwise.
		#[pallet::constant]
		type PromotionCreditTtl: Get<BlockNumberFor<Self>>;

		/// Weights for this pallet's calls.
		type WeightInfo: WeightInfo;
	}

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		/// A base-tier claim was paid out of the pool.
		Claimed {
			who: T::AccountId,
			amount: BalanceOf<T>,
			/// Pool balance remaining after the payout.
			pool_remaining: BalanceOf<T>,
		},
		/// A promoted-tier claim was paid out of the pool.
		PromotedClaimed {
			who: T::AccountId,
			amount: BalanceOf<T>,
			/// Pool balance remaining after the payout.
			pool_remaining: BalanceOf<T>,
		},
		/// The authority granted one promoted claim to an account.
		PromotionGranted { who: T::AccountId, expires_at: BlockNumberFor<T> },
		/// The authority granted one free-claim credential to an account.
		ClaimCreditGranted { who: T::AccountId, expires_at: BlockNumberFor<T> },
		/// The pool can no longer fund a full claim.
		PoolExhausted { remaining: BalanceOf<T> },
	}

	#[pallet::error]
	pub enum Error<T> {
		/// This account claimed too recently.
		CooldownActive,
		/// This account has already received its lifetime allowance.
		LifetimeCapReached,
		/// The pool cannot fund even one more claim.
		PoolDepleted,
		/// The per-block global claim limit is used up; retry next block.
		BlockLimitReached,
		/// `claim_promoted` was called without a live credit.
		NoPromotionCredit,
		/// The stored credit is older than `PromotionCreditTtl`.
		PromotionCreditExpired,
		/// No live free-claim credential (or promotion credit) for this account.
		ClaimCreditRequired,
		/// A runtime constant is unusable (zero amount, inverted range, ...).
		Misconfigured,
	}

	/// Total paid out of the pool since genesis.
	#[pallet::storage]
	pub type TotalClaimed<T: Config> = StorageValue<_, BalanceOf<T>, ValueQuery>;

	/// Number of successful claims since genesis.
	#[pallet::storage]
	pub type TotalClaims<T: Config> = StorageValue<_, u64, ValueQuery>;

	/// Block of the last successful payout, per account. Shared by both tiers.
	#[pallet::storage]
	pub type LastClaim<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, BlockNumberFor<T>, OptionQuery>;

	/// Lifetime payout per account, across both tiers.
	#[pallet::storage]
	pub type ClaimedBy<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, BalanceOf<T>, ValueQuery>;

	/// Claims already processed in the current block. Reset every block by
	/// `on_initialize`, so it never grows.
	#[pallet::storage]
	pub type ClaimsThisBlock<T: Config> = StorageValue<_, u32, ValueQuery>;

	/// Block at which a promoted-claim credit was granted. The presence of this
	/// entry is the credit; there is at most one per account.
	#[pallet::storage]
	pub type PromotionCredit<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, BlockNumberFor<T>, OptionQuery>;

	/// Block at which a one-shot free-claim credential was granted by the
	/// PromotionAuthority (after device/main-account binding off-chain).
	/// Presence of a non-expired entry is required for every claim.
	#[pallet::storage]
	pub type ClaimCredit<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, BlockNumberFor<T>, OptionQuery>;

	#[pallet::hooks]
	impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
		fn integrity_test() {
			assert!(!T::Cooldown::get().is_zero(), "Cooldown must be non-zero");
			assert!(T::MaxClaimsPerBlock::get() > 0, "MaxClaimsPerBlock must be non-zero");
			assert!(!T::LifetimeCap::get().is_zero(), "LifetimeCap must be non-zero");
			assert!(
				T::BaseClaimMin::get() > Zero::zero(),
				"BaseClaimMin must be non-zero"
			);
			assert!(
				T::BaseClaimMax::get() >= T::BaseClaimMin::get(),
				"BaseClaimMax must be at least BaseClaimMin"
			);
			assert!(
				T::PromotedClaimMax::get() >= T::PromotedClaimMin::get(),
				"PromotedClaimMax must be at least PromotedClaimMin"
			);
			assert!(
				T::LifetimeCap::get() >= T::PromotedClaimMax::get(),
				"LifetimeCap below PromotedClaimMax would make some claims impossible"
			);
			assert!(
				!T::PromotionCreditTtl::get().is_zero(),
				"PromotionCreditTtl must be non-zero"
			);
		}

		fn on_initialize(_now: BlockNumberFor<T>) -> Weight {
			// The counter is per block; killing it is cheaper than reading and
			// writing zero, and it cannot be missed if a block is skipped.
			ClaimsThisBlock::<T>::kill();
			T::DbWeight::get().writes(1)
		}
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		/// Base tier: claim one random slice from the free pool.
		///
		/// No proof, no nonce, no argument. The only gates are the per-account
		/// cooldown and lifetime cap, plus the chain-wide per-block limit.
		///
		/// Returns `Pays::No`: a brand-new account has no balance, so charging a
		/// fee here would make the free claim impossible for exactly the people
		/// it exists for. The runtime's fee adapter waives the withdrawal on the
		/// matching calls; `Pays::No` makes the post-dispatch fee zero as well.
		#[pallet::call_index(0)]
		#[pallet::weight(T::WeightInfo::claim())]
		pub fn claim(origin: OriginFor<T>) -> DispatchResultWithPostInfo {
			let who = ensure_signed(origin)?;
			let amount = Self::settle(&who, Tier::Base)?;
			Self::deposit_event(Event::Claimed {
				who,
				amount,
				pool_remaining: Self::pool_remaining(),
			});
			Ok(Pays::No.into())
		}

		/// Promoted tier: claim a larger random slice, spending a credit that the
		/// configured `PromotionAuthority` granted to this account.
		#[pallet::call_index(1)]
		#[pallet::weight(T::WeightInfo::claim_promoted())]
		pub fn claim_promoted(origin: OriginFor<T>) -> DispatchResultWithPostInfo {
			let who = ensure_signed(origin)?;
			let amount = Self::settle(&who, Tier::Promoted)?;
			Self::deposit_event(Event::PromotedClaimed {
				who,
				amount,
				pool_remaining: Self::pool_remaining(),
			});
			Ok(Pays::No.into())
		}

		/// Grant one promoted-claim credit. Only the off-chain verifier's key may
		/// call this, and it should do so only after checking the tweet.
		///
		/// Granting again overwrites the previous credit rather than stacking,
		/// so an account can never hold more than one.
		#[pallet::call_index(2)]
		#[pallet::weight(T::WeightInfo::grant_promotion())]
		pub fn grant_promotion(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
			let authority = ensure_signed(origin)?;
			ensure!(authority == T::PromotionAuthority::get(), frame_support::error::BadOrigin);

			let now = frame_system::Pallet::<T>::block_number();
			let expires_at = now.saturating_add(T::PromotionCreditTtl::get());
			PromotionCredit::<T>::insert(&who, now);

			Self::deposit_event(Event::PromotionGranted { who, expires_at });
			Ok(())
		}

		/// Base tier, unsigned: pay one random slice to `who`.
		///
		/// ## Why this call exists at all
		///
		/// A signed extrinsic cannot come from an account that does not exist yet:
		/// `frame_system::CheckNonce` rejects any signer whose `providers` and
		/// `sufficients` are both zero (`InvalidTransaction::Payment`, "nonce
		/// storage not paid for"), and `pallet_transaction_payment` rejects one that
		/// cannot cover the fee. Someone who has just installed the wallet owns
		/// nothing and has no account, so **both** checks fail before this pallet
		/// is ever reached. Waiving the fee is not enough.
		///
		/// The way out is to drop the signed envelope: this call takes no signer, so
		/// there is no nonce to pay for and no fee to withdraw.
		///
		/// ## What that costs, stated plainly
		///
		/// Nothing proves the caller owns `who`. That is acceptable here because
		/// the value can only ever move **to** `who`: a third party submitting this
		/// for someone else's address is just donating them their daily payout.
		/// The gates are unchanged — per-address cooldown, per-address lifetime cap
		/// and the chain-wide per-block limit all still apply, so the worst an
		/// attacker can do is fill an address's daily slot early, and that address
		/// still receives the BSLT.
		///
		/// Validation is in [`ValidateUnsigned`]; the dispatch re-runs every gate.
		#[pallet::call_index(3)]
		#[pallet::weight(T::WeightInfo::claim_to())]
		pub fn claim_to(origin: OriginFor<T>, who: T::AccountId) -> DispatchResultWithPostInfo {
			ensure_none(origin)?;
			let amount = Self::settle(&who, Tier::Base)?;
			Self::deposit_event(Event::Claimed {
				who,
				amount,
				pool_remaining: Self::pool_remaining(),
			});
			Ok(Pays::No.into())
		}

		/// Promoted tier, unsigned: pay a larger random slice to `who`, spending
		/// `who`'s credit.
		///
		/// Same reasoning as [`Call::claim_to`]. The credit is the authorisation
		/// here, so the missing signature costs even less: only addresses the
		/// verifier blessed can reach this path at all.
		#[pallet::call_index(4)]
		#[pallet::weight(T::WeightInfo::claim_promoted_to())]
		pub fn claim_promoted_to(
			origin: OriginFor<T>,
			who: T::AccountId,
		) -> DispatchResultWithPostInfo {
			ensure_none(origin)?;
			let amount = Self::settle(&who, Tier::Promoted)?;
			Self::deposit_event(Event::PromotedClaimed {
				who,
				amount,
				pool_remaining: Self::pool_remaining(),
			});
			Ok(Pays::No.into())
		}

		/// Grant one one-shot free-claim credential to `who`.
		///
		/// Only `PromotionAuthority` (the off-chain verifier hot wallet) may call
		/// this. That service binds a device to one main account before issuing,
		/// so a single mnemonic cannot derive unlimited credentialed accounts.
		/// Credentials expire after `PromotionCreditTtl` and are consumed on
		/// payout; granting again overwrites the previous one rather than stacking.
		#[pallet::call_index(5)]
		#[pallet::weight(T::WeightInfo::grant_claim_credit())]
		pub fn grant_claim_credit(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
			let authority = ensure_signed(origin)?;
			ensure!(authority == T::PromotionAuthority::get(), frame_support::error::BadOrigin);

			let now = frame_system::Pallet::<T>::block_number();
			let expires_at = now.saturating_add(T::PromotionCreditTtl::get());
			ClaimCredit::<T>::insert(&who, now);
			Self::deposit_event(Event::ClaimCreditGranted { who, expires_at });
			Ok(())
		}
	}

	#[pallet::validate_unsigned]
	impl<T: Config> ValidateUnsigned for Pallet<T> {
		type Call = Call<T>;

		fn validate_unsigned(_source: TransactionSource, call: &Self::Call) -> TransactionValidity {
			let (who, tier) = match call {
				Call::claim_to { who } => (who, Tier::Base),
				Call::claim_promoted_to { who } => (who, Tier::Promoted),
				// Every other call needs a signature; there is no reason to accept
				// one in the unsigned queue.
				_ => return InvalidTransaction::Call.into(),
			};

			// Same gates as the dispatch, minus the transfer: a candidate that
			// cannot possibly succeed should never enter the pool, because unsigned
			// transactions pay no fee and would otherwise sit there for free.
			Self::precheck(who, tier)?;

			ValidTransaction::with_tag_prefix("BasaltClaim")
				// No tip, no fee, so priority is meaningless. The per-block limit is
				// the real ordering mechanism.
				.priority(0)
				// One pending claim per address: a second copy of the same intent
				// adds nothing.
				.and_provides(who)
				// Stale entries expire on their own; a claim is cheap to rebuild.
				.longevity(1)
				.propagate(true)
				.build()
		}
	}

	/// Which tier a payout comes from.
	#[derive(Clone, Copy)]
	enum Tier {
		Base,
		Promoted,
	}

	impl<T: Config> Pallet<T> {
		/// The account holding the unclaimed pool.
		pub fn pool_account() -> T::AccountId {
			T::PoolPalletId::get().into_account_truncating()
		}

		/// Live pool balance. Read from the currency rather than from a counter so
		/// that donations to the pool account extend the distribution instead of
		/// being stranded.
		pub fn pool_remaining() -> BalanceOf<T> {
			T::Currency::balance(&Self::pool_account())
		}

		/// Inclusive `(min, max)` a base claim would pay right now, clamped by the
		/// caller's remaining allowance and by the pool.
		pub fn base_range(who: &T::AccountId) -> (BalanceOf<T>, BalanceOf<T>) {
			Self::clamp_range(T::BaseClaimMin::get(), T::BaseClaimMax::get(), who)
		}

		/// Inclusive `(min, max)` a promoted claim would pay right now.
		pub fn promoted_range(who: &T::AccountId) -> (BalanceOf<T>, BalanceOf<T>) {
			Self::clamp_range(T::PromotedClaimMin::get(), T::PromotedClaimMax::get(), who)
		}

		/// Blocks until `who` may claim again (zero when a claim is allowed now).
		pub fn cooldown_remaining(who: &T::AccountId, now: BlockNumberFor<T>) -> BlockNumberFor<T> {
			match LastClaim::<T>::get(who) {
				Some(last) =>
					last.saturating_add(T::Cooldown::get()).saturating_sub(now),
				None => Zero::zero(),
			}
		}

		/// Whether `who` holds a live promotion credit at `now`.
		pub fn promotion_available(who: &T::AccountId, now: BlockNumberFor<T>) -> bool {
			match PromotionCredit::<T>::get(who) {
				Some(granted) => {
					now <= granted.saturating_add(T::PromotionCreditTtl::get())
				},
				None => false,
			}
		}

		/// Whether `who` holds a live free-claim credential or promotion credit.
		fn has_valid_credit(who: &T::AccountId, now: BlockNumberFor<T>) -> bool {
			let ttl = T::PromotionCreditTtl::get();
			let live = |at: Option<BlockNumberFor<T>>| {
				at.map_or(false, |b| now <= b.saturating_add(ttl))
			};
			live(ClaimCredit::<T>::get(who)) || live(PromotionCredit::<T>::get(who))
		}

		/// Cheap gate check used by `validate_unsigned` before a claim may enter
		/// the pool.
		///
		/// This is not a substitute for the checks in [`Pallet::settle`]; it exists
		/// so an unsigned transaction that cannot possibly succeed is rejected at
		/// the door instead of taking a free seat in the pool.
		fn precheck(
			who: &T::AccountId,
			tier: Tier,
		) -> Result<(), TransactionValidityError> {
			let now = frame_system::Pallet::<T>::block_number();

			if let Some(last) = LastClaim::<T>::get(who) {
				if now < last.saturating_add(T::Cooldown::get()) {
					// "Stale" is the closest stock code: this intent is obsolete and
					// a fresh one will be built when the cooldown ends.
					return Err(InvalidTransaction::Stale.into());
				}
			}

			if ClaimedBy::<T>::get(who) >= T::LifetimeCap::get() {
				return Err(InvalidTransaction::Stale.into());
			}

			if let Tier::Promoted = tier {
				let granted = PromotionCredit::<T>::get(who)
					.ok_or(TransactionValidityError::Invalid(InvalidTransaction::BadProof))?;
				if now > granted.saturating_add(T::PromotionCreditTtl::get()) {
					return Err(InvalidTransaction::BadProof.into());
				}
			}

			if !Self::has_valid_credit(who, now) {
				return Err(InvalidTransaction::BadProof.into());
			}

			if Self::pool_remaining().is_zero() {
				return Err(InvalidTransaction::Stale.into());
			}

			// `ClaimsThisBlock` is deliberately not checked here: it is reset at the
			// start of every block, so at validation time it still holds the previous
			// block's count. Whether this claim fits in the block is decided at
			// dispatch, where the counter is current.
			Ok(())
		}

		fn clamp_range(
			min: BalanceOf<T>,
			max: BalanceOf<T>,
			who: &T::AccountId,
		) -> (BalanceOf<T>, BalanceOf<T>) {
			let headroom = T::LifetimeCap::get().saturating_sub(ClaimedBy::<T>::get(who));
			let pool = Self::pool_remaining();
			let ceiling = max.min(headroom).min(pool);
			// If the ceiling fell below the floor, the real payout is whatever is
			// left, which may be zero.
			(min.min(ceiling), ceiling)
		}

		/// Shared body of both claim calls: gate checks, roll, transfer, bookkeeping.
		fn settle(who: &T::AccountId, tier: Tier) -> Result<BalanceOf<T>, DispatchError> {
			let now = frame_system::Pallet::<T>::block_number();

			// 1. Rate limit per account, shared across tiers.
			if let Some(last) = LastClaim::<T>::get(who) {
				ensure!(
					now >= last.saturating_add(T::Cooldown::get()),
					Error::<T>::CooldownActive
				);
			}

			// 2. Lifetime allowance.
			let already = ClaimedBy::<T>::get(who);
			let cap = T::LifetimeCap::get();
			ensure!(already < cap, Error::<T>::LifetimeCapReached);

			// 3. Chain-wide rate limit. Without this, the drain rate would scale
			//    linearly with the attacker's account count.
			let done = ClaimsThisBlock::<T>::get();
			ensure!(done < T::MaxClaimsPerBlock::get(), Error::<T>::BlockLimitReached);

			// 4. Tier-specific gate. The credit is checked before the roll so a
			//    rejected claim never consumes it.
			if let Tier::Promoted = tier {
				let granted = PromotionCredit::<T>::get(who).ok_or(Error::<T>::NoPromotionCredit)?;
				ensure!(
					now <= granted.saturating_add(T::PromotionCreditTtl::get()),
					Error::<T>::PromotionCreditExpired
				);
			}
			ensure!(Self::has_valid_credit(who, now), Error::<T>::ClaimCreditRequired);

			// 5. Roll the payout, then clamp it by the account's remaining
			//    allowance and by what the pool still holds.
			let (min, max) = match tier {
				Tier::Base => (T::BaseClaimMin::get(), T::BaseClaimMax::get()),
				Tier::Promoted => (T::PromotedClaimMin::get(), T::PromotedClaimMax::get()),
			};
			ensure!(!min.is_zero(), Error::<T>::Misconfigured);
			ensure!(max >= min, Error::<T>::Misconfigured);

			let headroom = cap.saturating_sub(already);
			let remaining = Self::pool_remaining();
			let rolled = Self::roll(min, max, who);
			let amount = rolled.min(headroom).min(remaining);
			ensure!(!amount.is_zero(), Error::<T>::PoolDepleted);

			// 6. Pay out of the pool account. `Expendable` is correct here: the
			//    pool account never carries a lock, hold or reserve.
			T::Currency::transfer(&Self::pool_account(), who, amount, Preservation::Expendable)?;

			// 7. Bookkeeping. The credit is consumed only after the transfer
			//    succeeded, so a failed transfer cannot burn it.
			LastClaim::<T>::insert(who, now);
			ClaimsThisBlock::<T>::put(done.saturating_add(1));
			ClaimedBy::<T>::mutate(who, |v| *v = v.saturating_add(amount));
			TotalClaimed::<T>::mutate(|v| *v = v.saturating_add(amount));
			TotalClaims::<T>::mutate(|v| *v = v.saturating_add(1));
			if let Tier::Promoted = tier {
				PromotionCredit::<T>::remove(who);
			}
			ClaimCredit::<T>::remove(who);

			let left = Self::pool_remaining();
			if left < min {
				Self::deposit_event(Event::PoolExhausted { remaining: left });
			}

			Ok(amount)
		}

		/// Uniform-ish draw from `[min, max]`.
		///
		/// Entropy is the parent hash, which the caller cannot know at signing
		/// time. See the module docs for the limits of that claim.
		fn roll(min: BalanceOf<T>, max: BalanceOf<T>, who: &T::AccountId) -> BalanceOf<T> {
			if max <= min {
				return min;
			}

			let mut buf: Vec<u8> = Vec::with_capacity(96);
			buf.extend_from_slice(b"basalt/claim/v1");
			buf.extend_from_slice(frame_system::Pallet::<T>::parent_hash().as_ref());
			buf.extend_from_slice(&who.encode());
			buf.extend_from_slice(&TotalClaims::<T>::get().to_le_bytes());
			let digest = sp_io::hashing::blake2_256(&buf);

			let mut wide = [0u8; 16];
			wide.copy_from_slice(&digest[..16]);
			let draw = u128::from_le_bytes(wide);

			let lo: u128 = min.unique_saturated_into();
			let hi: u128 = max.unique_saturated_into();
			// `hi >= lo` was checked by the caller, so the span is at least 1 and
			// the modulo is well defined.
			let span = (hi - lo).saturating_add(1);
			BalanceOf::<T>::unique_saturated_from(lo.saturating_add(draw % span))
		}
	}
}

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
