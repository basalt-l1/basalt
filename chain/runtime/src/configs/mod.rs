// This is free and unencumbered software released into the public domain.
//
// Anyone is free to copy, modify, publish, use, compile, sell, or
// distribute this software, either in source code form or as a compiled
// binary, for any purpose, commercial or non-commercial, and by any
// means.
//
// In jurisdictions that recognize copyright laws, the author or authors
// of this software dedicate any and all copyright interest in the
// software to the public domain. We make this dedication for the benefit
// of the public at large and to the detriment of our heirs and
// successors. We intend this dedication to be an overt act of
// relinquishment in perpetuity of all present and future rights to this
// software under copyright law.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
// EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
// IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
// OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
// ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
// OTHER DEALINGS IN THE SOFTWARE.
//
// For more information, please refer to <http://unlicense.org>

// Substrate and Polkadot dependencies
use crate::{
	governance::{
		definitions::{
			EnsureRootRemoveKeepsMemberFloor, GlobalMaxMembers, MinRankOfClassConverter,
			PreimageDeposit, RootOrMemberForTechReferendaOrigin, TechCollectiveTracksInfo,
		},
		origins::FastUpgrade,
	},
	pallet_custom_origins, Assets, PoolAssets, MILLI_UNIT,
};
use frame_support::{
	derive_impl, parameter_types,
	traits::{
		AsEnsureOriginWithArg, ConstBool, ConstU128, ConstU16, ConstU32, ConstU64, ConstU8,
		EitherOfDiverse, EnsureOrigin, Get, NeverEnsureOrigin, VariantCountOf,
	},
	weights::{
		constants::{ParityDbWeight, WEIGHT_REF_TIME_PER_SECOND},
		Weight, WeightToFeeCoefficient, WeightToFeeCoefficients, WeightToFeePolynomial,
	},
	PalletId,
};
use frame_system::{
	limits::{BlockLength, BlockWeights},
	EnsureRoot, EnsureRootWithSuccess,
};
use pallet_ranked_collective::Linear;
use pallet_transaction_payment::{ConstFeeMultiplier, Multiplier};
use smallvec::smallvec;

use qp_scheduler::BlockNumberOrTimestamp;
use sp_consensus_aura::sr25519::AuthorityId as AuraId;
use sp_runtime::{
	traits::{AccountIdConversion, BlakeTwo256, One},
	AccountId32, MultiAddress, Perbill, Permill,
};
use sp_version::RuntimeVersion;

// Local module imports
use super::{
	scale_fee, AccountId, AssetId, Aura, Balance, Balances, Block, BlockNumber, Hash,
	MultiBlockMigrations, Nonce, OriginCaller, PalletInfo, Preimage, Runtime, RuntimeCall,
	RuntimeEvent, RuntimeFreezeReason, RuntimeHoldReason, RuntimeOrigin, RuntimeTask, Scheduler,
	SessionKeys, System, Timestamp, ValidatorSet, Vesting, Wormhole, ZkTree, DAYS,
	EXISTENTIAL_DEPOSIT, FEE_SCALE_DEN, FEE_SCALE_NUM, MAX_SUPPLY, TARGET_BLOCK_TIME_MS, UNIT,
	VERSION,
};

const NORMAL_DISPATCH_RATIO: Perbill = Perbill::from_percent(75);

parameter_types! {
	pub const BlockHashCount: BlockNumber = 4096;
	pub const Version: RuntimeVersion = VERSION;

	/// Block weight limits for the runtime.
	///
	/// - `ref_time`: 6 seconds of compute (with 12 second block time, this leaves headroom)
	/// - `proof_size`: Set to u64::MAX (uncapped) - this is intentional for a solo PoW chain
	///   where stateless validation and PoV limits don't apply.
	///
	/// See "Proof Size Design Rationale" in the Transaction Fee Structure section below
	/// for detailed explanation of why proof_size is uncapped and when to revisit this.
	pub RuntimeBlockWeights: BlockWeights = BlockWeights::with_sensible_defaults(
		Weight::from_parts(6u64 * WEIGHT_REF_TIME_PER_SECOND, u64::MAX),
		NORMAL_DISPATCH_RATIO,
	);
	/// Maximum block length (5 MB).
	///
	/// Estimated network transfer times:
	/// - Download: 100 Mbps link ~600ms, 1 Gbps link ~200ms
	/// - Upload: 10 Mbps link ~4.1s, 100 Mbps link ~500ms
	pub RuntimeBlockLength: BlockLength = BlockLength::max_with_normal_ratio(5 * 1024 * 1024, NORMAL_DISPATCH_RATIO);
	pub const SS58Prefix: u8 = 189;
}

/// The default types are being injected by [`derive_impl`](`frame_support::derive_impl`) from
/// [`SoloChainDefaultConfig`](`struct@frame_system::config_preludes::SolochainDefaultConfig`),
/// but overridden as needed.
#[derive_impl(frame_system::config_preludes::SolochainDefaultConfig)]
impl frame_system::Config for Runtime {
	/// The block type for the runtime.
	type Block = Block;
	/// Block & extrinsics weights: base values and limits.
	type BlockWeights = RuntimeBlockWeights;
	/// The maximum length of a block (in bytes).
	type BlockLength = RuntimeBlockLength;
	/// The identifier used to distinguish between accounts.
	type AccountId = AccountId;

	type Lookup = sp_runtime::traits::AccountIdLookup<Self::AccountId, ()>;
	/// The type for storing how many extrinsics an account has signed.
	type Nonce = Nonce;
	/// The type for hashing blocks and tries.
	type Hash = Hash;
	/// The hashing algorithm used for state trie and extrinsics root.
	/// This matches the `StateHash` parameter in qp_header::Header.
	type Hashing = BlakeTwo256;
	/// Maximum number of block number to block hash mappings to keep (oldest pruned first).
	type BlockHashCount = BlockHashCount;
	/// The weight of database operations that the runtime can invoke.
	///
	/// Priced for ParityDb, the node's default backend. A node still on RocksDB imports
	/// DB-heavy blocks slower than their weight claims and should migrate (see README,
	/// "Database Backend").
	type DbWeight = ParityDbWeight;
	/// Version of the runtime.
	type Version = Version;
	/// The data to be stored in an account.
	type AccountData = pallet_balances::AccountData<Balance>;
	/// This is used as an identifier of the chain. 42 is the generic substrate prefix.
	type SS58Prefix = SS58Prefix;
	type MaxConsumers = ConstU32<16>;
	/// `authorize_upgrade` accepts Root (the normal tech-referenda track) or the
	/// fast-upgrade track's `FastUpgrade` origin. `set_code` and
	/// `authorize_upgrade_without_checks` remain Root-only.
	type AuthorizeUpgradeOrigin = EitherOfDiverse<EnsureRoot<AccountId>, FastUpgrade>;
	/// Drives multi-block migrations: `Executive` steps it from `on_initialize` / `on_poll`
	/// and withholds non-inherent extrinsics while one is ongoing; `set_code` is refused
	/// until it finishes.
	type MultiBlockMigrator = MultiBlockMigrations;
}

impl pallet_custom_origins::Config for Runtime {}

parameter_types! {
	/// Per-block weight budget for multi-block migration steps. Blocks that run a step
	/// carry only inherents, so most of the block is available.
	pub MbmServiceWeight: Weight = Perbill::from_percent(80) * RuntimeBlockWeights::get().max_block;
}

impl pallet_migrations::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	/// Multi-block migrations to run on upgrade. Append in release PRs; remove once the
	/// `Cursor` is `None` again on-chain (`Historic` keeps completed ones from re-running).
	#[cfg(not(feature = "runtime-benchmarks"))]
	type Migrations = ();
	// Benchmarks need mocked migrations to guarantee that they succeed.
	#[cfg(feature = "runtime-benchmarks")]
	type Migrations = pallet_migrations::mock_helpers::MockedMigrations;
	type CursorMaxLen = ConstU32<65_536>;
	type IdentifierMaxLen = ConstU32<256>;
	type MigrationStatusHandler = ();
	type FailedMigrationHandler = frame_support::migrations::FreezeChainOnFailedMigration;
	type MaxServiceWeight = MbmServiceWeight;
	type WeightInfo = crate::weights::pallet_migrations::WeightInfo<Runtime>;
}

parameter_types! {
	pub const MiningUnit: Balance = UNIT;
}

impl pallet_mining_rewards::Config for Runtime {
	type Currency = Balances;
	type AssetId = AssetId;
	type ProofRecorder = Wormhole;
	type WeightInfo = crate::weights::pallet_mining_rewards::WeightInfo<Runtime>;
	type MaxSupply = ConstU128<{ MAX_SUPPLY }>;
	// Basalt has no block reward. The whole 21M is allocated at genesis (60 / 20 /
	// 10 / 10), so there is nothing left to emit and minting per block would only
	// dilute the free-claim pool's recipients.
	//
	// The pallet computes `total_reward = remaining_supply / EmissionDivisor`, so
	// any divisor above the largest possible `remaining_supply` (4.2e18) yields
	// exactly zero every block. `u128::MAX` is used instead of a magic number so
	// the intent reads as "divide by everything": no arithmetic can make this
	// non-zero, and `mint_reward` returns early on a zero amount, so the hook is a
	// no-op rather than a failing mint.
	//
	// 出块人的收入分两条线，互不干扰：
	//
	//   1. 手续费 → 领取池。收费时手续费被销毁，`on_finalize` 按原额铸回领取池
	//      账户，净效果是「付款人 → 空投池」，总量不变。用的人越多，池子越厚。
	//   2. 出块津贴 → 作者。从生态池按块转固定 0.2 BSLT，与用量无关，可预测；
	//      池子见底后自动降级为 0，不 panic。
	//
	// 之所以不把手续费直接给作者：启动期几乎没人用链，手续费接近 0，作者仍然
	// 养不活节点；而固定津贴能让「跑节点」在零用户时也成立，等用量上来了，池子
	// 靠手续费自己长回来。
	type EmissionDivisor = ConstU128<{ u128::MAX }>;
	type MintingAccount = MintingAccount;
	type Unit = MiningUnit;
	type ClaimPool = ClaimPoolAccount;
	type EcosystemReserve = EcosystemReserveAccount;
	type AuthorStipendDivisor = AuthorStipendDivisor;
	type BlockAuthor = AuthorshipBlockAuthor;
}

