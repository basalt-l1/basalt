#![cfg_attr(not(feature = "std"), no_std)]
#![deny(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
// Basalt: 34 pallets now registered (upstream 25 + Aura/Grandpa/Authorship/Session + Assets
// + Contracts).
// `#[frame_support::runtime]` expands a nested assertion tree whose depth grows with the
// pallet count, so the default limit of 128 is no longer enough.
#![recursion_limit = "256"]

extern crate alloc;
#[cfg(feature = "std")]
include!(concat!(env!("OUT_DIR"), "/wasm_binary.rs"));

pub mod apis;
#[cfg(feature = "runtime-benchmarks")]
mod benchmarks;
pub mod configs;
/// 本链实测权重（benchmark 生成）。见 `weights/mod.rs` 里关于哪些 pallet 未覆盖的说明。
pub mod weights;

pub use qp_dilithium_crypto::{
	Dilithium65Pair, Dilithium65Public, Dilithium65Signature, Dilithium65SignatureWithPublic,
	Dilithium87Public, Dilithium87Signature, DilithiumSignatureScheme,
};

use alloc::vec::Vec;
use sp_core::U512;
use sp_runtime::{
	generic, impl_opaque_keys,
	traits::{BlakeTwo256, IdentifyAccount, Verify},
	MultiAddress,
};
use sp_version::RuntimeVersion;

pub use frame_system::Call as SystemCall;
pub use pallet_balances::Call as BalancesCall;
pub use pallet_reversible_transfers as ReversibleTransfersCall;
pub use pallet_timestamp::Call as TimestampCall;

#[cfg(any(feature = "std", test))]
pub use sp_runtime::BuildStorage;

pub mod genesis_config_presets;
pub mod governance;
pub mod transaction_extensions;
#[cfg(test)]
mod validator_set_tests;

pub use governance::origins::pallet_custom_origins;

/// Opaque types. These are used by the CLI to instantiate machinery that don't need to know
/// the specifics of the runtime. They can then be made to be agnostic over specific formats
/// of data like extrinsics, allowing for them to continue syncing the network through upgrades
/// to even the core data structures.
pub mod opaque {
	use super::*;
	use sp_runtime::generic;

	pub use sp_runtime::OpaqueExtrinsic as UncheckedExtrinsic;

	// Block header with Poseidon block hash and BlakeTwo256 for state trie
	pub type Header = qp_header::Header<BlockNumber, BlakeTwo256>;

	// Opaque block type.
	pub type Block = generic::Block<Header, UncheckedExtrinsic>;
	// Opaque block identifier type.
	pub type BlockId = generic::BlockId<Block>;

	// Opaque block hash type (H256).
	pub type Hash = sp_core::H256;
}

impl_opaque_keys! {
	pub struct SessionKeys {
		pub aura: Aura,
		pub grandpa: Grandpa,
	}
}

// Runtime versioning: https://docs.substrate.io/main-docs/build/upgrade#runtime-versioning
//
// Do not increment `spec_version` (or `runtime/Cargo.toml`) in feature PRs.
// The Quantus - Release Proposal workflow does that when `is_runtime_upgrade`
// is set, and ships the matching node binary + wasm together. Native execution
// substitutes for on-chain Wasm only when spec_name, spec_version, and
// authoring_version all match, so leaving this number alone on main does not
// activate a new verifier on a live chain. See docs/RUNTIME_UPDATE.md.
//
// Bump `transaction_version` only when the signed extrinsic encoding changes
// (TxExtension set or payload layout) — not for verifier-rule changes.
#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
	spec_name: alloc::borrow::Cow::Borrowed("basalt-runtime"),
	impl_name: alloc::borrow::Cow::Borrowed("basalt-node"),
	authoring_version: 1,
	spec_version: 159,
	impl_version: 1,
	apis: apis::RUNTIME_API_VERSIONS,
	transaction_version: 6,
	system_version: 1,
};

// Time is measured by number of blocks.
pub const TARGET_BLOCK_TIME_MS: u64 = 12_000;

