#![cfg_attr(not(feature = "std"), no_std)]

//! # Basalt validator-set pallet
//!
//! A `pallet_session::SessionManager` whose validator list can be replaced by an
//! on-chain call instead of a genesis edit.
//!
//! ## The problem it solves
//!
//! `pallet_session::Config::SessionManager` decides what the next session's
//! validator set is. The upstream `()` implementation returns `None` from
//! `new_session`, which means **the set written at genesis is the set forever**.
//! On a chain like that, adding a second validator is not a transaction — it is a
//! genesis regeneration, i.e. a hard fork. That is incompatible with running a
//! public network.
//!
//! ## How a change happens
//!
//! ```text
//! operator            : session.set_keys(...)        (registers Aura + GRANDPA keys)
//! tech collective     : referendum on track 0, proposal origin = Root
//! passed referendum   : ValidatorSet.set_validators([...])   dispatched as Root
//! next session (<=2h) : pallet_session calls new_session(), takes the queue
//! ```
//!
//! `UpdateOrigin` is `EnsureRoot` in the runtime. Root is not reachable by any
//! signed account here: `pallet_referenda`'s `track_for` only accepts `Root` and
//! `CustomOrigin::FastUpgrade`, and `SubmitOrigin` only accepts current tech
//! collective members. So "Root" means "a referendum that the collective passed",
//! which is exactly the intent.
//!
//! ## Why the queue is validated twice
//!
//! `pallet_session::rotate_session` builds the next key set with
//! `filter_map(load_keys)`: **a validator with no registered session keys is
//! silently dropped**, with only a `log::warn`. If every queued validator lacked
//! keys, the next session would have zero validators and the chain would stop.
//!
//! So the set is checked twice:
//!
//! 1. In `set_validators`, every account must already have `NextKeys`. A proposal
//!    naming a keyless account is rejected outright, so governance gets an error
//!    instead of a surprise.
//! 2. In `new_session`, right before handing the set to `pallet_session`, the
//!    keys are checked again. If anything is missing the queue is dropped and the
//!    current set stays in place. Governance can waste a referendum; it cannot
//!    halt the chain.
//!
//! ## What this pallet does not do
//!
//! It does not choose validators, does not stake, and does not judge anyone. It
//! is a mailbox: whoever can produce `UpdateOrigin` decides the contents.

extern crate alloc;

pub use pallet::*;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
pub mod weights;
pub use weights::WeightInfo;

/// 仅 benchmark 用：给一个账户登记会话密钥（`pallet_session::NextKeys`）。
///
/// 只有 runtime 知道 `pallet_session::Config::Keys` 的具体形状（本链是
/// `SessionKeys { aura, grandpa }`），pallet 本身构造不出来，所以由 runtime 实现。
#[cfg(feature = "runtime-benchmarks")]
pub trait BenchmarkHelper<AccountId> {
	fn register_keys(who: &AccountId, seed: u8);
}

#[frame_support::pallet]
pub mod pallet {
	use alloc::vec::Vec;
	use crate::weights::WeightInfo;
	use frame_support::{pallet_prelude::*, traits::EnsureOrigin};
	use frame_system::pallet_prelude::*;
	use pallet_session::SessionManager;
	use sp_staking::SessionIndex;

	/// A validator set, bounded by [`Config::MaxValidators`].
	pub type ValidatorSetOf<T> =
		BoundedVec<<T as frame_system::Config>::AccountId, <T as Config>::MaxValidators>;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	#[pallet::config]
	pub trait Config:
		frame_system::Config
		+ pallet_session::Config<ValidatorId = <Self as frame_system::Config>::AccountId>
	{
		/// The overarching event type.
		#[allow(deprecated)]
		type RuntimeEvent: From<Event<Self>> + IsType<<Self as frame_system::Config>::RuntimeEvent>;

		/// Upper bound on the validator set. Must not exceed
		/// `pallet_aura::Config::MaxAuthorities` or
		/// `pallet_grandpa::Config::MaxAuthorities`, otherwise a set this pallet
		/// accepts would be truncated (or rejected) further down the line.
		#[pallet::constant]
		type MaxValidators: Get<u32>;

		/// Origin allowed to queue a new validator set.
		///
		/// The runtime wires this to `EnsureRoot`, which in this chain is only
		/// reachable through a passed tech-collective referendum. See the crate
		/// docs for why that is not the same as "an admin key".
		type UpdateOrigin: EnsureOrigin<Self::RuntimeOrigin>;

		/// Weights for this pallet's calls.
		type WeightInfo: WeightInfo;

		/// 仅 benchmark 用，见 [`crate::BenchmarkHelper`] 的文档。
		#[cfg(feature = "runtime-benchmarks")]
		type BenchmarkHelper: crate::BenchmarkHelper<Self::AccountId>;
	}

	/// The set that will be applied at the next session boundary, if any.
	///
	/// `Some` only between a successful `set_validators` and the next
	/// `new_session`. Kept in storage (rather than applied immediately) because
	/// Aura and GRANDPA must both switch at the same session boundary.
	#[pallet::storage]
	pub type Queued<T: Config> =
		StorageValue<_, ValidatorSetOf<T>, OptionQuery>;