/// 出块人来源：`pallet_authorship`。
///
/// Aura 的 seal 只带作者索引，`FindAccountFromAuthorIndex<Self, Aura>` 把它映射成
/// session 里的验证人账户，`on_initialize` 时写进 `Authorship::author()`。
/// 旧代码从 QPoW 的 pre-runtime digest 里提作者，切到 Aura 后那里永远是空的，
/// 手续费因此一直堆在 `CollectedFees` 里发不出去。
pub struct AuthorshipBlockAuthor;
impl Get<Option<AccountId>> for AuthorshipBlockAuthor {
	fn get() -> Option<AccountId> {
		pallet_authorship::Pallet::<Runtime>::author()
	}
}

parameter_types! {
	/// 手续费回流目的地：领取池（`bslt/clm` 派生账户）。
	pub ClaimPoolAccount: AccountId = FreeClaimPalletId::get().into_account_truncating();
	/// 出块津贴资金来源：生态池。
	///
	/// 与 genesis 里 `ECOSYSTEM_RESERVE_ACCOUNT` 是同一个地址；`basalt_config_genesis`
	/// 会在建链时校验两者一致，避免改了 genesis 忘了改这里。
	pub EcosystemReserveAccount: AccountId = AccountId::new([
		0x91, 0x53, 0xf6, 0x48, 0xfb, 0x25, 0x99, 0x0a, 0x46, 0xfa, 0x55, 0x7a, 0x62, 0x8e, 0xe4,
		0x37, 0x59, 0x03, 0xb4, 0xb8, 0x28, 0x82, 0xae, 0x8e, 0x4e, 0x64, 0xa3, 0x11, 0xca, 0xac,
		0xf2, 0xab,
	]);
	/// 每块津贴 = 生态池余额 / 该除数。
	///
	/// 取 11_376_625：半衰期 = ln2 × 除数 ≈ 7.884M 块 = **正好 3.0 年**
	/// （12 秒一块，7200 块/天）。即：
	///   现在   2.1M 池 → 每块 0.1846 BSLT（约 1,329 BSLT/天）
	///   3 年后 1.05M 池 → 每块 0.092
	///   6 年后 525k  池 → 每块 0.046
	///   10 年后 214k 池 → 每块 0.019
	///
	/// **永远不会归零**——这是和「固定 0.2/块发 4 年然后断崖」的关键区别。
	/// 同时手续费会随着用量增长逐步接手：当某块手续费超过津贴目标时，生态池
	/// 一分不用掏，超出的部分还会回流领取池。
	///
	/// 注意单位：1 BSLT = 1e12 planck。
	pub const AuthorStipendDivisor: Balance = 11_376_625;
}

parameter_types! {
	/// Target block time ms
	pub const TargetBlockTime: u64 = TARGET_BLOCK_TIME_MS;
	pub const TimestampBucketSize: u64 = 2 * TARGET_BLOCK_TIME_MS; // Nyquist frequency
}

parameter_types! {
	/// Canonical minting account for native token operations (mining rewards, wormhole exits).
	/// Used as the `from` address in TransferProofs when native tokens are minted.
	/// This is a well-known sentinel address, not a real account.
	pub const MintingAccount: AccountId = AccountId::new([1u8; 32]);
}

type Moment = u64;

parameter_types! {
	pub const MinimumPeriod: u64 = 100;
}

impl pallet_timestamp::Config for Runtime {
	/// A timestamp: milliseconds since the unix epoch.
	type Moment = Moment;
	type OnTimestampSet = Vesting;
	type MinimumPeriod = MinimumPeriod;
	type WeightInfo = crate::weights::pallet_timestamp::WeightInfo<Runtime>;
}

// ---------------------------------------------------------------------------
// PQ-IF 共识：轮转出块（Aura）+ 2/3 门限即时最终性（GRANDPA）
//
// 设计取舍（详见 research/btc/E-无挖矿共识方案.md）：
// - 出块权来自「身份 + 时间」而非算力：验证人按槽位轮转，无需挖矿。
// - 最终性来自 2/3 门限签名：签名集齐即最终，任何算力都无法回滚已最终化的块。
// - 共识签名暂用 sr25519 / ed25519，交易签名仍是 Dilithium（抗量子）。
//   这样资产安全先落地，共识层的抗量子替换（E 文档阶段 4）可以后置。
// ---------------------------------------------------------------------------

parameter_types! {
	/// Aura 槽位时长，单位毫秒。与出块间隔保持一致。
	pub const SlotDuration: u64 = TARGET_BLOCK_TIME_MS;
	/// 验证人集合轮换周期（块）。600 块 × 12 秒 ≈ 2 小时。
	pub const SessionPeriod: BlockNumber = 600;
	pub const SessionOffset: BlockNumber = 0;
}

impl pallet_aura::Config for Runtime {
	type AuthorityId = AuraId;
	type MaxAuthorities = ConstU32<32>;
	type DisabledValidators = ();
	type AllowMultipleBlocksPerSlot = ConstBool<false>;
	type SlotDuration = SlotDuration;
}

impl pallet_grandpa::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type WeightInfo = ();
	type MaxAuthorities = ConstU32<32>;
	type MaxNominators = ConstU32<0>;
	type MaxSetIdSessionEntries = ConstU64<0>;
	type KeyOwnerProof = sp_session::MembershipProof;
	// 不做 equivocation 上报。`()` 是 sp-staking 提供的 no-op 实现
	// （sp-staking/src/offence.rs:230），避免引入 pallet_session::historical
	// 与完整 offence 子系统。
	type EquivocationReportSystem = ();
}

impl pallet_authorship::Config for Runtime {
	type FindAuthor = pallet_session::FindAccountFromAuthorIndex<Self, Aura>;
	// 不用 `(Grandpa,)`：pallet-grandpa 45.0.0 没有实现 `EventHandler` trait。
	// `()` 是标准空实现，作者变更时不做额外动作。
	type EventHandler = ();
}

impl pallet_session::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type ValidatorId = AccountId;
	type ValidatorIdOf = sp_runtime::traits::ConvertInto;
	type ShouldEndSession = pallet_session::PeriodicSessions<SessionPeriod, SessionOffset>;
	type NextSessionRotation = pallet_session::PeriodicSessions<SessionPeriod, SessionOffset>;
	// 无 staking：验证人集合由 `ValidatorSet` 管理，不再用 no-op 的 `()`。
	//
	// `()` 的 `new_session` 永远返回 None，等于把创世写死的名单锁死 —— 加一个
	// 验证人就得重出创世（硬分叉）。`ValidatorSet` 把「下一届名单」放进存储，
	// 由 `ValidatorSet.set_validators`（Root = 技术委员会公投通过）写入，
	// 在下一个 session 边界（`SessionPeriod` = 600 块 = 2 小时）生效。
	type SessionManager = ValidatorSet;
	type SessionHandler = <SessionKeys as sp_runtime::traits::OpaqueKeys>::KeyTypeIdProviders;
	type Keys = SessionKeys;
	// `()` 实现了 `DisablingStrategy`（pallet-session/src/disabling.rs:41）：
	// 不自动禁用掉线验证人。需要时换成 UpToLimitDisablingStrategy。
	type DisablingStrategy = ();
	type WeightInfo = ();
	// 设置 session key 时的押金。设为 0 以降低验证人加入门槛。
	type Currency = Balances;
	type KeyDeposit = ConstU128<0>;
}

impl pallet_validator_set::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	// 必须 <= `pallet_aura::MaxAuthorities` 与 `pallet_grandpa::MaxAuthorities`
	// （都是 32），否则这里放行的名单会在下游被截断或拒绝。
	type MaxValidators = ConstU32<32>;
	// Root = 技术委员会公投通过。`TechCollectiveTracksInfo::track_for` 只接受
	// `Root` 和 `CustomOrigin::FastUpgrade`，而 `SubmitOrigin` 只接受现任委员会
	// 成员 —— 所以签名的普通账户拿不到 Root，这条链上没有「管理员密钥」。
	type UpdateOrigin = EnsureRoot<AccountId>;
	type WeightInfo = pallet_validator_set::weights::SubstrateWeight<Runtime>;
	#[cfg(feature = "runtime-benchmarks")]
	type BenchmarkHelper = ValidatorSetBenchmarkHelper;
}

/// 仅 benchmark 用：给验证人账户登记一份会话密钥（写 `pallet_session::NextKeys`）。
///
/// `set_validators` 要求名单里每个账户都已登记 keys；pallet 不知道 `SessionKeys`
/// 怎么构造，所以这一步由 runtime 代劳。生产编译里不存在。
#[cfg(feature = "runtime-benchmarks")]
pub struct ValidatorSetBenchmarkHelper;