/// Derived time units expressed in number of blocks (e.g. 60s / 12s = 5 blocks per minute)
pub const MINUTES: BlockNumber = (60_000u64 / TARGET_BLOCK_TIME_MS) as BlockNumber;
pub const HOURS: BlockNumber = MINUTES * 60;
pub const DAYS: BlockNumber = HOURS * 24;

// Unit = the base number of indivisible units for balances
pub const UNIT: Balance = 1_000_000_000_000;
pub const MILLI_UNIT: Balance = 1_000_000_000;
pub const MICRO_UNIT: Balance = 1_000_000;

/// Existential deposit.
pub const EXISTENTIAL_DEPOSIT: Balance = MILLI_UNIT;

/// Hard cap on total issuance. Unreachable by design: block rewards are off, so
/// issuance stays at the 16.8M minted in genesis. Kept because it is the one
/// number every other bound (`pallet-mining-rewards`) is expressed against.
pub const MAX_SUPPLY: Balance = 21_000_000 * UNIT;

/// SS58 前缀。1338 未被 `paritytech/ss58-registry` 占用（1337 属于 Bajun），
/// 用它编码出的地址以 `ba` 开头。必须与 `node/src/chain_spec.rs::SS58_PREFIX` 一致。
pub const SS58_PREFIX: u16 = 1338;

/// Genesis split of the 16.8M that will ever exist (60 / 20 / 10 / 10 of the
/// 21M ceiling — the 20% block-reward tranche is switched off, see below):
///
/// * [`FREE_CLAIM_POOL`] — 60% pre-minted into the `pallet-freeclaim` account and
///   drained by permissionless claims. Because it is minted at genesis it is
///   already inside `total_issuance`, so nothing else can double-spend it.
/// * [`TEAM_RESERVE`] — 10%, endowed through the chain spec's account list (see
///   `genesis_config_presets`) and optionally locked with `pallet-vesting`.
/// * [`ECOSYSTEM_RESERVE`] — 10% for airdrops and ecosystem grants, held in a
///   plain account so spending it needs no governance call. Splitting this out
///   of the claim pool is deliberate: the pool is drained by whoever shows up,
///   while this tranche is spent by decision.
///
/// The remaining 20% (4.2M) is **never minted**: `EmissionDivisor` is set to
/// `u128::MAX` in `configs`, which makes the per-block reward zero. Supply is
/// therefore fixed at 16.8M for the life of the chain, and [`MAX_SUPPLY`] stays
/// as a ceiling that nothing can reach rather than as an emission schedule.
pub const FREE_CLAIM_POOL: Balance = 12_600_000 * UNIT;
pub const TEAM_RESERVE: Balance = 2_100_000 * UNIT;
pub const ECOSYSTEM_RESERVE: Balance = 2_100_000 * UNIT;

/// 空投与生态预留的收款地址（SS58，前缀 1338）。
///
/// 由团队助记词的第二把钥匙（`m/44'/189189'/1'/0'/0'`）派生，与团队预留
/// 同一个助记词备份，但是独立地址 —— 丢了团队钥匙不会连带丢生态资金。
/// 原始 AccountId32：
/// `0x9153f648fb25990a46fa557a628ee4375903b4b82882ae8e4e64a311caacf2ab`
pub const ECOSYSTEM_RESERVE_ACCOUNT: &str = "bajVkgRFZ2LwwDvU47JtEKo7pdvfoRqPmD1L4ZyuwkHg6DpSK";

/// 团队预留的收款地址（SS58，前缀 1338）。
///
/// 由 `quantus-node key quantus` 生成，对应助记词离线保存，不进入代码库。
/// 原始 AccountId32：
/// `0xeeaf28d159c9915e47fd0032ba3ed23dce506885286b011950e8580a504efff1`
pub const TEAM_RESERVE_ACCOUNT: &str = "bamcAE1A9yvEMR1x7Z6NUnGbr2gHMP3dazPsRVVvEcdBkjLFj";

