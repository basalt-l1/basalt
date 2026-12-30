//! Mock runtime for `pallet-freeclaim`.
//!
//! The parameters are round numbers so the arithmetic in the tests can be
//! checked by hand:
//!
//! ```text
//! pool                1_000 UNIT
//! BaseClaimMin/Max      1 UNIT / 10 UNIT
//! PromotedClaimMin/Max 20 UNIT / 50 UNIT
//! Cooldown             10 blocks
//! LifetimeCap         100 UNIT
//! MaxClaimsPerBlock     2
//! PromotionCreditTtl  100 blocks
//! ```
//!
//! The base and promoted ranges are wide on purpose: the payout is a hash roll,
//! so tests assert *invariants* (the amount lands inside the range, the pool
//! moves by exactly that amount, the lifetime cap is never exceeded) instead of
//! hard-coding a number that only holds for one block hash.

use crate as pallet_freeclaim;

use frame_support::{
	parameter_types,
	traits::{ConstU32, Everything, Hooks},
	PalletId,
};
use sp_runtime::{
	testing::H256,
	traits::{BlakeTwo256, IdentityLookup},
	BuildStorage,
};

frame_support::construct_runtime!(
	pub enum Test {
		System: frame_system,
		Balances: pallet_balances,
		FreeClaim: pallet_freeclaim,
	}
);

pub type Balance = u128;
pub type Block = frame_system::mocking::MockBlock<Test>;
pub const UNIT: u128 = 1_000_000_000_000;

parameter_types! {
	pub const BlockHashCount: u64 = 250;
	pub const ExistentialDeposit: Balance = 1;
	pub const FreeClaimPalletId: PalletId = PalletId(*b"bslt/clm");
	pub const Cooldown: u64 = 10;
	pub const BaseClaimMin: Balance = 1 * UNIT;
	pub const BaseClaimMax: Balance = 10 * UNIT;
	pub const PromotedClaimMin: Balance = 20 * UNIT;
	pub const PromotedClaimMax: Balance = 50 * UNIT;
	pub const LifetimeCap: Balance = 100 * UNIT;
	pub const MaxClaimsPerBlock: u32 = 2;
	pub const PromotionCreditTtl: u64 = 100;
	pub const PoolEndowment: Balance = 1_000 * UNIT;
}

impl frame_system::Config for Test {
	type BaseCallFilter = Everything;
	type BlockWeights = ();
	type BlockLength = ();
	type AuthorizeUpgradeOrigin = frame_system::EnsureRoot<Self::AccountId>;
	type RuntimeOrigin = RuntimeOrigin;
	type RuntimeCall = RuntimeCall;
	type RuntimeTask = ();
	type Nonce = u64;
	type Hash = H256;
	type Hashing = BlakeTwo256;
	type AccountId = sp_core::crypto::AccountId32;
	type Lookup = IdentityLookup<Self::AccountId>;
	type Block = Block;
	type BlockHashCount = BlockHashCount;
	type DbWeight = ();
	type Version = ();
	type PalletInfo = PalletInfo;
	type AccountData = pallet_balances::AccountData<Balance>;
	type OnNewAccount = ();
	type OnKilledAccount = ();
	type SystemWeightInfo = ();
	type ExtensionsWeightInfo = ();
	type SS58Prefix = ();
	type OnSetCode = ();
	type MaxConsumers = ConstU32<16>;
	type SingleBlockMigrations = ();
	type MultiBlockMigrator = ();
	type PreInherents = ();
	type PostInherents = ();
	type PostTransactions = ();
	type RuntimeEvent = RuntimeEvent;
}

impl pallet_balances::Config for Test {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeHoldReason = ();
	type RuntimeFreezeReason = ();
	type WeightInfo = ();
	type Balance = Balance;
	type DustRemoval = ();
	type ExistentialDeposit = ExistentialDeposit;
	type AccountStore = System;
	type ReserveIdentifier = [u8; 8];
	type FreezeIdentifier = ();
	type MaxLocks = ConstU32<50>;
	type MaxReserves = ();
	type MaxFreezes = ConstU32<0>;
	type DoneSlashHandler = ();
}

impl pallet_freeclaim::Config for Test {
	type Currency = Balances;
	type PoolPalletId = FreeClaimPalletId;
	type Cooldown = Cooldown;
	type BaseClaimMin = BaseClaimMin;
	type BaseClaimMax = BaseClaimMax;
	type PromotedClaimMin = PromotedClaimMin;
	type PromotedClaimMax = PromotedClaimMax;
	type LifetimeCap = LifetimeCap;
	type MaxClaimsPerBlock = MaxClaimsPerBlock;
	type PromotionAuthority = PromotionAuthority;
	type PromotionCreditTtl = PromotionCreditTtl;
	type WeightInfo = ();
}

parameter_types! {
	/// The off-chain verifier's key in the mock.
	pub PromotionAuthority: sp_core::crypto::AccountId32 = account(AUTHORITY);
}

pub fn account(n: u8) -> sp_core::crypto::AccountId32 {
	sp_core::crypto::AccountId32::new([n; 32])
}

pub const ALICE: u8 = 1;
pub const BOB: u8 = 2;
pub const CAROL: u8 = 3;
pub const AUTHORITY: u8 = 9;

pub fn new_test_ext() -> sp_io::TestExternalities {
	let mut t = frame_system::GenesisConfig::<Test>::default().build_storage().unwrap();

	pallet_balances::GenesisConfig::<Test> {
		balances: vec![
			// The pool the pallet pays out of.
			(pallet_freeclaim::Pallet::<Test>::pool_account(), PoolEndowment::get()),
			// A little balance so the claimers are live accounts.
			(account(ALICE), 100 * UNIT),
			(account(BOB), 100 * UNIT),
			(account(CAROL), 100 * UNIT),
		],
		dev_accounts: None,
	}
	.assimilate_storage(&mut t)
	.unwrap();

	let mut ext = sp_io::TestExternalities::new(t);
	ext.execute_with(|| System::set_block_number(1));
	ext
}

/// Move to `block` and run the pallet's per-block reset, exactly as the real
/// runtime would. Without the `on_initialize` call the per-block claim counter
/// would leak across blocks in the tests.
pub fn go_to(block: u64) {
	System::set_block_number(block);
	FreeClaim::on_initialize(block);
}