#[cfg(feature = "runtime-benchmarks")]
impl pallet_validator_set::BenchmarkHelper<AccountId> for ValidatorSetBenchmarkHelper {
	fn register_keys(who: &AccountId, seed: u8) {
		use sp_core::Pair as _;
		let aura = sp_core::sr25519::Pair::from_seed(&[seed; 32]);
		let grandpa = sp_core::ed25519::Pair::from_seed(&[seed.wrapping_add(101); 32]);
		let keys = SessionKeys { aura: aura.public().into(), grandpa: grandpa.public().into() };
		pallet_session::NextKeys::<Runtime>::insert(who, keys);
	}
}

parameter_types! {
	pub const ExistentialDeposit: Balance = EXISTENTIAL_DEPOSIT;
}

impl pallet_balances::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeHoldReason = RuntimeHoldReason;
	type RuntimeFreezeReason = RuntimeFreezeReason;
	type WeightInfo = crate::weights::pallet_balances::WeightInfo<Runtime>;
	/// The type for recording an account's balance.
	type Balance = Balance;
	type DustRemoval = ();
	type ExistentialDeposit = ExistentialDeposit;
	type AccountStore = System;
	type ReserveIdentifier = [u8; 8];
	type FreezeIdentifier = RuntimeFreezeReason;
	type MaxLocks = ConstU32<50>;
	type MaxReserves = ();
	type MaxFreezes = VariantCountOf<RuntimeFreezeReason>;
	type DoneSlashHandler = ();
}

// ---------------------------------------------------------------------------
// pallet-assets (Basalt 索引 17)
//
// 这是生态的地基：任何第三方代币、桥接进来的 USDT、桥发行的包装资产，都落在这里。
// 与 Polkadot Asset Hub 完全同构——AssetId 就是 u32 整数，USDT 在 Asset Hub 上是 1984。
//
// 关键取舍：
//   - CreateOrigin 用 EnsureSigned，即"任何付得起押金的人都能发币"。
//     这是有意的：生态要长，发币必须无许可。想改成白名单，换成 EnsureRoot 即可。
//   - Freezer / Holder / CallbackHandle 全用 `()`。
//     这三个 hook 在 pallet-assets 内部（src/types.rs:232 / 275）都有 `()` 实现，
//     不依赖 pallet-assets-holder（那个 crate 要求 frame-support ^48.1.0，装不进来）。
// ---------------------------------------------------------------------------
parameter_types! {
	/// 代币名称/符号最大长度。
	pub const AssetsStringLimit: u32 = 50;
	/// 创建一个新资产的押金：10 BSLT。
	/// 这个数字不能太低，否则垃圾代币会淹没索引器和钱包；也不能太高，否则小团队发不起。
	pub const AssetsAssetDeposit: Balance = 10 * UNIT;
	/// 非 provider 的资产账户押金：0.001 BSLT（等于 ED，几乎免费）。
	pub const AssetsAccountDeposit: Balance = MILLI_UNIT;
	/// 元数据基础押金：0.01 BSLT。
	pub const AssetsMetadataDepositBase: Balance = 10 * MILLI_UNIT;
	/// 元数据每字节押金：0.0001 BSLT。
	pub const AssetsMetadataDepositPerByte: Balance = MILLI_UNIT / 10;
	/// 创建一个授权（approve）的押金：0.001 BSLT。
	pub const AssetsApprovalDeposit: Balance = MILLI_UNIT;
}

impl pallet_assets::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type Balance = Balance;
	type RemoveItemsLimit = ConstU32<1000>;
	type AssetId = AssetId;
	/// 直接用 u32。Asset Hub 用 `Compact<u32>` 省字节，但那样要多一层类型转换，
	/// 而我们单笔交易的大头是签名（7 KB），省这 2 字节没有意义。
	type AssetIdParameter = AssetId;
	type ReserveData = ();
	type Currency = Balances;
	/// 无许可发币：任何签名账户都能创建资产（押金 10 BSLT，销毁时退还）。
	type CreateOrigin = AsEnsureOriginWithArg<frame_system::EnsureSigned<AccountId>>;
	/// 强制创建/销毁、改特权属性的 origin：Root（走公投）。
	type ForceOrigin = EnsureRoot<AccountId>;
	type AssetDeposit = AssetsAssetDeposit;
	type AssetAccountDeposit = AssetsAccountDeposit;
	type MetadataDepositBase = AssetsMetadataDepositBase;
	type MetadataDepositPerByte = AssetsMetadataDepositPerByte;
	type ApprovalDeposit = AssetsApprovalDeposit;
	type StringLimit = AssetsStringLimit;
	type Freezer = ();
	type Holder = ();
	type Extra = ();
	/// `NextAssetId` 的自增回调。
	///
	/// 只设 genesis 的 `next_asset_id` 而不配这个回调，`create` 会校验
	/// `id == next_asset_id` 但**永远不自增**——结果是只能创建 `id == 1`
	/// 的那一个资产，第二个起全部报 `BadAssetId`，比不设还糟。
	/// `AutoIncAssetId` 在每次创建成功后把 `NextAssetId` 加一（`u32`
	/// 实现了 `Incrementable`）。
	type CallbackHandle = pallet_assets::AutoIncAssetId<Runtime>;
	type WeightInfo = pallet_assets::weights::SubstrateWeight<Runtime>;
}

impl pallet_preimage::Config for Runtime {
	type WeightInfo = crate::weights::pallet_preimage::WeightInfo<Runtime>;
	type RuntimeEvent = RuntimeEvent;
	type Currency = Balances;
	type ManagerOrigin = EnsureRoot<AccountId>;
	type Consideration = PreimageDeposit;
}

parameter_types! {
	// Maximum number of referenda queued for deciding on a single track (`MaxQueued`).
	pub const ReferendumMaxProposals: u32 = 100;
	// Global cap on `Ongoing` referenda, enforced at submission. `MaxQueued` only bounds the
	// per-track deciding queue: without this cap, submissions that never receive a decision
	// deposit would accumulate without limit until the 45-day undeciding timeout, each one
	// consuming referendum storage and a scheduler agenda slot for its timeout alarm. Must be
	// at least `MaxQueued` + total `max_deciding` + 1 (checked by the pallet's
	// `integrity_test`; benchmarks fill a track's queue and deciding slots completely).
	pub const MaxActiveReferenda: u32 = 128;
	// Per-account bound on ongoing referenda. `MaxActiveReferenda` is a shared resource and
	// `SubmitOrigin` is members-only, so without this cap a single member could fill all
	// 128 slots with refundable-deposit referenda and freeze the chain's only governance
	// lane — including the referendum needed to remove them — for the 45-day
	// `UndecidingTimeout`, renewably. With at most `MaxMemberCount` (13) members at 8 slots
	// each (104 < 128), the global bound is unreachable even if every member colludes, and
	// 8 concurrent proposals per member is ample headroom for real use.
	pub const MaxActiveReferendaPerAccount: u32 = 8;
	// Max encoded length of a Lookup proposal. `submit` requests the preimage so `unnote`
	// cannot delete it before enactment — which also lets the noter reclaim the preimage
	// deposit while the bytes stay pinned. Cap the blob so that (a) `MaxActive` × size
	// cannot approach hundreds of MiB of deposit-free state, and (b) the preimage deposit
	// for a max-sized blob (0.1 UNIT + 0.0001 UNIT/byte ≈ 0.51 UNIT) stays under the
	// 1 UNIT submission deposit, so the held bytes remain collateralized even after
	// `unnote`. 4 KiB is ample for any tech-collective call (a runtime-upgrade
	// authorization is a few dozen bytes); together with the decision deposit it keeps a
	// tech referendum affordable from the 3 UNIT mainnet genesis seed.
	pub const MaxReferendaProposalSize: u32 = 4 * 1024;
	// Submission deposit for referenda
	pub const ReferendumSubmissionDeposit: Balance = scale_fee(UNIT);
	// Undeciding timeout (45 days): a submitted referendum that is NOT in the track queue —
	// e.g. one that never received a decision deposit — is rejected as TimedOut after this
	// long. Referenda that ARE queued for deciding are exempt: the timeout check
	// (pallets/referenda/src/lib.rs, `service_referendum`) is gated on `!status.in_queue`,
	// so a queued referendum that simply never gets a free deciding slot is NOT timed out.
	pub const UndecidingTimeout: BlockNumber = 45 * DAYS;
	pub const AlarmInterval: BlockNumber = 1;
}

parameter_types! {
	pub const MinRankOfClassDelta: u16 = 0;
	pub const MaxMemberCount: u32 = 13;
}
impl pallet_ranked_collective::Config for Runtime {
	type WeightInfo = pallet_ranked_collective::weights::SubstrateWeight<Runtime>;
	type RuntimeEvent = RuntimeEvent;
	// #91267: membership changes go through Root only (i.e. a passed TechReferenda vote), so no
	// single member can unilaterally add/remove others or stuff the collective. Root operates at
	// rank 0, matching the flat collective. Removals are additionally gated on the
	// MIN_TECH_COLLECTIVE_MEMBERS floor: shrinking below it would collapse the tech-referenda
	// vote thresholds or (at zero members) deadlock the lane entirely.
	type AddOrigin = EnsureRootWithSuccess<AccountId, ConstU16<0>>;
	type RemoveOrigin = EnsureRootRemoveKeepsMemberFloor;
	type PromoteOrigin = NeverEnsureOrigin<u16>;
	type DemoteOrigin = NeverEnsureOrigin<u16>;
	type ExchangeOrigin = NeverEnsureOrigin<u16>;
	type Polls = pallet_referenda::Pallet<Runtime, TechReferendaInstance>;
	type MinRankOfClass = MinRankOfClassConverter<MinRankOfClassDelta>;
	type MemberSwappedHandler = ();
	type VoteWeight = Linear;
	type MaxMemberCount = GlobalMaxMembers<MaxMemberCount>;

