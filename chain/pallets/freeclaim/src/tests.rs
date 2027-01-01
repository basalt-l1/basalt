//! Unit tests for `pallet-freeclaim`.
//!
//! The payout is a hash roll, so most assertions are *invariants* rather than
//! literal amounts: the money that left the pool equals the money that arrived,
//! the amount lands inside the configured band, and no sequence of claims can
//! push one account past its lifetime cap.

use crate::{
	mock::*,
	pallet::{ClaimCredit, ClaimedBy, PromotionCredit, TotalClaimed, TotalClaims},
	Error, Event,
};
use frame_support::{
	assert_noop, assert_ok,
	traits::{Currency, ExistenceRequirement},
};

/// Grant one free-claim credential to `who`.
fn grant_credit(who: u8) {
	assert_ok!(FreeClaim::grant_claim_credit(
		RuntimeOrigin::signed(account(AUTHORITY)),
		account(who)
	));
}

/// Claim once from `who` at `block`.
fn claim_at(block: u64, who: u8) {
	go_to(block);
	grant_credit(who);
	assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(who))));
}

#[test]
fn base_claim_pays_inside_the_configured_range() {
	new_test_ext().execute_with(|| {
		go_to(1);

		let pool_before = Balances::free_balance(FreeClaim::pool_account());
		let before = Balances::free_balance(&account(ALICE));
		grant_credit(ALICE);

		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));

		let got = Balances::free_balance(&account(ALICE)) - before;
		assert!(got >= 1 * UNIT && got <= 10 * UNIT, "payout {got} outside [1, 10]");
		assert_eq!(Balances::free_balance(FreeClaim::pool_account()), pool_before - got);
		assert_eq!(TotalClaims::<Test>::get(), 1);
		assert_eq!(TotalClaimed::<Test>::get(), got);
		assert_eq!(ClaimedBy::<Test>::get(account(ALICE)), got);
	});
}

#[test]
fn promoted_claim_pays_inside_the_promoted_range() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));
		assert!(PromotionCredit::<Test>::contains_key(account(ALICE)));

		let before = Balances::free_balance(&account(ALICE));
		assert_ok!(FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))));
		let got = Balances::free_balance(&account(ALICE)) - before;

		assert!(got >= 20 * UNIT && got <= 50 * UNIT, "payout {got} outside [20, 50]");
		assert!(
			!PromotionCredit::<Test>::contains_key(account(ALICE)),
			"a credit must be spent by the claim that used it"
		);
	});
}

#[test]
fn cooldown_blocks_a_second_claim() {
	new_test_ext().execute_with(|| {
		claim_at(1, ALICE);

		go_to(5);
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::CooldownActive
		);

		// Cooldown is 10 blocks.
		go_to(11);
		grant_credit(ALICE);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));
	});
}

#[test]
fn cooldown_is_shared_between_tiers() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));
		grant_credit(ALICE);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));

		// A credit does not let the account claim twice in one cooldown window.
		go_to(5);
		assert_noop!(
			FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::CooldownActive
		);
		assert!(
			PromotionCredit::<Test>::contains_key(account(ALICE)),
			"a rejected claim must not consume the credit"
		);
	});
}

#[test]
fn lifetime_cap_stops_further_claims() {
	new_test_ext().execute_with(|| {
		// Cap is 100 UNIT and each payout is 1..=10 UNIT, so it takes between 10
		// and 100 claims to reach it. The 40-iteration bound is generous and the
		// loop exits on the first failure, whichever it is.
		let mut block = 1u64;
		for _ in 0..40 {
			go_to(block);
			grant_credit(ALICE);
			if FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))).is_err() {
				break;
			}
			block += 10;
		}

		assert_eq!(
			ClaimedBy::<Test>::get(account(ALICE)),
			100 * UNIT,
			"the last claim must be clamped to the remaining allowance"
		);

		go_to(block + 100);
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::LifetimeCapReached
		);
	});
}

#[test]
fn per_block_limit_is_enforced() {
	new_test_ext().execute_with(|| {
		go_to(1);
		grant_credit(ALICE);
		grant_credit(BOB);
		grant_credit(CAROL);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(BOB))));

		// MaxClaimsPerBlock is 2.
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(CAROL))),
			Error::<Test>::BlockLimitReached
		);

		// The counter resets on the next block.
		go_to(2);
		grant_credit(CAROL);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(CAROL))));
	});
}

#[test]
fn empty_pool_is_reported_not_silently_paid() {
	new_test_ext().execute_with(|| {
		go_to(1);

		// Drain the pool behind the pallet's back. The pallet has no privileged
		// drain path of its own, so this goes through the currency directly.
		let pool = FreeClaim::pool_account();
		let all = Balances::free_balance(&pool);
		assert_ok!(Balances::transfer(&pool, &account(CAROL), all, ExistenceRequirement::AllowDeath));
		assert_eq!(FreeClaim::pool_remaining(), 0);
		grant_credit(ALICE);

		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::PoolDepleted
		);
	});
}

#[test]
fn only_the_authority_can_grant_promotions() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_noop!(
			FreeClaim::grant_promotion(RuntimeOrigin::signed(account(ALICE)), account(ALICE)),
			sp_runtime::DispatchError::BadOrigin
		);
		assert!(!PromotionCredit::<Test>::contains_key(account(ALICE)));
	});
}

