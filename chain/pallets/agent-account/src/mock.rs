//! Mock runtime for `pallet-agent-account`.
//!
//! 参数是圆整值，方便手算：
//!
//! ```text
//! MaxSessionsPerOwner  3
//! MaxAllowedDests      4
//! MinSessionBlocks    10
//! MaxSessionBlocks  10_000
//! ExistentialDeposit   1
//! ```

use crate as pallet_agent_account;
use crate::CallInspector;
#[cfg(feature = "runtime-benchmarks")]
use crate::BenchmarkHelper;

use frame_support::{construct_runtime, parameter_types, traits::{ConstU32, Everything}};
use sp_runtime::{
	traits::{BlakeTwo256, IdentityLookup, StaticLookup},
	BuildStorage,
};

pub type Block = frame_system::mocking::MockBlock<Test>;
pub type AccountId = sp_core::crypto::AccountId32;
pub type Balance = u128;

construct_runtime!(
	pub enum Test {
		System: frame_system,
		Balances: pallet_balances,
		AgentAccount: pallet_agent_account,
	}
);

parameter_types! {
	pub const BlockHashCount: u64 = 250;
	pub const ExistentialDeposit: Balance = 1;
	pub const MaxSessionsPerOwner: u32 = 3;
	pub const MaxAllowedDests: u32 = 4;
	pub const MinSessionBlocks: u64 = 10;
	pub const MaxSessionBlocks: u64 = 10_000;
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
	type Hash = sp_runtime::testing::H256;
	type Hashing = BlakeTwo256;
	type AccountId = AccountId;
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

/// mock 里的「agent 允许的 call」：只有原生币转账。
///
/// 其余一律 `None` —— 包括 `batch_all` 和嵌套 `execute`，测试要覆盖这一点。
pub struct MockInspector;

impl CallInspector<AccountId, Balance, RuntimeCall> for MockInspector {
	fn transfer_parts(call: &RuntimeCall) -> Option<(AccountId, Balance)> {
		match call {
			RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
				dest,
				value,
			}) => {
				let who = <Test as frame_system::Config>::Lookup::lookup(dest.clone()).ok()?;
				Some((who, *value))
			},
			_ => None,
		}
	}
}

/// 仅 `runtime-benchmarks` feature 下需要。
#[cfg(feature = "runtime-benchmarks")]
pub struct MockBenchmarkHelper;

#[cfg(feature = "runtime-benchmarks")]
impl BenchmarkHelper<AccountId, Balance, RuntimeCall> for MockBenchmarkHelper {
	fn transfer_call(dest: AccountId, amount: Balance) -> RuntimeCall {
		RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
			dest: sp_runtime::MultiAddress::Id(dest),
			value: amount,
		})
	}
}

impl pallet_agent_account::Config for Test {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeCall = RuntimeCall;
	type Currency = Balances;
	type MaxSessionsPerOwner = MaxSessionsPerOwner;
	type MaxAllowedDests = MaxAllowedDests;
	type MinSessionBlocks = MinSessionBlocks;
	type MaxSessionBlocks = MaxSessionBlocks;
	type CallInspector = MockInspector;
	#[cfg(feature = "runtime-benchmarks")]
	type BenchmarkHelper = MockBenchmarkHelper;
	type WeightInfo = ();
}

pub const OWNER: u8 = 1;
pub const AGENT: u8 = 2;
pub const AGENT2: u8 = 3;
pub const MERCHANT: u8 = 4;
pub const STRANGER: u8 = 5;

pub fn account(n: u8) -> AccountId {
	AccountId::new([n; 32])
}

pub const UNIT: Balance = 1_000_000_000_000;

pub fn new_test_ext() -> sp_io::TestExternalities {
	let mut t = frame_system::GenesisConfig::<Test>::default()
		.build_storage()
		.unwrap();

	pallet_balances::GenesisConfig::<Test> {
		balances: vec![
			(account(OWNER), 10_000 * UNIT),
			// 会话密钥自己付 gas，所以要有点钱
			(account(AGENT), 100 * UNIT),
			(account(AGENT2), 100 * UNIT),
			(account(MERCHANT), 1 * UNIT),
			(account(STRANGER), 1 * UNIT),
		],
		..Default::default()
	}
	.assimilate_storage(&mut t)
	.unwrap();

	let mut ext = sp_io::TestExternalities::new(t);
	ext.execute_with(|| System::set_block_number(1));
	ext
}