	#[cfg(feature = "runtime-benchmarks")]
	type BenchmarkSetup = ();
}

pub type TechReferendaInstance = pallet_referenda::Instance1;

impl pallet_referenda::Config<TechReferendaInstance> for Runtime {
	/// The type of call dispatched by referenda upon approval and execution.
	type RuntimeCall = RuntimeCall;
	type RuntimeEvent = RuntimeEvent;
	/// Provides weights for the pallet operations to properly charge transaction fees.
	type WeightInfo = pallet_referenda::weights::SubstrateWeight<Runtime>;
	/// The scheduler pallet used to delay execution of successful referenda.
	type Scheduler = Scheduler;
	/// The currency mechanism used for handling deposits and voting.
	type Currency = Balances;
	/// The origin allowed to submit referenda - in this case any signed account.
	type SubmitOrigin = RootOrMemberForTechReferendaOrigin;
	/// The privileged origin allowed to cancel an ongoing referendum - only root can do this.
	type CancelOrigin = EnsureRoot<AccountId>;
	/// The privileged origin allowed to kill a referendum that's not passing - only root can do
	/// this.
	type KillOrigin = EnsureRoot<AccountId>;
	/// Destination for slashed deposits when a referendum is cancelled or killed.
	/// Leaving () here, will burn all slashed deposits. It's possible to use here the same idea
	/// as we have for TransactionFees (OnUnbalanced) - with this it should be possible to
	/// do something more sophisticated with this.
	type Slash = (); // Will discard any slashed deposits
	/// The voting mechanism used to collect votes and determine how they're counted.
	/// Connected to the conviction voting pallet to allow conviction-weighted votes.
	type Votes = pallet_ranked_collective::Votes;
	/// The method to tally votes and determine referendum outcome.
	/// Uses conviction voting's tally system with a maximum turnout threshold.
	type Tally = pallet_ranked_collective::TallyOf<Runtime>;
	/// The deposit required to submit a referendum proposal.
	type SubmissionDeposit = ReferendumSubmissionDeposit;
	/// Maximum number of referenda that can be queued for deciding on the track.
	type MaxQueued = ReferendumMaxProposals;
	/// Global admission bound on `Ongoing` referenda, enforced in `submit`.
	type MaxActive = MaxActiveReferenda;
	/// Per-submitter admission bound, so no member coalition can exhaust `MaxActive`.
	type MaxActivePerAccount = MaxActiveReferendaPerAccount;
	/// Max Lookup proposal size; keeps requested-but-unnoted preimages collateralized.
	type MaxProposalSize = MaxReferendaProposalSize;
	/// Time period after which an undecided referendum will be automatically rejected.
	type UndecidingTimeout = UndecidingTimeout;
	/// The frequency at which the pallet checks for expired or ready-to-timeout referenda.
	type AlarmInterval = AlarmInterval;
	/// Defines the different referendum tracks (categories with distinct parameters).
	type Tracks = TechCollectiveTracksInfo;
	/// The pallet used to store preimages (detailed proposal content) for referenda.
	type Preimages = Preimage;
	/// Blocknumber provider
	type BlockNumberProvider = System;
}

parameter_types! {
	// Maximum weight for scheduled calls (80% of the block's maximum weight)
	pub MaximumSchedulerWeight: Weight = Perbill::from_percent(80) * RuntimeBlockWeights::get().max_block;
	// Maximum number of scheduled calls per block
	pub const MaxScheduledPerBlock: u32 = 50;
}

impl pallet_scheduler::Config for Runtime {
	type RuntimeOrigin = RuntimeOrigin;
	type PalletsOrigin = OriginCaller;
	type RuntimeCall = RuntimeCall;
	type MaximumWeight = MaximumSchedulerWeight;
	type ScheduleOrigin = EnsureRoot<AccountId>;
	type MaxScheduledPerBlock = MaxScheduledPerBlock;
	type WeightInfo = crate::weights::pallet_scheduler::WeightInfo<Runtime>;
	type OriginPrivilegeCmp = frame_support::traits::EqualPrivilegeOnly;
	type Preimages = Preimage;
	type TimeProvider = Timestamp;
	type Moment = u64;
	type TimestampBucketSize = TimestampBucketSize;
}

// ============================================================================
// Transaction Fee Structure
// ============================================================================
//
// This is a solo Proof of Work chain (not a parachain), so Proof of Validity (PoV)
// size limits do not apply - we don't submit proofs to any relay chain.
//
// Fee Structure:
// - **Compute (ref_time):** 1 balance unit per unit of ref_time
//   - 1 second of compute ≈ 1 UNIT (since WEIGHT_REF_TIME_PER_SECOND = 10^12)
//   - Uses `ScaledIdentityFee`: direct 1:1 mapping × `FEE_SCALE`
//
// - **Extrinsic Length:** 1 UNIT per megabyte (LENGTH_FEE_MULTIPLIER = 10^6)
//   - This brings storage/bandwidth costs in line with compute costs
//   - A 5 MB block (max size) costs ~5 UNIT in length fees
//   - A typical 500-byte transfer costs ~0.0005 UNIT in length fees
//   - Uses `LengthToFeeMultiplier` with 10^6 coefficient
//
// - **Proof Size:** Not enforced or charged
//   - Block weight limit uses u64::MAX for proof_size component
//   - WeightToFee only considers ref_time, not proof_size
//
// Fee Destination:
// - 100% of transaction fees go to the block miner
// - Block rewards go 100% to the miner (quantized to the wormhole leaf quantum; any sub-quantum
//   remainder stays in CollectedFees for the next miner)
//
// Spam Prevention:
// - Existential deposit: 0.001 UNIT
// - Various pallet-specific deposits (multisig, governance, etc.)
// - Miners can reject transactions below their minimum fee threshold
//
// ============================================================================
// Proof Size Design Rationale
// ============================================================================
//
// **Why proof_size is set to u64::MAX and not priced:**
//
// In Substrate's two-dimensional weight system, `proof_size` represents the amount of
// state witness data required for stateless validation. This is critical for parachains
// where validators must re-execute blocks using only the PoV (Proof of Validity) blob,
// which has strict size limits imposed by the relay chain.
//
// For this solo PoW chain, proof_size constraints are intentionally disabled because:
//
// 1. **No relay chain constraints:** Unlike parachains, solo chains have no external entity
//    imposing PoV size limits. Validators have full state access.
//
// 2. **Full nodes validate blocks:** All validators maintain complete state, so they don't need
//    witnesses to re-execute transactions.
//
// 3. **ref_time provides sufficient protection:** Compute-bound benchmarking (ref_time) naturally
//    correlates with state access patterns. Heavy state reads/writes increase ref_time, providing
//    indirect protection against state-heavy transactions.
//
// 4. **Block length limits storage abuse:** The 5 MB block size limit caps the amount of data that
//    can be included per block, preventing bandwidth-based attacks.
//
// **When to revisit this decision:**
//
// This design should be reconsidered if the chain adopts features where proof/witness
// size becomes a meaningful resource constraint:
//
// - **Light client support:** Light clients verify blocks using state proofs. Large witnesses
//   increase sync times and bandwidth requirements for light clients.
//
// - **Cross-chain bridges:** Bridge protocols often require merkle proofs of state. Unbounded proof
//   sizes could make bridge operations expensive or impractical.
//
// - **Stateless validation:** If the chain moves toward stateless block validation (validators
//   don't keep full state), witness size becomes a critical resource.
//
// - **ZK proof generation:** If state proofs are used as inputs to ZK circuits, proof size directly
//   impacts prover time and memory requirements.
//
// To enable proof_size enforcement in the future:
// 1. Set a concrete proof_size limit in RuntimeBlockWeights (instead of u64::MAX)
// 2. Update WeightToFee to price both ref_time and proof_size dimensions
// 3. Ensure all pallet benchmarks accurately measure proof_size

/// Multiplier for converting extrinsic length (bytes) to fee.
/// At 10^6, this means 1 MB of data costs approximately 1 UNIT in fees,
/// bringing storage costs roughly in line with compute costs.
pub const LENGTH_FEE_MULTIPLIER: Balance = 1_000_000;

/// Converts extrinsic length to fee with a multiplier.
///
/// This implementation applies [`LENGTH_FEE_MULTIPLIER`] to the extrinsic length,
/// making 1 MB of extrinsic data cost approximately 1 UNIT in fees.
///
/// Fee comparison at different transaction sizes:
/// - 500 bytes (simple transfer): ~0.0005 UNIT
/// - 10 KB (complex call): ~0.01 UNIT
/// - 100 KB (batch operation): ~0.1 UNIT
/// - 1 MB (large payload): ~1 UNIT
/// - 5 MB (full block): ~5 UNIT
pub struct LengthToFeeMultiplier;