/// Central fee dial. Every absolute-QTC price in the runtime — weight/base and
/// length fees, multisig fees and deposit, preimage and referendum deposits, the
/// high-security inclusion-fee cap — is derived through [`scale_fee`], so editing
/// this one ratio (plus a runtime upgrade) repositions the whole price level.
/// Percentage rates (wormhole bps, reversal/step factors), the existential
/// deposit, and the 0.01-QTC circuit quanta are deliberately not scaled.
pub const FEE_SCALE_NUM: Balance = 1;
pub const FEE_SCALE_DEN: Balance = 10;

pub const fn scale_fee(base: Balance) -> Balance {
	base * FEE_SCALE_NUM / FEE_SCALE_DEN
}

/// Wall-clock day in milliseconds — the unit vesting schedules and claim cadence are
/// expressed in (`pallet_timestamp` moments, not block numbers).
pub const MILLIS_PER_DAY: u64 = 24 * 60 * 60 * 1000;

/// Alias to 512-bit hash when used in the context of a transaction signature on the chain.
// pub type Signature = MultiSignature;
pub type Signature = DilithiumSignatureScheme;

/// Some way of identifying an account on the chain. We intentionally make it equivalent
/// to the public key of our transaction signing scheme.
pub type AccountId = <<Signature as Verify>::Signer as IdentifyAccount>::AccountId;

/// Balance of an account.
pub type Balance = u128;

/// Id type for assets
pub type AssetId = u32;

/// Index of a transaction in the chain.
pub type Nonce = u32;

/// A hash of some data used by the chain.
pub type Hash = sp_core::H256;

/// An index to a block.
pub type BlockNumber = u32;

/// The address format for describing accounts.
pub type Address = MultiAddress<AccountId, ()>;

/// Block header type as expected by this runtime.
/// Uses Poseidon for block hash and BlakeTwo256 for state trie / extrinsics root.
pub type Header = qp_header::Header<BlockNumber, BlakeTwo256>;

/// Block type as expected by this runtime.
pub type Block = generic::Block<Header, UncheckedExtrinsic>;

/// A Block signed with a Justification
pub type SignedBlock = generic::SignedBlock<Block>;

/// BlockId type as expected by this runtime.
pub type BlockId = generic::BlockId<Block>;

/// Type of the difficulty
pub type Difficulty = U512;

/// The SignedExtension to the basic transaction logic.
pub type TxExtension = (
	frame_system::CheckNonZeroSender<Runtime>,
	frame_system::CheckSpecVersion<Runtime>,
	frame_system::CheckTxVersion<Runtime>,
	frame_system::CheckGenesis<Runtime>,
	frame_system::CheckEra<Runtime>,
	frame_system::CheckNonce<Runtime>,
	frame_system::CheckWeight<Runtime>,
	transaction_extensions::ReversibleTransactionExtension<Runtime>,
	// Must run before `ChargeTransactionPayment`: post-dispatch hooks execute
	// left-to-right, and payment finalizes the fee from `PostDispatchInfo` at its
	// turn — the wormhole recorder's refund of statically over-charged per-transfer
	// weight only reaches the payer's fee if it lands first.
	transaction_extensions::WormholeProofRecorderExtension<Runtime>,
	// The high-security zero-tip policy is NOT enforced here: it lives in
	// `transaction_extensions::HighSecurityFungibleAdapter` (the configured
	// `OnChargeTransaction`), which every fee path of this extension goes
	// through, so no refactor of this tuple can silently reopen the tip channel.
	pallet_transaction_payment::ChargeTransactionPayment<Runtime>,
	frame_metadata_hash_extension::CheckMetadataHash<Runtime>,
	// Must stay last: re-runs the block-weight reclaim so that refunds made by the
	// extensions above (e.g. the wormhole recorder returning statically over-charged
	// per-transfer weight) are returned to block capacity. `CheckWeight`'s own reclaim
	// runs before those refunds exist; `reclaim_weight` is idempotent via
	// `ExtrinsicWeightReclaimed`, so running it twice never double-counts.
	frame_system::WeightReclaim<Runtime>,
);

/// Unchecked extrinsic type as expected by this runtime.
pub type UncheckedExtrinsic =
	generic::UncheckedExtrinsic<Address, RuntimeCall, Signature, TxExtension>;