	/// Block number at which the queue was written. Presentation only — the
	/// effective block is the next `SessionPeriod` boundary, not this one.
	#[pallet::storage]
	pub type QueuedAt<T: Config> = StorageValue<_, BlockNumberFor<T>, OptionQuery>;

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		/// A new validator set was accepted and will be applied at the next
		/// session boundary.
		ValidatorsQueued { validators: Vec<T::AccountId> },
		/// The queue was withdrawn before it could be applied.
		QueueCancelled,
		/// The queue reached `new_session` but was dropped because at least one
		/// validator no longer has session keys. The active set is unchanged.
		QueueDropped { without_keys: Vec<T::AccountId> },
	}

	#[pallet::error]
	pub enum Error<T> {
		/// The proposed set is larger than [`Config::MaxValidators`].
		TooManyValidators,
		/// The proposed set is empty. An empty set would stop the chain.
		EmptySet,
		/// The same account appears twice in the proposed set.
		DuplicateValidator,
		/// At least one proposed validator has not registered session keys.
		/// They must call `session.set_keys` first.
		MissingSessionKeys,
		/// There is no queued set to cancel.
		NothingQueued,
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		/// Replace the validator set, effective at the next session boundary.
		///
		/// `validators` is the **complete** new set, not a delta. Every account in
		/// it must already have session keys registered via `session.set_keys`;
		/// otherwise the whole call fails with [`Error::MissingSessionKeys`] and
		/// nothing is queued.
		///
		/// The call is idempotent in the sense that queuing the same set twice is
		/// harmless — the second call just overwrites the first.
		///
		/// Weight scales with the number of validators because each one costs a
		/// `NextKeys` read.
		#[pallet::call_index(0)]
		#[pallet::weight(<T as Config>::WeightInfo::set_validators(validators.len() as u32))]
		pub fn set_validators(
			origin: OriginFor<T>,
			validators: Vec<T::AccountId>,
		) -> DispatchResult {
			T::UpdateOrigin::ensure_origin(origin)?;

			let bounded: ValidatorSetOf<T> =
				validators.try_into().map_err(|_| Error::<T>::TooManyValidators)?;

			ensure!(!bounded.is_empty(), Error::<T>::EmptySet);

			// `ValidatorId` has no `Ord` bound upstream, so dedupe by pairwise
			// comparison. `MaxValidators` is 32, so this is at most 496 compares —
			// cheaper than a sort with an extra allocation.
			for (i, a) in bounded.iter().enumerate() {
				for b in bounded.iter().skip(i + 1) {
					ensure!(a != b, Error::<T>::DuplicateValidator);
				}
			}

			let without_keys: Vec<T::AccountId> = bounded
				.iter()
				.filter(|who| !pallet_session::NextKeys::<T>::contains_key(*who))
				.cloned()
				.collect();
			ensure!(without_keys.is_empty(), Error::<T>::MissingSessionKeys);

			Queued::<T>::put(&bounded);
			QueuedAt::<T>::put(frame_system::Pallet::<T>::block_number());

			Self::deposit_event(Event::ValidatorsQueued {
				validators: bounded.into_inner(),
			});
			Ok(())
		}

		/// Withdraw a queued set before the next session boundary.
		///
		/// Same origin as [`Call::set_validators`]. Exists so a mistake can be
		/// undone without waiting for a session to elapse with the wrong set.
		#[pallet::call_index(1)]
		#[pallet::weight(<T as Config>::WeightInfo::cancel_queued())]
		pub fn cancel_queued(origin: OriginFor<T>) -> DispatchResult {
			T::UpdateOrigin::ensure_origin(origin)?;
			ensure!(Queued::<T>::exists(), Error::<T>::NothingQueued);
			Queued::<T>::kill();
			QueuedAt::<T>::kill();
			Self::deposit_event(Event::QueueCancelled);
			Ok(())
		}
	}

	impl<T: Config> SessionManager<T::AccountId> for Pallet<T> {
		/// Called by `pallet_session::rotate_session` when planning session
		/// `new_index`. Returning `Some` replaces the set; `None` keeps it.
		fn new_session(_new_index: SessionIndex) -> Option<Vec<T::AccountId>> {
			let queued = Queued::<T>::take()?;
			QueuedAt::<T>::kill();

			let validators = queued.into_inner();

			// Second line of defence: `rotate_session` silently drops validators
			// whose keys are gone. Dropping the *queue* instead keeps the current
			// (working) set in place, so a bad proposal can never empty the set.
			let without_keys: Vec<T::AccountId> = validators
				.iter()
				.filter(|who| !pallet_session::NextKeys::<T>::contains_key(*who))
				.cloned()
				.collect();
			if !without_keys.is_empty() {
				log::warn!(
					target: "validator-set",
					"dropping queued validator set: {} validator(s) have no session keys",
					without_keys.len()
				);
				Self::deposit_event(Event::QueueDropped { without_keys });
				return None;
			}

			Some(validators)
		}

		/// At genesis the queue must not be consulted: `pallet_session`'s genesis
		/// build calls this and falls back to `session.keys` when it returns
		/// `None`. Keeping it `None` makes `session.keys` the single source of
		/// truth for the initial set, with no second place to get it wrong.
		fn new_session_genesis(_new_index: SessionIndex) -> Option<Vec<T::AccountId>> {
			None
		}

		fn end_session(_end_index: SessionIndex) {}

		fn start_session(_start_index: SessionIndex) {}
	}
}