impl WeightToFeePolynomial for LengthToFeeMultiplier {
	type Balance = Balance;

	fn polynomial() -> WeightToFeeCoefficients<Self::Balance> {
		smallvec![fee_scaled_coeff(LENGTH_FEE_MULTIPLIER)]
	}
}

/// Degree-1 coefficient of `base × FEE_SCALE`, split into integer and fractional
/// parts so fractional scales (`FEE_SCALE_DEN > 1`) keep precision.
// modulo_one/identity_op fire only while FEE_SCALE is 1/1, where `% DEN` and
// `/ DEN` constant-fold to no-ops; the split is load-bearing for any other DEN.
#[allow(clippy::modulo_one, clippy::identity_op)]
fn fee_scaled_coeff(base: Balance) -> WeightToFeeCoefficient<Balance> {
	let num = base * FEE_SCALE_NUM;
	WeightToFeeCoefficient {
		degree: 1,
		negative: false,
		coeff_integer: num / FEE_SCALE_DEN,
		coeff_frac: Perbill::from_rational(num % FEE_SCALE_DEN, FEE_SCALE_DEN),
	}
}

/// `IdentityFee` (1 planck per ps of ref_time) scaled by `FEE_SCALE`. Applied by
/// `pallet_transaction_payment` to both the base fee and the weight fee, so the
/// dial moves them together.
pub struct ScaledIdentityFee;

impl WeightToFeePolynomial for ScaledIdentityFee {
	type Balance = Balance;

	fn polynomial() -> WeightToFeeCoefficients<Self::Balance> {
		smallvec![fee_scaled_coeff(1)]
	}
}

parameter_types! {
	pub FeeMultiplier: Multiplier = Multiplier::one();
}

impl pallet_transaction_payment::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	// Wraps `FungibleAdapter<Balances, TransactionFeesCollector>` and rejects
	// any non-zero tip from a high-security signer. Enforced here rather than
	// in the extension tuple so no `TxExtension` refactor can silently reopen
	// the tip channel.
	type OnChargeTransaction = crate::transaction_extensions::HighSecurityFungibleAdapter;
	/// Converts compute weight (ref_time) to fee. Identity (1:1) mapping scaled
	/// by `FEE_SCALE`, so 1 second of compute costs approximately `FEE_SCALE` UNIT.
	type WeightToFee = ScaledIdentityFee;
	/// Converts extrinsic length to fee. Uses 10^6 multiplier so 1 MB costs ~1 UNIT,
	/// bringing storage/bandwidth costs in line with compute costs.
	type LengthToFee = LengthToFeeMultiplier;
	type FeeMultiplierUpdate = ConstFeeMultiplier<FeeMultiplier>;
	type OperationalFeeMultiplier = ConstU8<5>;
	// Stock weights plus the two `HighSecurityAccounts` reads from the tip
	// policy and the `CollectedFees` read/write from `TransactionFeesCollector`.
	type WeightInfo = crate::transaction_extensions::PaymentWeightsWithTipPolicy;
}

impl pallet_utility::Config for Runtime {
	type RuntimeCall = RuntimeCall;
	type RuntimeEvent = RuntimeEvent;
	type WeightInfo = crate::weights::pallet_utility::WeightInfo<Runtime>;
	type HighSecurity = HighSecurityConfig;
}

parameter_types! {
	pub const ReversibleTransfersPalletIdValue: PalletId = PalletId(*b"rtpallet");
	pub const DefaultDelay: BlockNumberOrTimestamp<BlockNumber, Moment> = BlockNumberOrTimestamp::BlockNumber(DAYS);
	pub const MinDelayPeriodBlocks: BlockNumber = 2;
	pub const MaxPendingPerAccount: u32 = 16;
	/// Maximum leaf calls in a high-security `batch_all`. Deliberately its own
	/// constant rather than reusing `MaxPendingPerAccount`: a future bump of
	/// pending-transfer capacity must not silently widen the maximum fee
	/// surface of a single high-security extrinsic.
	pub const MaxHighSecurityBatchLen: u32 = 16;
	/// Rolling 24h cap on signed extrinsics from a high-security account.
	pub const MaxHighSecurityTxsPerWindow: u32 = 16;
	pub const HighSecurityTxWindowBlocks: BlockNumber = DAYS;
	/// Volume fee for reversed transactions from high-security accounts only (1% fee is burned)
	pub const HighSecurityVolumeFee: Permill = Permill::from_percent(1);
}

/// Max encoded bytes of a high-security signer's extrinsic; larger ones are rejected
/// before any fee is withdrawn, capping the length fee.
///
/// The largest legitimate one is a flat `batch_all` of [`MaxHighSecurityBatchLen`]
/// `schedule_transfer`s (~7.2 KiB Dilithium sig+pubkey + ~0.8 KiB call ≈ 8.1 KiB).
/// 10 KiB leaves headroom; revisit if that ceiling grows.
pub const MAX_HIGH_SECURITY_EXTRINSIC_LEN: u32 = 10 * 1024;

/// Max zero-tip inclusion fee of a high-security signer's extrinsic; costlier
/// ones are rejected before any fee is withdrawn.
///
/// Unlike the per-call shape rules (Id-only dest, flat batch, arity, the
/// length cap above), this bounds the fee itself, so a future whitelisted
/// call with an unforeseen length or weight surface cannot reopen the
/// fee-drain channel. Measured at the current `FEE_SCALE` (see
/// `high_security_fee_ceiling_admits_worst_case_legitimate_extrinsics`), the
/// costliest legitimate leaf call is `recover_funds` at ~4.5e9 planck (65
/// statically charged wormhole leaf reservations: 17 credits plus the
/// supply-bounded split surplus, mostly refunded post-dispatch), then `cancel`
/// at ~3.3e9 (49 reservations); the ceiling of 1e11 gives them 22x+ headroom.
/// A full 16-leaf `batch_all` of `recover_funds` is ~6.2e10 and of `cancel`
/// ~4.2e10: admitted, with 1.6x and 2.4x headroom. The ceiling caps the
/// worst-case drain at `MaxHighSecurityTxsPerWindow` × this per rolling day.
/// Deterministic: `FeeMultiplierUpdate` is a constant one. Scaled by
/// `FEE_SCALE` in lockstep with the fees it bounds, so the headroom is
/// scale-invariant.
pub const MAX_HIGH_SECURITY_INCLUSION_FEE: Balance = scale_fee(UNIT);

impl pallet_reversible_transfers::Config for Runtime {
	type AssetId = AssetId;
	type SchedulerOrigin = OriginCaller;
	type Scheduler = Scheduler;
	type BlockNumberProvider = System;
	type DefaultDelay = DefaultDelay;
	type MinDelayPeriodBlocks = MinDelayPeriodBlocks;
	type MinDelayPeriodMoment = TargetBlockTime;
	type PalletId = ReversibleTransfersPalletIdValue;
	type Preimages = Preimage;
	type WeightInfo = crate::weights::pallet_reversible_transfers::WeightInfo<Runtime>;
	type RuntimeHoldReason = RuntimeHoldReason;
	type Moment = Moment;
	type TimeProvider = Timestamp;
	type MaxPendingPerAccount = MaxPendingPerAccount;
	type MaxHighSecurityTxsPerWindow = MaxHighSecurityTxsPerWindow;
	type HighSecurityTxWindowBlocks = HighSecurityTxWindowBlocks;
	type VolumeFee = HighSecurityVolumeFee;
	type ProofRecorder = Wormhole;
}

parameter_types! {
	pub const TreasuryPalletId: PalletId = PalletId(*b"py/trsry");
}

impl pallet_treasury::Config for Runtime {
	type WeightInfo = crate::weights::pallet_treasury::WeightInfo<Runtime>;
}

parameter_types! {
	pub const VestingPalletId: PalletId = PalletId(*b"qvesting");
	/// Vesting payouts are rounded down to multiples of the wormhole leaf quantum
	/// (`SCALE_DOWN_FACTOR`): a sub-quantum transfer would be committed as a
	/// zero-value leaf, stranding funds paid to keyless beneficiaries.
	pub const VestingPayoutQuantum: Balance = pallet_wormhole::SCALE_DOWN_FACTOR;
}

/// The quantum above is anchored to the wormhole pallet's constant, but the value that
/// actually decides whether a leaf is non-zero is the ZK tree's. They are the same
/// number today; if they ever diverge, sub-quantum payouts would round to zero-value
/// leaves and strand funds on keyless beneficiaries.
const _: () = assert!(
	pallet_wormhole::SCALE_DOWN_FACTOR == pallet_zk_tree::tree::AMOUNT_SCALE_DOWN_FACTOR,
	"vesting payout quantum must match the ZK tree's leaf amount scale factor"
);

/// A ZK leaf commits its amount as a `u32` and is capped at
/// `pallet_zk_tree::tree::LEAF_AMOUNT_CAP`; the wormhole records a larger credit as
/// several leaves, at most `MAX_LEAVES_PER_CREDIT`. Nothing in the runtime bounds a
/// single credit below the cap — total issuance does: no credit can exceed the maximum
/// supply, so the supply must fit the leaf bound or a large credit would be clamped
/// into chunks above the cap, each committing a saturated (partly unexitable) amount.
const _: () = assert!(
	MAX_SUPPLY <=
		(pallet_zk_tree::tree::MAX_LEAVES_PER_CREDIT as Balance) *
			pallet_zk_tree::tree::LEAF_AMOUNT_CAP,
	"a single credit could exceed the ZK tree's leaves-per-credit bound"
);