/// The payload being signed in transactions.
pub type SignedPayload = generic::SignedPayload<RuntimeCall, TxExtension>;

/// Single-block storage migrations to run on runtime upgrade. Migrations too heavy for one
/// block go in `pallet_migrations::Config::Migrations` (see `configs`) instead.
pub type Migrations = (
	// v1 -> v2: delete the removed wormhole soundness counters.
	pallet_wormhole::migrations::MigrateV1ToV2<Runtime>,
	// v0 -> v1: no-op version bump (TreasuryPortion is no longer written).
	pallet_treasury::migrations::MigrateV0ToV1<Runtime>,
	// v1 -> v2: kill leftover TreasuryPortion; treasury is not paid from emission.
	pallet_treasury::migrations::MigrateV1ToV2<Runtime>,
);

/// Executive: handles dispatch to the various modules.
pub type Executive = frame_executive::Executive<
	Runtime,
	Block,
	frame_system::ChainContext<Runtime>,
	Runtime,
	AllPalletsWithSystem,
	Migrations,
>;

// Create the runtime by composing the FRAME pallets that were previously configured.
#[frame_support::runtime]
mod runtime {
	#[runtime::runtime]
	#[runtime::derive(
		RuntimeCall,
		RuntimeEvent,
		RuntimeError,
		RuntimeOrigin,
		RuntimeFreezeReason,
		RuntimeHoldReason,
		RuntimeSlashReason,
		RuntimeLockId,
		RuntimeTask
	)]
	pub struct Runtime;

	#[runtime::pallet_index(0)]
	pub type System = frame_system;

	#[runtime::pallet_index(1)]
	pub type Timestamp = pallet_timestamp;

	#[runtime::pallet_index(2)]
	pub type Balances = pallet_balances;

	#[runtime::pallet_index(3)]
	pub type TransactionPayment = pallet_transaction_payment;

	// Index 4 was `pallet_sudo` (removed). Kept vacant so downstream pallet indices stay stable.

	// Index 5 was `pallet_qpow` (removed with PoW). The index is reused by the
	// validator-set pallet so the numbering stays dense; downstream indices are
	// unaffected either way because they are pinned explicitly.

	#[runtime::pallet_index(5)]
	pub type ValidatorSet = pallet_validator_set;

	#[runtime::pallet_index(6)]
	pub type MiningRewards = pallet_mining_rewards;

	#[runtime::pallet_index(7)]
	pub type Preimage = pallet_preimage;

	// The scheduler is used internally for reversible transfers and governance via the
	// `Scheduler`/`ScheduleNamed` trait. Its extrinsics are disabled so users cannot place
	// arbitrary transactions onto the scheduler.
	#[runtime::pallet_index(8)]
	#[runtime::disable_call]
	pub type Scheduler = pallet_scheduler;

	#[runtime::pallet_index(9)]
	pub type Utility = pallet_utility;

	// Index 10 was the community `Referenda` instance (removed with the public/token-weighted
	// governance lane). Kept vacant so downstream pallet indices stay stable.

	#[runtime::pallet_index(11)]
	pub type ReversibleTransfers = pallet_reversible_transfers;

	// Index 12 was `ConvictionVoting` (removed with the community lane). Kept vacant.

	#[runtime::pallet_index(13)]
	pub type TechCollective = pallet_ranked_collective;

	#[runtime::pallet_index(14)]
	pub type TechReferenda = pallet_referenda::Pallet<Runtime, Instance1>;

	#[runtime::pallet_index(15)]
	pub type TreasuryPallet = pallet_treasury;

	// Index 16 was `pallet_recovery` (removed). Kept vacant so downstream pallet indices stay
	// stable.

	// Index 17 was `pallet_assets` (removed by upstream Quantus). Restored for Basalt:
	// this is the asset-issuance layer that any ecosystem needs — third-party tokens,
	// bridged USDT (as an integer AssetId, exactly like Polkadot Asset Hub), and the
	// wrapped assets a bridge would mint. Same index as upstream, so downstream
	// indices (19+) stay untouched.
	#[runtime::pallet_index(17)]
	pub type Assets = pallet_assets;

	// Index 18 was `pallet_assets_holder` (removed with assets). Kept vacant.
	// `pallet-assets-holder` 0.13.0 requires frame-support ^48.1.0 and pallet-assets ^53,
	// which cannot coexist with our frame-support 45.1.0. Not needed: the Holder /
	// Freezer hooks in `pallet_assets::Config` are both satisfied by `()`.

	#[runtime::pallet_index(19)]
	pub type Multisig = pallet_multisig;

	#[runtime::pallet_index(20)]
	pub type Wormhole = pallet_wormhole;

	#[runtime::pallet_index(21)]
	pub type ZkTree = pallet_zk_tree;

	#[runtime::pallet_index(22)]
	pub type Vesting = pallet_vesting;

	// Custom governance origins (no calls, no storage): dispatch origins for the
	// non-Root tech-referenda tracks, e.g. `FastUpgrade`.
	#[runtime::pallet_index(23)]
	pub type Origins = pallet_custom_origins;

	#[runtime::pallet_index(24)]
	pub type MultiBlockMigrations = pallet_migrations;

	// ---- PQ-IF: 轮转出块 + 2/3 门限即时最终性 ----
	// 索引从 25 起追加，不改动既有 pallet 的 0–24，避免破坏下游索引稳定性。
	// Aura 负责轮转出块，Grandpa 负责 2/3 门限最终化，Session 管理验证人集合轮换。
	#[runtime::pallet_index(25)]
	pub type Aura = pallet_aura;

	#[runtime::pallet_index(26)]
	pub type Grandpa = pallet_grandpa;

	#[runtime::pallet_index(27)]
	pub type Authorship = pallet_authorship;

	#[runtime::pallet_index(28)]
	pub type Session = pallet_session;

	// ---- Basalt: 免费领取 ----
	// 固定池子、无许可发放。索引 29 追加，不动 0–28。
	// 两档：`claim` 随机 0.01–0.05 BSLT，`claim_promoted` 需验证额度（spec157 起）。
	#[runtime::pallet_index(29)]
	pub type FreeClaim = pallet_freeclaim;

	// ---- Basalt: 生态 ----
	// 30 = LP 代币注册表（pallet-assets 的第二个实例，与用户资产分 id 空间）
	// 31 = 恒定乘积 AMM
	// LP 代币注册表。对外不暴露任何 call：LP 资产只能由 AMM 通过 `Create` trait 创建，
	// 否则用户可以往 LP 的 id 空间里塞自己的资产，冒充某个池的份额。
	#[runtime::pallet_index(30)]
	#[runtime::disable_call]
	pub type PoolAssets = pallet_assets::Pallet<Runtime, Instance1>;

	#[runtime::pallet_index(31)]
	pub type AssetConversion = pallet_asset_conversion;

	// ---- Basalt: AI agent 会话密钥 ----
	// 索引 32 追加，不动 0–31。主密钥签发有期限、有额度的会话密钥，
	// 会话密钥只能按策略花钱，主密钥随时可撤销。见 `pallets/agent-account`。
	#[runtime::pallet_index(32)]
	pub type AgentAccount = pallet_agent_account;

	// ---- Basalt: WASM 合约层 ----
	// 索引 33 追加。crates.io pallet-contracts 45.0.1（与本地 fork 的 frame-support
	// 45.1.0 / sp-core 39.0.0 精确配套，经根 Cargo.toml [patch.crates-io] 自动接入）。
	// ink! 合约的部署与执行 —— 生态应用的地基。
	#[runtime::pallet_index(33)]
	pub type Contracts = pallet_contracts;
}