#[test]
fn claim_promoted_without_a_credit_fails() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_noop!(
			FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::NoPromotionCredit
		);
	});
}

#[test]
fn promotion_credit_expires() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));

		// TTL is 100 blocks, granted at block 1, so the last usable block is 101.
		go_to(102);
		assert_noop!(
			FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::PromotionCreditExpired
		);
	});
}

#[test]
fn promotion_credit_is_single_use() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));
		assert_ok!(FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))));

		go_to(11);
		assert_noop!(
			FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::NoPromotionCredit
		);
	});
}

#[test]
fn granting_twice_does_not_stack_credits() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));
		go_to(50);
		assert_ok!(FreeClaim::grant_promotion(
			RuntimeOrigin::signed(account(AUTHORITY)),
			account(ALICE)
		));

		// One claim spends the only credit, even though two were granted.
		go_to(51);
		assert_ok!(FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))));
		go_to(61);
		assert_noop!(
			FreeClaim::claim_promoted(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::NoPromotionCredit
		);
	});
}

#[test]
fn claim_emits_event_with_remaining_pool() {
	new_test_ext().execute_with(|| {
		go_to(1);
		grant_credit(ALICE);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));

		let left = FreeClaim::pool_remaining();
		let found = System::events().into_iter().any(|r| {
			matches!(
				r.event,
				RuntimeEvent::FreeClaim(Event::Claimed { pool_remaining, .. })
					if pool_remaining == left
			)
		});
		assert!(found, "Claimed event must carry the new pool balance");
	});
}

#[test]
fn ranges_shrink_as_the_lifetime_cap_is_approached() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_eq!(FreeClaim::base_range(&account(ALICE)), (1 * UNIT, 10 * UNIT));

		// Push the account to 95 of its 100 UNIT allowance.
		ClaimedBy::<Test>::insert(account(ALICE), 95 * UNIT);
		assert_eq!(
			FreeClaim::base_range(&account(ALICE)),
			(1 * UNIT, 5 * UNIT),
			"the ceiling must be the remaining allowance"
		);

		// Half a UNIT left is below the floor, so the range collapses onto what
		// is actually payable instead of promising a payout that cannot happen.
		ClaimedBy::<Test>::insert(account(ALICE), 99_500_000_000_000);
		assert_eq!(
			FreeClaim::base_range(&account(ALICE)),
			(500_000_000_000, 500_000_000_000)
		);
	});
}

#[test]
fn every_payout_stays_in_band_across_many_accounts() {
	new_test_ext().execute_with(|| {
		let mut block = 1u64;
		let mut total = 0u128;

		for n in 1..=30u8 {
			go_to(block);
			let who = account(n);
			let before = Balances::free_balance(&who);
			grant_credit(n);
			assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(who.clone())));
			let got = Balances::free_balance(&who) - before;

			assert!(got >= 1 * UNIT && got <= 10 * UNIT, "account {n} got {got}");
			total += got;
			block += 1;
		}

		assert_eq!(TotalClaimed::<Test>::get(), total, "payouts must add up");
		assert_eq!(FreeClaim::pool_remaining(), 1_000 * UNIT - total);
	});
}

#[test]
fn base_claim_requires_a_credential() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::ClaimCreditRequired
		);
	});
}

#[test]
fn only_the_authority_can_grant_claim_credits() {
	new_test_ext().execute_with(|| {
		go_to(1);
		assert_noop!(
			FreeClaim::grant_claim_credit(RuntimeOrigin::signed(account(ALICE)), account(ALICE)),
			sp_runtime::DispatchError::BadOrigin
		);
		assert!(!ClaimCredit::<Test>::contains_key(account(ALICE)));
	});
}

#[test]
fn claim_credit_expires() {
	new_test_ext().execute_with(|| {
		go_to(1);
		grant_credit(ALICE);
		// TTL is 100 blocks; granted at block 1, so the last usable block is 101.
		go_to(102);
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::ClaimCreditRequired
		);
	});
}

#[test]
fn claim_credit_is_single_use() {
	new_test_ext().execute_with(|| {
		go_to(1);
		grant_credit(ALICE);
		assert_ok!(FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))));
		assert!(!ClaimCredit::<Test>::contains_key(account(ALICE)));

		go_to(11);
		assert_noop!(
			FreeClaim::claim(RuntimeOrigin::signed(account(ALICE))),
			Error::<Test>::ClaimCreditRequired
		);
	});
}

#[test]
fn unsigned_claim_to_requires_a_credential() {
	use frame_support::pallet_prelude::ValidateUnsigned;
	use sp_runtime::transaction_validity::TransactionSource;

	new_test_ext().execute_with(|| {
		go_to(1);
		let call = crate::Call::<Test>::claim_to { who: account(ALICE) };
		assert!(
			FreeClaim::validate_unsigned(TransactionSource::External, &call).is_err(),
			"unsigned claim_to must be rejected without a credential"
		);
		grant_credit(ALICE);
		assert!(
			FreeClaim::validate_unsigned(TransactionSource::External, &call).is_ok(),
			"unsigned claim_to must pass with a live credential"
		);
		assert_ok!(FreeClaim::claim_to(RuntimeOrigin::none(), account(ALICE)));
		assert!(!ClaimCredit::<Test>::contains_key(account(ALICE)));
	});
}