/// The configured treasury account as an `Option` — unlike
/// `pallet_treasury::Pallet::account_id()`, this never panics on a chain whose
/// genesis omitted the treasury; vesting admin calls fail with an explicit error instead.
pub struct TreasuryAccountOption;
impl Get<Option<AccountId>> for TreasuryAccountOption {
	fn get() -> Option<AccountId> {
		pallet_treasury::Pallet::<Runtime>::treasury_account()
	}
}

/// `Signed(who)` where `who` is the configured treasury account.
///
/// The treasury is a multisig in real deployments; the multisig pallet dispatches
/// approved proposals as `RawOrigin::Signed(multisig_address)`, so a plain
/// signed-origin check covers it.
pub struct EnsureTreasury;
impl EnsureOrigin<RuntimeOrigin> for EnsureTreasury {
	type Success = AccountId;
	fn try_origin(o: RuntimeOrigin) -> Result<Self::Success, RuntimeOrigin> {
		match (o.clone().into(), pallet_treasury::Pallet::<Runtime>::treasury_account()) {
			(Ok(frame_system::RawOrigin::Signed(who)), Some(treasury)) if who == treasury =>
				Ok(who),
			_ => Err(o),
		}
	}
	#[cfg(feature = "runtime-benchmarks")]
	fn try_successful_origin() -> Result<RuntimeOrigin, ()> {
		pallet_treasury::Pallet::<Runtime>::treasury_account()
			.map(RuntimeOrigin::signed)
			.ok_or(())
	}
}

impl pallet_vesting::Config for Runtime {
	type Currency = Balances;
	type TimeProvider = Timestamp;
	type PalletId = VestingPalletId;
	type AdminOrigin = EitherOfDiverse<EnsureRoot<AccountId>, EnsureTreasury>;
	type TreasuryAccount = TreasuryAccountOption;
	type AssetId = AssetId;
	// The pallet records every transfer itself so Root calls enacted by the scheduler
	// (invisible to the event-scanning extension) still create ZK-tree leaves; the
	// extension skips pot-touching events to avoid double-recording signed paths.
	type ProofRecorder = Wormhole;
	type PayoutQuantum = VestingPayoutQuantum;
	type WeightInfo = crate::weights::pallet_vesting::WeightInfo<Runtime>;
}

// Multisig configuration
parameter_types! {
	pub const MultisigPalletId: PalletId = PalletId(*b"py/mltsg");
	pub const MaxSigners: u32 = 100;
	pub const MaxTotalProposalsInStorage: u32 = 200; // Max Active + Approved proposals per multisig
	pub const MaxCallSize: u32 = 10240; // 10KB
	pub const MultisigFee: Balance = scale_fee(30 * MILLI_UNIT); // 0.03 UNIT (non-refundable, burned)
	pub const ProposalDeposit: Balance = scale_fee(10 * MILLI_UNIT); // 0.01 UNIT (locked until cleanup)
	pub const ProposalFee: Balance = scale_fee(50 * MILLI_UNIT); // 0.05 UNIT (non-refundable)
	pub const SignerStepFactorParam: Permill = Permill::from_percent(1);
	pub const MaxExpiryDuration: BlockNumber = 100_800; // ~2 weeks at 12s blocks (14 days * 24h * 60m * 60s / 12s)
	// Maximum weight for inner calls executed via multisig: 1s of ref_time (a sixth
	// of the 6s block budget, leaving room for multisig bookkeeping and other
	// extrinsics) and 2.5 MiB of proof_size (uncharged today — the block's
	// proof_size limit is uncapped — but bounded here so a future switch to metered
	// proof_size cannot be saturated through multisig dispatch).
	pub MaxInnerCallWeight: Weight = Weight::from_parts(1_000_000_000_000, 2_621_440);
}

/// High-Security configuration wrapper for Runtime
///
/// This type alias delegates to `ReversibleTransfers` pallet for high-security checks
/// and adds RuntimeCall-specific whitelist validation.
///
/// Used by:
/// - Multisig pallet: validates calls in `propose()` extrinsic
/// - Transaction extensions: validates calls for high-security EOAs
///
/// Whitelist includes only delayed, reversible operations:
/// - `schedule_transfer`: delayed native transfer; dest must be `MultiAddress::Id` so a stolen key
///   cannot pad `MultiAddress::Raw` and exfiltrate via the length fee
/// - `cancel`: Cancel pending delayed transfer
/// - `recover_funds`: Guardian-initiated recovery
/// - `Utility::batch_all`: a flat, non-empty batch of at most [`MaxHighSecurityBatchLen`] leaf
///   calls, each of which must itself be whitelisted. Nested `batch_all` is rejected so a packed
///   wrapper cannot inflate the inclusion fee. The pallet still re-checks each child at dispatch so
///   a same-tx enrollment cannot smuggle a later drain.
///
/// `Vesting::claim` is not listed: it is permissionless, so a third party can
/// claim on behalf of a high-security beneficiary. The HS signer does not need
/// it, and leaving it on the list was only another no-op fee path.
///
/// The tip is not part of `RuntimeCall`. High-security signers are forced to a
/// zero tip by `transaction_extensions::HighSecurityFungibleAdapter` inside
/// `OnChargeTransaction`, which every fee path goes through.
/// Signed extrinsics from a high-security account are also capped at 16 per
/// rolling day by `ReversibleTransactionExtension` (see `HighSecurityTxQuota`),
/// and at [`MAX_HIGH_SECURITY_EXTRINSIC_LEN`] encoded bytes so the length fee
/// cannot be inflated through any variable-length field.
///
/// The quota keys on the outer signer, so a *single-key* high-security
/// guardian shares it with its own traffic and can be quota-locked out of
/// `cancel`/`recover_funds` for up to a day. Documented limitation: an
/// exemption for live guardian interventions would be farmable (enrollment
/// needs no guardian consent), and the recommended multisig guardian is
/// immune — its derived address never signs an extrinsic, so the quota never
/// applies to it, even when the multisig is itself high-security.
pub struct HighSecurityConfig;

impl HighSecurityConfig {
	/// Leaf whitelist: reversible-transfer calls only. `batch_all` is a wrapper
	/// and is never a valid child, so nesting cannot pad fees.
	/// `schedule_transfer` dest must be `MultiAddress::Id` so a stolen key
	/// cannot pad `Raw` and inflate the length fee.
	fn is_whitelisted_leaf(call: &RuntimeCall) -> bool {
		match call {
			RuntimeCall::ReversibleTransfers(
				pallet_reversible_transfers::Call::schedule_transfer { dest, .. },
			) => matches!(dest, MultiAddress::Id(_)),
			RuntimeCall::ReversibleTransfers(
				pallet_reversible_transfers::Call::cancel { .. } |
				pallet_reversible_transfers::Call::recover_funds { .. },
			) => true,
			_ => false,
		}
	}
}

impl qp_high_security::HighSecurityInspector<AccountId, RuntimeCall> for HighSecurityConfig {
	fn is_high_security(who: &AccountId) -> bool {
		// Delegate to reversible-transfers pallet
		pallet_reversible_transfers::Pallet::<Runtime>::is_high_security_account(who)
	}

	fn is_whitelisted(call: &RuntimeCall) -> bool {
		match call {
			RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) => {
				let n = calls.len() as u32;
				n > 0 &&
					n <= MaxHighSecurityBatchLen::get() &&
					calls.iter().all(Self::is_whitelisted_leaf)
			},
			_ => Self::is_whitelisted_leaf(call),
		}
	}

	fn guardian(who: &AccountId) -> Option<AccountId> {
		// Delegate to reversible-transfers pallet
		pallet_reversible_transfers::Pallet::<Runtime>::get_guardian(who)
	}
}

impl pallet_multisig::Config for Runtime {
	type RuntimeCall = RuntimeCall;
	type Currency = Balances;
	type MaxSigners = MaxSigners;
	type MaxTotalProposalsInStorage = MaxTotalProposalsInStorage;
	type MaxCallSize = MaxCallSize;
	type MultisigFee = MultisigFee;
	type ProposalDeposit = ProposalDeposit;
	type ProposalFee = ProposalFee;
	type SignerStepFactor = SignerStepFactorParam;
	type MaxExpiryDuration = MaxExpiryDuration;
	type MaxInnerCallWeight = MaxInnerCallWeight;
	type PalletId = MultisigPalletId;
	type WeightInfo = crate::weights::pallet_multisig::WeightInfo<Runtime>;
	type HighSecurity = HighSecurityConfig;
}

impl TryFrom<RuntimeCall> for pallet_balances::Call<Runtime> {
	type Error = ();
	fn try_from(call: RuntimeCall) -> Result<Self, Self::Error> {
		match call {
			RuntimeCall::Balances(c) => Ok(c),
			_ => Err(()),
		}
	}
}

parameter_types! {
	/// Volume fee rate in basis points (4 bps = 0.04%).
	/// Settlement ceil-rounds once per accepted private segment, then sums those
	/// fees across a public batch. Small segments therefore pay at least one
	/// quantum (0.01 QTC); larger segments pay the headline rate. There is no
	/// separate on-chain minimum exit amount.
	pub const VolumeFeeRateBps: u32 = 4;
	/// Proportion of volume fees to burn (50% burned, 50% to miner)
	pub const VolumeFeesBurnRate: Permill = Permill::from_percent(50);
	/// Half of the burn bucket on public-batch exits goes to the aggregator instead.
	pub const VolumeFeesAggregatorRate: Permill = Permill::from_percent(50);
}