#[cfg(test)]
mod extrinsic_layout {
	use super::*;
	use codec::Encode;

	/// 钱包（`basalt-wallet/src/app.html` 的 `submitCall`）是**手工拼字节**的，
	/// 它按下面的布局拼 `extra`，合计 4 字节：
	///
	/// ```text
	/// CheckEra(1) ‖ CheckNonce(compact) ‖ ChargeTransactionPayment(compact tip) ‖ CheckMetadataHash(1)
	/// ```
	///
	/// 其余 8 个扩展（CheckNonZeroSender / CheckSpecVersion / CheckTxVersion /
	/// CheckGenesis / CheckWeight / Reversible / Wormhole / WeightReclaim）必须编 0 字节。
	///
	/// 旧版本条测试只把 4 个数字加起来，压根没碰「另外 8 个真的编 0 字节」这个前提。
	/// 一旦有人往 `TxExtension` 里塞一个带字段的扩展（比如给 Reversible 加个标记位），
	/// 4 个数字之和仍然是 4，测试照过，但钱包拼出来的交易整体错位，节点只回一句
	/// `Codec error`——极难排查。现在改成**真实编码整个 `TxExtension`**，逐个成员盯住。
	#[test]
	fn tx_extension_wire_size_is_four_bytes() {
		let ext: TxExtension = (
			frame_system::CheckNonZeroSender::<Runtime>::new(),
			frame_system::CheckSpecVersion::<Runtime>::new(),
			frame_system::CheckTxVersion::<Runtime>::new(),
			frame_system::CheckGenesis::<Runtime>::new(),
			frame_system::CheckEra::<Runtime>::from(sp_runtime::generic::Era::Immortal),
			frame_system::CheckNonce::<Runtime>::from(0u32),
			frame_system::CheckWeight::<Runtime>::new(),
			transaction_extensions::ReversibleTransactionExtension::<Runtime>::new(),
			transaction_extensions::WormholeProofRecorderExtension::<Runtime>::new(),
			pallet_transaction_payment::ChargeTransactionPayment::<Runtime>::from(0u128),
			// 参数是 `enable: bool`，false → Mode::Disabled → 编 1 字节 0x00。
			frame_metadata_hash_extension::CheckMetadataHash::<Runtime>::new(false),
			frame_system::WeightReclaim::<Runtime>::new(),
		);

		// 第 1 道警报：这 8 个必须是 0 字节。任何一个开始编码，extra 布局就变了。
		let silent: [(&str, usize); 8] = [
			("CheckNonZeroSender", ext.0.encode().len()),
			("CheckSpecVersion", ext.1.encode().len()),
			("CheckTxVersion", ext.2.encode().len()),
			("CheckGenesis", ext.3.encode().len()),
			("CheckWeight", ext.6.encode().len()),
			("Reversible", ext.7.encode().len()),
			("Wormhole", ext.8.encode().len()),
			("WeightReclaim", ext.11.encode().len()),
		];
		for (name, n) in silent {
			assert_eq!(
				n, 0,
				"{name} 从 0 字节变成了 {n} 字节。钱包按「这 8 个不占字节」拼 extra，\
				 必须同步修改 basalt-wallet/src/app.html 里 submitCall 的 extra 拼接。",
			);
		}

		// 第 2 道警报：真正会编码的 4 个，以及总和必须是 4。
		let loud: [(&str, usize); 4] = [
			("CheckEra", ext.4.encode().len()),
			("CheckNonce", ext.5.encode().len()),
			("ChargeTransactionPayment", ext.9.encode().len()),
			("CheckMetadataHash", ext.10.encode().len()),
		];
		let total: usize = loud.iter().map(|(_, n)| *n).sum();
		assert_eq!(
			total,
			4,
			"TxExtension 线上字节数变了（{:?}，合计 {} 字节），而钱包按 4 字节拼 extra。\
			 请同步修改 basalt-wallet/src/app.html 里 submitCall 的 extra 拼接。",
			loud,
			total,
		);

		// 第 3 道警报：整体编码长度 == 逐项之和。tuple 编码就是纯拼接，
		// 这条兜住「宏或 derive 偷偷加了前缀/长度字节」的情况。
		assert_eq!(
			ext.encode().len(),
			total,
			"TxExtension 整体编码长度与逐项之和不一致，tuple 编码里混进了额外字节",
		);
	}
}