impl pallet_wormhole::Config for Runtime {
	type NativeBalance = Balance;
	type Currency = Balances;
	type AssetId = AssetId;
	type AssetBalance = Balance;
	type TransferCount = u64;
	/// Use the same MintingAccount as mining-rewards for consistency.
	/// Both pallets mint native tokens and should use the same sentinel "from" address.
	type MintingAccount = MintingAccount;
	type VolumeFeeRateBps = VolumeFeeRateBps;
	type VolumeFeesBurnRate = VolumeFeesBurnRate;
	type VolumeFeesAggregatorRate = VolumeFeesAggregatorRate;
	type WormholeAccountId = AccountId32;
	type WeightInfo = crate::weights::pallet_wormhole::WeightInfo<Runtime>;
	type ZkTree = ZkTree;
}

impl pallet_zk_tree::Config for Runtime {
	type AssetId = AssetId;
	type Balance = Balance;
}

// ---------------------------------------------------------------------------
// Basalt: free-claim emission
// ---------------------------------------------------------------------------
//
// Genesis split of the 21M ceiling is 60 / 20 / 10 / 10, but the 20% block-reward
// tranche is switched off (see `EmissionDivisor` above), so the supply that will
// ever exist is 16.8M: 12.6M in the free pool, 2.1M team, 2.1M airdrop/ecosystem.
// The pool is drained by `pallet-freeclaim`, never by a privileged mint.
//
// Two tiers, one shared 24h cooldown per account:
//
//   base      `claim`           0.01 .. 0.05 BSLT   no gate at all, feeless
//   promoted  `claim_promoted`  needs a credit from the verifier
//
// Runway, with `MaxClaimsPerBlock = 50` (360_000 claims/day at 12s blocks) and an
// average payout of 0.03 (base only):
//
//   base only      360_000 * 0.03 =  10_800 BSLT/day -> ~3.2 years
//   80/20 mix                       ~223_200 BSLT/day -> ~57 days
//
// `MaxClaimsPerBlock` is the only bound here that does not depend on how many
// accounts an attacker controls. It was raised 2 -> 50 in spec158 so several
// users can claim within the same block (wallet retries on a full block).
parameter_types! {
	/// Account holding the unclaimed pool. Same 8-byte scheme as the other
	/// pallet accounts (`rtpallet`, `py/trsry`, `qvesting`, `py/mltsg`).
	pub const FreeClaimPalletId: PalletId = PalletId(*b"bslt/clm");
	/// One payout per account per day (7_200 blocks at 12s), both tiers.
	pub const FreeClaimCooldown: BlockNumber = DAYS;
	/// Base tier: 0.01 BSLT floor.
	pub const FreeClaimBaseMin: Balance = UNIT / 100;
	/// Base tier: 0.05 BSLT ceiling.
	pub const FreeClaimBaseMax: Balance = UNIT / 20;
	/// Promoted tier: 1 BSLT floor.
	pub const FreeClaimPromotedMin: Balance = UNIT;
	/// Promoted tier: 5 BSLT ceiling.
	pub const FreeClaimPromotedMax: Balance = 5 * UNIT;
	/// Per account, for the life of the chain. At the base tier's average this is
	/// ~24 years of daily claims, so it only ever binds on abuse.
	pub const FreeClaimLifetimeCap: Balance = 5_000 * UNIT;
	/// Chain-wide claims per block. See the runway table above.
	pub const FreeClaimMaxClaimsPerBlock: u32 = 50;
	/// A promotion credit is good for 24h, then it lapses on its own.
	pub const FreeClaimPromotionTtl: BlockNumber = DAYS;
	/// Off-chain verifier's key. **This is a hot key by design** — it signs
	/// `grant_promotion` after checking a tweet, so it lives on the verifier
	/// server. It is deliberately **not** the team reserve account: that one is a
	/// cold key and must never be loaded onto a networked machine.
	///
	/// 2026-12-11 替换：之前这里是一个**没有对应私钥**的地址
	/// （`0xc0920f97…a6d7` / `bakZhNtdxB1iX44kSKJHzFGuSPjNKE9Nf6qYc5Gnicj9kikYL`），
	/// 是上一轮硬编码进去的占位值，谁都没有它的钥，等于推广档（1–5 BSLT）
	/// 永远发不出去。现在换成 `key generate` 真实生成的 Dilithium 账户，
	/// 助记词离线保存在验证人手里（`.secrets/promotion.mnemonic`）。
	///
	/// ss58 (prefix 1338): `bajwQ9CvuiTSJ3oqm9G2Mi2jH531iwffKyskrknVJwgsAAki5`
	pub PromotionAuthority: AccountId = AccountId::new([
		0xa4, 0xe3, 0x34, 0x7b, 0x20, 0xe8, 0x3e, 0x07, 0xe3, 0x92, 0x0e, 0x7f, 0x9e, 0xea, 0xb2, 0xa6,
		0x8d, 0xb3, 0x60, 0x68, 0x64, 0x38, 0x37, 0x9f, 0x6e, 0x4e, 0x7e, 0x29, 0xce, 0xb3, 0xd9, 0xa3,
	]);
}

impl pallet_freeclaim::Config for Runtime {
	type Currency = Balances;
	type PoolPalletId = FreeClaimPalletId;
	type Cooldown = FreeClaimCooldown;
	type BaseClaimMin = FreeClaimBaseMin;
	type BaseClaimMax = FreeClaimBaseMax;
	type PromotedClaimMin = FreeClaimPromotedMin;
	type PromotedClaimMax = FreeClaimPromotedMax;
	type LifetimeCap = FreeClaimLifetimeCap;
	type MaxClaimsPerBlock = FreeClaimMaxClaimsPerBlock;
	type PromotionAuthority = PromotionAuthority;
	type PromotionCreditTtl = FreeClaimPromotionTtl;
	type WeightInfo = pallet_freeclaim::weights::SubstrateWeight<Runtime>;
}

// ---------------------------------------------------------------------------
// Basalt: LP token registry (pallet-assets, instance 1)
// ---------------------------------------------------------------------------
//
// `pallet-asset-conversion` mints an LP token per pool. Those tokens must not
// share an id space with user-issued assets, so they get their own instance —
// exactly how Polkadot Asset Hub separates `Assets` from `PoolAssets`. Ids here
// are assigned by the pallet itself and are not user-choosable.
//
// All deposits are zero: the pallet creates and touches these accounts on the
// user's behalf, so charging a deposit would make `create_pool` fail for anyone
// who has not pre-funded the pallet's bookkeeping.
impl pallet_assets::Config<frame_support::instances::Instance1> for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type Balance = Balance;
	type RemoveItemsLimit = ConstU32<1000>;
	type AssetId = AssetId;
	type AssetIdParameter = AssetId;
	type ReserveData = ();
	type Currency = Balances;
	/// The extrinsic surface of this instance is disabled in `runtime::PoolAssets`,
	/// so no signed account can create an asset here. LP tokens only ever come from
	/// `pallet-asset-conversion` through the `Create` trait, which bypasses origins.
	type CreateOrigin = AsEnsureOriginWithArg<frame_system::EnsureSigned<AccountId>>;
	type ForceOrigin = EnsureRoot<AccountId>;
	type AssetDeposit = ConstU128<0>;
	type AssetAccountDeposit = ConstU128<0>;
	type MetadataDepositBase = ConstU128<0>;
	type MetadataDepositPerByte = ConstU128<0>;
	type ApprovalDeposit = ConstU128<0>;
	type StringLimit = AssetsStringLimit;
	type Freezer = ();
	type Holder = ();
	type Extra = ();
	type CallbackHandle = ();
	type WeightInfo = pallet_assets::weights::SubstrateWeight<Runtime>;
}

// ---------------------------------------------------------------------------
// Basalt: constant-product AMM
// ---------------------------------------------------------------------------
//
// Any two issued assets can be pooled. Swaps take a 0.3% fee that stays with
// liquidity providers; there is no protocol cut, which is the honest default
// when the chain has no treasury revenue model.
parameter_types! {
	/// Sovereign account seed for pool accounts (`bslt/amm` + pool id).
	pub const AssetConversionPalletId: PalletId = PalletId(*b"bslt/amm");
	/// 0.3% swap fee, in tenths of a percent.
	pub const AssetConversionLpFee: u32 = 3;
	/// Free pool creation: charging here would gate the first DEX on the chain.
	pub const AssetConversionPoolSetupFee: Balance = 0;
	/// Only meaningful when `PoolSetupFee` is non-zero.
	pub const AssetConversionPoolSetupFeeAsset: AssetId = 0;
	/// No withdrawal fee.
	pub const AssetConversionWithdrawalFee: sp_runtime::Permill =
		sp_runtime::Permill::from_parts(0);
	/// Minimum LP minted, to blunt rounding attacks on the first deposit.
	pub const AssetConversionMintMinLiquidity: Balance = 1_000;
	/// Native -> asset -> asset hops are enough; longer paths only add slippage.
	pub const AssetConversionMaxSwapPathLength: u32 = 3;
}

impl pallet_asset_conversion::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type Balance = Balance;
	type HigherPrecisionBalance = u128;
	type AssetKind = AssetId;
	type Assets = Assets;
	type PoolId = (AssetId, AssetId);
	/// Pools are keyed by the pair in ascending order, so `(A,B)` and `(B,A)`
	/// resolve to the same pool instead of two half-empty ones.
	type PoolLocator = pallet_asset_conversion::Ascending<
		AccountId,
		AssetId,
		pallet_asset_conversion::AccountIdConverter<
			AssetConversionPalletId,
			(AssetId, AssetId),
		>,
	>;
	type PoolAssetId = AssetId;
	type PoolAssets = PoolAssets;
	type LPFee = AssetConversionLpFee;
	type PoolSetupFee = AssetConversionPoolSetupFee;
	type PoolSetupFeeAsset = AssetConversionPoolSetupFeeAsset;
	/// Setup fee is zero, so this handler is never reached with a non-zero credit.
	type PoolSetupFeeTarget = ();
	type LiquidityWithdrawalFee = AssetConversionWithdrawalFee;
	type MintMinLiquidity = AssetConversionMintMinLiquidity;
	type MaxSwapPathLength = AssetConversionMaxSwapPathLength;
	type PalletId = AssetConversionPalletId;
	type WeightInfo = pallet_asset_conversion::weights::SubstrateWeight<Runtime>;
}

// ---- Basalt: AI agent 会话密钥 ----
//
// 与 `HighSecurityConfig` 互补，不是替代：
// - high-security 用「延迟 1 天 + guardian」换安全，服务人类高价值账户防丢；
// - 本 pallet 用「额度 + 地址白名单」换安全，且**即时执行** —— agent 业务等不起一天。
//
// 两者可叠加：一个账户既可以是 high-security（多一层延迟保护），
// 也可以签发会话密钥（日常按额度花钱）。

parameter_types! {
	/// 一个 owner 最多 5 个并发会话。典型 agent 只需 1–2 个，留出轮换余量。
	pub const AgentMaxSessionsPerOwner: u32 = 5;
	/// 每个会话最多 32 个收款地址。agent 往往要付给多个 API 服务商。
	pub const AgentMaxAllowedDests: u32 = 32;
	/// 会话最短 1 小时 —— 更短的「会话」不如直接用主密钥。
	pub const AgentMinSessionBlocks: BlockNumber = crate::HOURS;
	/// 会话最长 30 天 —— 强制周期性轮换，限制密钥泄漏的窗口。
	pub const AgentMaxSessionBlocks: BlockNumber = 30 * crate::DAYS;
}

/// 从 `RuntimeCall` 里识别 agent 允许的转账意图。
///
/// **只认原生币 `transfer_keep_alive`。** 代币（`Assets`）的金额精度与原生币不同，
/// 用同一个 `per_tx_limit` 约束会算错，v2 再用按资产分开的额度表。
///
/// 返回 `None` 即拒绝 —— 这同时挡住 `Utility::batch_all`、`Proxy` 和嵌套 `execute`，
/// 因为它们都拿不到 `(dest, amount)`。
pub struct AgentCallInspector;

impl pallet_agent_account::CallInspector<AccountId, Balance, RuntimeCall> for AgentCallInspector {
	fn transfer_parts(call: &RuntimeCall) -> Option<(AccountId, Balance)> {
		use sp_runtime::traits::StaticLookup;
		match call {
			RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive { dest, value }) => {
				let who = <Runtime as frame_system::Config>::Lookup::lookup(dest.clone()).ok()?;
				Some((who, *value))
			},
			_ => None,
		}
	}
}

/// 仅 benchmark 用：给 `execute` 造一笔真实的转账 call。
///
/// 生产编译里这个类型和 trait 实现都不存在（cfg 掉），所以不影响 Wasm。
#[cfg(feature = "runtime-benchmarks")]
pub struct AgentBenchmarkHelper;

#[cfg(feature = "runtime-benchmarks")]
impl pallet_agent_account::BenchmarkHelper<AccountId, Balance, RuntimeCall>
	for AgentBenchmarkHelper
{
	fn transfer_call(dest: AccountId, amount: Balance) -> RuntimeCall {
		RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
			dest: sp_runtime::MultiAddress::Id(dest),
			value: amount,
		})
	}
}

impl pallet_agent_account::Config for Runtime {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeCall = RuntimeCall;
	type Currency = Balances;
	type MaxSessionsPerOwner = AgentMaxSessionsPerOwner;
	type MaxAllowedDests = AgentMaxAllowedDests;
	type MinSessionBlocks = AgentMinSessionBlocks;
	type MaxSessionBlocks = AgentMaxSessionBlocks;
	type CallInspector = AgentCallInspector;
	#[cfg(feature = "runtime-benchmarks")]
	type BenchmarkHelper = AgentBenchmarkHelper;
	type WeightInfo = pallet_agent_account::weights::SubstrateWeight<Runtime>;
}

// ---- WASM 合约层（pallet-contracts，spec159 新增）----
// crates.io pallet-contracts 45.0.1 与本地 fork 精确配套（frame-support ^45.1.0、
// sp-core ^39.0.0），经根 Cargo.toml 的 [patch.crates-io] 自动接到本地 fork。
// ink! 合约的部署与执行从此对全体用户开放（EnsureSigned）。

parameter_types! {
	// 存储押金：每项 0.0001 BSLT、每字节 0.00001 BSLT。押金是「占用链上存储」的
	// 保证金，合约销毁时退还 —— 不烧、不进国库。
	pub ContractDepositPerItem: Balance = MILLI_UNIT / 10;
	pub ContractDepositPerByte: Balance = MILLI_UNIT / 100;
	// 调用方未显式指定 storage deposit 时的兜底上限：10 BSLT。
	pub ContractDefaultDepositLimit: Balance = 10 * UNIT;
	// 用 code hash 占位（lock_delegate_dependency / instantiate 保活）需押的
	// 代码押金比例，0 = 不收。
	pub ContractCodeHashLockupDepositPercent: Perbill = Perbill::from_percent(0);
	// 合约执行预算表：沿用 crate 默认（16 页 x 64KiB 堆内存、4 个事件 topic、
	// 单合约最大 128 MiB 运行时内存等）。
	pub ContractSchedule: pallet_contracts::Schedule<Runtime> = Default::default();
}

/// 供合约 `seal_random` 使用的确定性随机源：blake2(父块哈希 ⊕ blake2(subject))。
/// `seal_random` 已被 crate 标记废弃（依赖它的新代码不允许上传），此实现只为满足
/// Config 约束，不承诺密码学随机性 —— 不要在新合约里用它做抽奖/抽签。
pub struct ParentHashRandomness;
impl frame_support::traits::Randomness<Hash, BlockNumber> for ParentHashRandomness {
	fn random(subject: &[u8]) -> (Hash, BlockNumber) {
		let parent = frame_system::Pallet::<Runtime>::parent_hash();
		let payload = codec::Encode::encode(&(parent, sp_core::blake2_256(subject)));
		(sp_core::blake2_256(&payload).into(), frame_system::Pallet::<Runtime>::block_number())
	}
}

/// 把「计算权重 → 手续费」的换算暴露给合约（仅用于合约内查询 gas 价格，真正的
/// 计费仍走 transaction-payment）。与交易费的 `ScaledIdentityFee` 同一口径。
pub struct ContractsWeightPrice;
impl sp_runtime::traits::Convert<Weight, Balance> for ContractsWeightPrice {
	fn convert(w: Weight) -> Balance {
		<ScaledIdentityFee as frame_support::weights::WeightToFee>::weight_to_fee(&w)
	}
}

impl pallet_contracts::Config for Runtime {
	type Time = Timestamp;
	type Randomness = ParentHashRandomness;
	type Currency = Balances;
	type RuntimeEvent = RuntimeEvent;
	type RuntimeCall = RuntimeCall;
	type RuntimeHoldReason = RuntimeHoldReason;
	// 合约可以发起的链上调用：先全关（`()` = 空白名单），需要时按白名单逐个放开。
	// 这是刻意的保守配置：合约生态刚起步，不开放任何系统调用面。
	type CallFilter = ();
	type WeightPrice = ContractsWeightPrice;
	type WeightInfo = pallet_contracts::weights::SubstrateWeight<Runtime>;
	type ChainExtension = ();
	type Schedule = ContractSchedule;
	type CallStack = [pallet_contracts::Frame<Self>; 5];
	type DepositPerByte = ContractDepositPerByte;
	type DefaultDepositLimit = ContractDefaultDepositLimit;
	type DepositPerItem = ContractDepositPerItem;
	type CodeHashLockupDepositPercent = ContractCodeHashLockupDepositPercent;
	type AddressGenerator = pallet_contracts::DefaultAddressGenerator;
	type MaxCodeLen = ConstU32<{ 123 * 1024 }>;
	type MaxStorageKeyLen = ConstU32<128>;
	type MaxTransientStorageSize = ConstU32<{ 1024 * 1024 }>;
	type MaxDelegateDependencies = ConstU32<32>;
	// 生产链必须 false（crate 文档要求）：禁止合约调用 `#[unstable]` 接口。
	type UnsafeUnstableInterface = ConstBool<false>;
	type MaxDebugBufferLen = ConstU32<{ 2 * 1024 * 1024 }>;
	type UploadOrigin = frame_system::EnsureSigned<Self::AccountId>;
	type InstantiateOrigin = frame_system::EnsureSigned<Self::AccountId>;
	type Migrations = ();
	type Debug = ();
	type Environment = ();
	type ApiVersion = ();
	type Xcm = ();
}
