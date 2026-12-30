// This file is part of Substrate.

// Copyright (C) Parity Technologies (UK) Ltd.
// SPDX-License-Identifier: Apache-2.0

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
// 	http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

// this module is used by the client, so it's ok to panic/unwrap here
#![allow(clippy::expect_used, clippy::panic)]

pub(crate) mod mainnet_vesting;

/// 12 秒一块，一天 7200 块。
pub(crate) const BLOCKS_PER_YEAR: u128 = 7_200 * 365;

/// 出块津贴的半衰期，单位「十分之一年」。
///
/// 津贴按 `生态池余额 / divisor` 发放，池子每 `ln2 × divisor` 块减半。
/// 用整数近似 `ln2 ≈ 693/1000`，全程不引入浮点（runtime 是 no_std）。
pub(crate) fn stipend_half_life_tenths_of_a_year(divisor: u128) -> u128 {
	let half_life_blocks = divisor.saturating_mul(693) / 1_000;
	half_life_blocks.saturating_mul(10) / BLOCKS_PER_YEAR
}

use crate::{
	AccountId, BalancesConfig, RuntimeGenesisConfig, ECOSYSTEM_RESERVE,
	ECOSYSTEM_RESERVE_ACCOUNT, EXISTENTIAL_DEPOSIT, FREE_CLAIM_POOL,
	MILLIS_PER_DAY, TEAM_RESERVE, TEAM_RESERVE_ACCOUNT, UNIT,
};
use alloc::{
	string::{String, ToString},
	vec,
	vec::Vec,
};
use pallet_multisig::Pallet as Multisig;
use qp_dilithium_crypto::{
	pair::{crystal_alice, crystal_charlie, dilithium_bob},
	Dilithium87Pair,
};
use serde_json::Value;
use sp_core::{crypto::Ss58Codec, ed25519, sr25519, Pair};
use sp_genesis_builder::{self, PresetId};
use sp_runtime::traits::IdentifyAccount;

/// Minimum tech-collective size the tech-referenda approval/support curves in
/// [`crate::governance::definitions`] are designed for (see the 5-member analysis on
/// `TechCollectiveTracksInfo`). A non-empty genesis seed smaller than this would let a minority
/// authorize Root, so [`seed_tech_collective`] rejects it (fail-early).
pub const MIN_TECH_COLLECTIVE_MEMBERS: usize = 5;

/// 主网创世技术委员会委员（SS58 前缀 1338）。
///
/// 委员身份绑在地址上：持有私钥的人才能提公投、投票，公投通过后以 `Root`
/// 身份派发任意 call（换验证人、升级 runtime、改参数）。丢了地址就丢一席。
///
/// 这 5 个地址由项目方在 2026-12-10 提供。注意：**去中心化程度取决于私钥
/// 分给几个人**，5 个地址都在同一人手里时，委员会实际上仍是单点。后续可用
/// 公投加人/换人，不需要硬分叉。
pub const BASALT_TECH_COLLECTIVE: [&str; MIN_TECH_COLLECTIVE_MEMBERS] = [
	"bagmVgab7PFD1YzAvv7Aq6FAbXadFyu13k9JgarW2jJkBAn5R",
	"bagaLFVF7k8WGmb9WH6R6LTore59oUvMEg99dR2pqwmNomnLf",
	"bakdobojGQGfHVRK42GorkZzsSNVuhogCpisyWFAi9GABRF2Y",
	"bah3e6ix6xNZLAUCZZYaA9qsVz9KFyLLTCVzdMVoBWJCohjaR",
	"bagxbZTHZdHyK56j8aBktXXp6pNrnFm8FjyJt2DiSuQo11fKk",
];

/// 每个创世委员预置的启动手续费，从团队预留划出（总量不变）。
///
/// 委员要提第一个公投，账户里必须同时覆盖 `decision_deposit`
/// （`TECH_COLLECTIVE_DECISION_DEPOSIT = scale_fee(UNIT) = 0.1 BSLT`，预留而非
/// 花掉，公投结束后退还）和交易费。0.1 BSLT 刚好够押金但不够付手续费，
/// 1 BSLT 留出一个数量级的余量。不从领取池走，是为了让治理入口不被
/// 「先发一条推文」卡住。
pub const TECH_COLLECTIVE_SEED_BALANCE: crate::Balance = crate::UNIT;

/// Well-known test secret for testing ZK proof spending.
/// This is a simple pattern (`[42u8; 32]`) for easy testing.
/// Use this secret with `quantus wormhole prove` to spend from the test address.
pub const TEST_WORMHOLE_SECRET: [u8; 32] = [42u8; 32];

/// Pre-computed address for TEST_WORMHOLE_SECRET.
///
/// This address was computed using: `quantus wormhole address --secret 0x2a2a...2a`
/// The derivation is: H(H("wormhole" || secret)) using the circuit's Poseidon2Hash::hash_no_pad.
/// SS58: qzokTZkdWXxMgSXyF86ECHxG8o8yRX5ibrX2Uw8YmqkHRdj1V
///
/// IMPORTANT: If you change TEST_WORMHOLE_SECRET, you must recompute this address using
/// the quantus CLI to ensure it matches what the ZK circuit expects.
const TEST_WORMHOLE_ADDRESS: [u8; 32] = [
	0xbe, 0x13, 0xa1, 0x89, 0xf9, 0x9c, 0x44, 0xa9, 0x59, 0xe2, 0x66, 0x94, 0xff, 0xe5, 0xe4, 0xba,
	0x22, 0x30, 0x92, 0xf3, 0xed, 0xbe, 0x82, 0x59, 0xc1, 0xd4, 0x5a, 0xd0, 0x8e, 0xdb, 0x40, 0x3d,
];

/// Get the test address derived from TEST_WORMHOLE_SECRET.
/// This address is endowed at genesis in the dev profile for testing ZK spending.
fn test_wormhole_account() -> AccountId {
	AccountId::new(TEST_WORMHOLE_ADDRESS)
}

/// Milliseconds since the unix epoch, the time basis of vesting schedules.
type VestingMoment = u64;

/// One vesting genesis entry: `(beneficiary, start_ms, cliff_ms, end_ms, total)`.
type VestingScheduleTuple = (AccountId, VestingMoment, VestingMoment, VestingMoment, u128);

const fn days_ms(days: u64) -> VestingMoment {
	days * MILLIS_PER_DAY
}

/// Midnight UTC of a Gregorian date (year >= 1970) as milliseconds since the Unix
/// epoch, so every vesting epoch below is written as the date it documents and
/// cannot drift from it. Days-from-civil, per Howard Hinnant's `chrono` algorithm.
const fn utc_midnight_ms(year: u64, month: u64, day: u64) -> VestingMoment {
	let y = if month <= 2 { year - 1 } else { year };
	let era = y / 400;
	let yoe = y - era * 400;
	let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
	let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
	(era * 146_097 + doe - 719_468) * MILLIS_PER_DAY
}

/// Genesis vesting starts at this wall-clock time: **2026-08-05 00:00:00 UTC**.
/// Re-derive this (midnight UTC of the intended start date) before any real launch.
const GENESIS_VESTING_START_MS: VestingMoment = utc_midnight_ms(2026, 8, 5);
/// Testnet example cliff: 90 days after start.
const GENESIS_VESTING_CLIFF_MS: VestingMoment = GENESIS_VESTING_START_MS + days_ms(90);
/// Testnet example vesting end: 1 year after start.
const GENESIS_VESTING_END_MS: VestingMoment = GENESIS_VESTING_START_MS + days_ms(365);
/// Testnet example grant size.
const GENESIS_VESTING_TOTAL: u128 = 10_000 * UNIT;

/// Identifier for the heisenberg runtime preset.
///
/// Heisenberg is the internal integration testnet. Its genesis deliberately
/// reuses `dilithium_default_accounts` (well-known public keys) — see that
/// helper for why that is acceptable here and must not be copied onto a
/// mainnet / value-bearing chain.
pub const HEISENBERG_RUNTIME_PRESET: &str = "heisenberg";

/// Identifier for the planck runtime preset.
pub const PLANCK_RUNTIME_PRESET: &str = "planck";

/// Identifier for the mainnet runtime preset.
///
/// Genesis is produced only once `mainnet_vesting::FINALIZED` is flipped.
/// The allocation table lives in `mainnet_vesting` so it can be audited
/// without the rest of the preset machinery.
pub const MAINNET_RUNTIME_PRESET: &str = "mainnet";

/// Basalt mainnet preset id. Distinct from [`MAINNET_RUNTIME_PRESET`], which is
/// the upstream Quantus allocation table and must never be used for Basalt.
pub const BASALT_RUNTIME_PRESET: &str = "basalt";

/// SS58 address format used by all Basalt chains.
///
/// 1338 is unclaimed in `paritytech/ss58-registry` (1337 is Bajun). Addresses
/// encoded with it start with `ba`. Must stay in sync with
/// `node/src/chain_spec.rs::SS58_PREFIX`.
fn ss58_version() -> sp_core::crypto::Ss58AddressFormat {
	sp_core::crypto::Ss58AddressFormat::custom(1338)
}

/// Well-known Dilithium accounts used by the `dev` and `heisenberg` presets
/// (`crystal_alice` / `dilithium_bob` / `crystal_charlie`, derived from the
/// public seeds `[0u8; 32]` / `[1u8; 32]` / `[2u8; 32]`).
///
/// These keys are intentionally public. That is fine for local development
/// (`dev`) and for Heisenberg, which is an **integration testnet** with no
/// monetary value, where CI and integrators need reproducible endowed accounts,
/// treasury signers, and tech-collective members without secret distribution.
/// It would **not** be acceptable for a mainnet or any chain whose tokens or
/// governance have real-world value — those must use unique, privately held
/// keys (as Planck does for its live treasury signers).
fn dilithium_default_accounts() -> Vec<AccountId> {
	vec![
		crystal_alice().into_account(),
		dilithium_bob().into_account(),
		crystal_charlie().into_account(),
	]
}

/// Treasury as 2-of-3 multisig from Alice, Bob, Charlie (`dilithium_default_accounts`), nonce 0.
fn development_treasury_account() -> AccountId {
	let signers = dilithium_default_accounts();
	Multisig::<crate::Runtime>::derive_multisig_address(&signers, 2, 0)
}

/// Multisig nonce for Heisenberg treasury: same three well-known signers as
/// `dev` (acceptable because Heisenberg is an integration testnet — see
/// `dilithium_default_accounts`), different on-chain address from development
/// (different nonce) so presets are distinguishable.
const HEISENBERG_TREASURY_MULTISIG_NONCE: u64 = 1;

/// Top-level genesis JSON field listing initial tech collective members as SS58 strings.
/// Stripped in [`prepare_genesis_build_input`] before deserializing [`RuntimeGenesisConfig`].
const TECH_COLLECTIVE_SEED_MEMBERS_KEY: &str = "tech_collective_seed_members";

fn heisenberg_treasury_signers() -> Vec<AccountId> {
	dilithium_default_accounts()
}

/// Treasury as 2-of-3 multisig (Alice, Bob, Charlie) with nonce
/// [`HEISENBERG_TREASURY_MULTISIG_NONCE`].
fn heisenberg_treasury_account() -> AccountId {
	Multisig::<crate::Runtime>::derive_multisig_address(
		&heisenberg_treasury_signers(),
		2,
		HEISENBERG_TREASURY_MULTISIG_NONCE,
	)
}

/// Treasury genesis params per profile. The account is configured here; any
/// balance comes from the ordinary genesis endowment list, not from mining.
#[derive(Clone)]
struct TreasuryGenesis {
	account: AccountId,
}

/// Two extra well-known Dilithium accounts (public seeds `[3u8; 32]` / `[4u8; 32]`) that pad the
/// `dev` and `heisenberg` tech collectives to the [`MIN_TECH_COLLECTIVE_MEMBERS`] size the
/// tech-referenda curves are designed for. These public keys are acceptable only for those
/// non-value-bearing chains — see `dilithium_default_accounts`.
fn dilithium_extra_collective_members() -> Vec<AccountId> {
	[[3u8; 32], [4u8; 32]]
		.into_iter()
		.map(|seed| {
			Dilithium87Pair::from_seed_slice(&seed)
				.expect("static 32-byte seed is valid")
				.into_account()
		})
		.collect()
}

/// Initial tech collective members for the development preset. Grown to
/// [`MIN_TECH_COLLECTIVE_MEMBERS`] so the tech-referenda curves behave as designed.
fn development_tech_collective_seed() -> Vec<AccountId> {
	let mut members = dilithium_default_accounts();
	members.extend(dilithium_extra_collective_members());
	members
}

/// Initial tech collective members for Heisenberg. Grown to [`MIN_TECH_COLLECTIVE_MEMBERS`] so the
/// tech-referenda curves behave as designed.
fn heisenberg_tech_collective_seed() -> Vec<AccountId> {
	let mut members = heisenberg_treasury_signers();
	members.extend(dilithium_extra_collective_members());
	members
}

/// Initial tech collective members for Planck: the three treasury signers plus two dedicated
/// members, giving the [`MIN_TECH_COLLECTIVE_MEMBERS`] the tech-referenda curves assume.
fn planck_tech_collective_seed() -> Vec<AccountId> {
	let mut members = planck_treasury_signers();
	members.extend([
		account_from_ss58("qzmTAz3UUw1WGUuVh8nbFmPwcftomduwy6twq6NDR6y9qqtEs"),
		account_from_ss58("qzm5QCox8Dp5A3oSXZZYHD8YoYgPz7enykZb6RPUropdCyN5h"),
	]);
	members
}

/// Returns the genesis config populated with given parameters. Treasury is per-profile.
///
/// All endowed addresses automatically get transfer proofs recorded at block 1 (the
/// wormhole pallet derives them from the genesis balances — there is no separate
/// endowment list), enabling them to spend their funds via ZK proofs. The chain doesn't
/// distinguish between "wormhole addresses" and regular addresses - any address can
/// spend via ZK proofs if they know the corresponding secret.
/// Aura 出块公钥，派生自公开的开发 URI `//Alice`（sr25519）。
///
/// **这是公开可推导的密钥，任何人都能签出块。** 它只用于开发链与测试网；
/// 主网上线前必须换成真实随机密钥，并把对应私钥通过
/// `basalt-node key insert --scheme sr25519 --suri "<secret>" --key-type aura`
/// 注入验证人节点的 keystore。
fn dev_aura_authority() -> sp_consensus_aura::sr25519::AuthorityId {
	sp_consensus_aura::sr25519::AuthorityId::from(
		sr25519::Pair::from_string("//Alice", None)
			.expect("`//Alice` is a valid sr25519 development URI")
			.public(),
	)
}

/// GRANDPA 投票公钥，同样派生自 `//Alice`（ed25519）。同样只用于开发链。
fn dev_grandpa_authority() -> sp_consensus_grandpa::AuthorityId {
	sp_consensus_grandpa::AuthorityId::from(
		ed25519::Pair::from_string("//Alice", None)
			.expect("`//Alice` is a valid ed25519 development URI")
			.public(),
	)
}

/// 创世验证人集合（开发链 / 测试网）。出块密钥派生自公开的 `//Alice`，
/// 任何人都能推导出私钥，**只能用于没有价值的链**。
fn genesis_session_keys() -> crate::SessionKeys {
	crate::SessionKeys {
		aura: dev_aura_authority(),
		grandpa: dev_grandpa_authority(),
	}
}

/// Basalt 主网出块公钥（sr25519，32 字节）。
///
/// 由验证人自己用 `basalt-node key aura generate` 生成，私钥只存在验证人节点的
/// keystore 里，**永远不进代码库、不进日志、不进对话**。
///
/// 改这里 = 换出块人 = 新 genesis hash。换之前要同步：重新 `build-spec`、
/// 用新规格重启节点、把助记词 `key aura insert` 进新节点的 keystore。
///
/// 当前值（ss58 `bahzL4ukvWbVAJDKUZhHMWbcoWXakZTq4ZBDDppVZUpkifkUj`）是验证人
/// 自己生成的密钥，不是公开的开发种子。2026-12-11 重新生成（旧钥
/// `0xc2cc6ff5…` 的助记词已不可用），助记词离线保存在验证人手里。
const BASALT_AURA_AUTHORITY: [u8; 32] = [
	0x4e, 0xa6, 0xc2, 0x80, 0x29, 0x13, 0xf8, 0xc5, 0xd8, 0x23, 0x8d, 0xfa, 0x8c, 0x54, 0xf8, 0x71,
	0xb4, 0xc7, 0xd2, 0xc0, 0x25, 0x6a, 0x27, 0xd5, 0x5f, 0xce, 0x44, 0x00, 0x82, 0x99, 0x01, 0x5e,
];

/// `//Alice` 的 sr25519 公钥。只用来判断主网是否还停在开发密钥上，不参与出块。
///
/// 实测值来自 `basalt-node key aura inspect --suri //Alice`。之前这里写的是
/// `0xd6c71059…755e`，跟真实派生结果对不上 —— 那个守卫因此**永远不触发**：
/// 就算有人把主网 `BASALT_AURA_AUTHORITY` 填成 `//Alice` 的公钥，创世日志
/// 也不会报红。`dev_authority_constants_match_the_alice_derivation` 测试
/// 把这两个常量锁死，防止再写错。
///
/// 根因已定位（2026-12-11）：`0xd6c71059…` 是 `/Alice`（**单斜杠**，从默认种子
/// 走一条硬派生）的公钥，不是 `//Alice`。它来自旧 keystore 里的一个文件名
/// ——`chaindata-mainnet/chains/basalt/keystore/61757261d6c71059…`，内容写着
/// `"/Alice"`。当时把文件名当成 `//Alice` 的公钥抄了进来。单斜杠路径是公开
/// 推导，全世界都能算出私钥，这把钥从来没有安全性可言。
const DEV_ALICE_AURA: [u8; 32] = [
	0xd4, 0x35, 0x93, 0xc7, 0x15, 0xfd, 0xd3, 0x1c, 0x61, 0x14, 0x1a, 0xbd, 0x04, 0xa9, 0x9f, 0xd6,
	0x82, 0x2c, 0x85, 0x58, 0x85, 0x4c, 0xcd, 0xe3, 0x9a, 0x56, 0x84, 0xe7, 0xa5, 0x6d, 0xa2, 0x7d,
];

/// `//Alice` 的 ed25519 公钥。同样只用来做「主网是不是还停在公开开发密钥上」的
/// 判断 —— 实测 dev 链的 `Grandpa.Authorities` 存储里就是这个值。
const DEV_ALICE_GRANDPA: [u8; 32] = [
	0x88, 0xdc, 0x34, 0x17, 0xd5, 0x05, 0x8e, 0xc4, 0xb4, 0x50, 0x3e, 0x0c, 0x12, 0xea, 0x1a, 0x0a,
	0x89, 0xbe, 0x20, 0x0f, 0xe9, 0x89, 0x22, 0x42, 0x3d, 0x43, 0x34, 0x01, 0x4f, 0xa6, 0xb0, 0xee,
];

/// 主网 GRANDPA 最终性公钥（ed25519，32 字节）。
///
/// 由验证人自己用 `basalt-node key grandpa generate` 生成，私钥只写进节点
/// keystore（key type `gran`），**永远不进代码库、不进日志、不进对话**。
///
/// 当前值 ss58 `bahnm7rQZfK6EXBF3wFphnXJgbcnePZ8i7JGYEALPThJwang9`
/// （2026-12-11 生成并替换，不再是 `//Alice`）。
///
/// 为什么这条不能拖：`//Alice` 是 Substrate 众所周知的开发种子，任何人都能
/// 推导出私钥；单验证人集合下 1 票就是 100% 权重，等于最终性可被任意伪造。
/// 反过来，如果 keystore 里插的是自己的密钥、但这里还是 `//Alice`，那公钥
/// 不在权威集合里，GRANDPA 一票都投不出去，最终性永远停在创世。
///
/// 替换后的机制已实测（临时密钥对，同一代码路径）：出块到 #5、finalized 从
/// #0 推进到 #3，证明「非 `//Alice` 的 ed25519 密钥 + 同公钥进创世」能正常投票。
/// 换成真密钥后仍需验证人插钥重启，观察 `finalized` 是否推进。
///
/// 改这里 = 新 genesis hash。跟 Aura 一样，要同步 `build-spec` 和节点 keystore。
const BASALT_GRANDPA_AUTHORITY: [u8; 32] = [
	0x45, 0xd4, 0x24, 0xa7, 0xa8, 0x93, 0x37, 0x47, 0x6c, 0xeb, 0x60, 0xd4, 0x4d, 0x72, 0xfc, 0xb9,
	0xbd, 0xce, 0x8a, 0x75, 0x8a, 0x7d, 0x58, 0x72, 0x90, 0xbc, 0xef, 0xf6, 0x93, 0xbc, 0x3a, 0x5b,
];

/// 主网验证人集合。与 [`genesis_session_keys`] 的唯一区别是公钥来自上面的常量，
/// 而不是公开的开发 URI。
fn basalt_session_keys() -> crate::SessionKeys {
	crate::SessionKeys {
		aura: sp_consensus_aura::sr25519::AuthorityId::from(sr25519::Public::from_raw(
			BASALT_AURA_AUTHORITY,
		)),
		grandpa: sp_consensus_grandpa::AuthorityId::from(ed25519::Public::from_raw(
			BASALT_GRANDPA_AUTHORITY,
		)),
	}
}

fn genesis_template(
	endowed_accounts: Vec<AccountId>,
	treasury: TreasuryGenesis,
	tech_collective_members: Vec<AccountId>,
	extra_balances: Vec<(AccountId, u128)>,
	vesting_schedules: Vec<VestingScheduleTuple>,
	anchor_vesting_to_first_timestamp: bool,
	session_keys: crate::SessionKeys,
) -> Value {
	const ENDOWED_BALANCE_UNITS: u128 = 100_000;
	let mut balances = endowed_accounts
		.iter()
		.cloned()
		.map(|k| (k, ENDOWED_BALANCE_UNITS.saturating_mul(UNIT)))
		.collect::<Vec<_>>();
	// 「从团队预留里划出去的启动资金」总额，团队余额要相应扣减（见下方）。
	// 必须在 `extend` 消耗 `extra_balances` 之前算出来。
	let extra_total: u128 = extra_balances.iter().map(|(_, amount)| *amount).sum();
	balances.extend(extra_balances);

	// The pot must hold exactly the sum of all schedule totals plus its existential-
	// deposit buffer (asserted by the vesting pallet's genesis build). It is endowed
	// with at least the ED even when no schedules exist, so `create_schedule` works on
	// every chain from day one. Wormhole transfer proofs at block 1 derive from these
	// balances (including the pot); the pot is keyless so its leaf is unspendable.
	let mut vesting_total: u128 = 0;
	for (_, _, _, _, total) in &vesting_schedules {
		vesting_total = vesting_total
			.checked_add(*total)
			.expect("vesting genesis allocation overflows u128");
	}
	let pot_account = pallet_vesting::Pallet::<crate::Runtime>::pot_account_id();
	balances.push((
		pot_account,
		vesting_total
			.checked_add(EXISTENTIAL_DEPOSIT)
			.expect("vesting pot endowment overflows u128"),
	));

	// The free-claim pool must exist from block one: `pallet-freeclaim` pays out of
	// this account and holds no minting rights of its own. Its balance is what the
	// emission schedule divides down, so under-funding it silently shortens the
	// distribution instead of failing loudly.
	balances.push((pallet_freeclaim::Pallet::<crate::Runtime>::pool_account(), FREE_CLAIM_POOL));

	// 团队预留 12.5%（2.1M BSLT）。直接进创世余额，不走通胀、不走治理铸币，
	// 所以这 2.1M 从第一块起就计入 total_issuance，块奖励不会重复花它。
	//
	// `extra_balances` 是「从团队预留里划出去的启动资金」（目前只有主网给技术
	// 委员会委员的手续费），所以团队余额要相应扣减 —— 否则同一笔币会在两个
	// 地址上各算一次，总量就超过 16.8M 了。dev/testnet 传空数组，扣 0。
	balances.push((
		account_from_ss58(TEAM_RESERVE_ACCOUNT),
		TEAM_RESERVE
			.checked_sub(extra_total)
			.expect("extra_balances 超过团队预留，创世总量会变成负数"),
	));

	// 空投与生态建设 10%（2.1M BSLT）。同样直接进创世余额，但地址与团队预留
	// 分开：池子是「谁来了谁领」，这一份是「按计划花」，两者的动账节奏完全不同。
	balances.push((account_from_ss58(ECOSYSTEM_RESERVE_ACCOUNT), ECOSYSTEM_RESERVE));

	let config = RuntimeGenesisConfig {
		balances: BalancesConfig { balances, dev_accounts: None },
		// ---- 用户资产（index 17）：把 id 分配器打开 ----
		//
		// `pallet_assets` 的 `NextAssetId` 是 `Option<AssetId>`：为 `None` 时
		// `create` 里的 `if let Some(next_id)` 不成立，既不校验 id 也不自增，
		// 于是**任何人可以抢注任意 id**（包括 1、2、3 这些本该留给生态的号段）。
		//
		// 它没有 `set_next_id` extrinsic，只能在 genesis 里设。这里设成 1，
		// 之后每创建一笔资产自动 +1，id 冲突会直接报 `BadAssetId`。
		// 注意：`PoolAssets`（index 30）是另一个 instance，id 空间独立，不需要设。
		assets: pallet_assets::GenesisConfig::<crate::Runtime> {
			next_asset_id: Some(1),
			..Default::default()
		},
		// ---- Aura / GRANDPA / Session：出块权与最终性 ----
		// 只写 `session.keys`，不写 `aura.authorities` / `grandpa.authorities`。
		//
		// 原因是 `pallet_aura::initialize_authorities` 和
		// `pallet_grandpa::initialize` 都带
		// `assert!(Authorities::get().is_empty(), "Authorities are already initialized!")`。
		// 创世构建顺序是 Aura(25) → Grandpa(26) → Session(28)，Session 的
		// `on_genesis_session` 会把 keys 里的出块公钥写进这两个 pallet，
		// 所以只要两边都写就会 panic（实测报 "Authorities are already initialized!"）。
		//
		// 结论：**Session.keys 是验证人集合的唯一真相来源**，Aura 和 GRANDPA
		// 的 Authorities 都由它推导。增删验证人同理，走 Session 而不是这两个 pallet。
		session: pallet_session::GenesisConfig::<crate::Runtime> {
			keys: vec![(
				account_from_ss58(TEAM_RESERVE_ACCOUNT),
				account_from_ss58(TEAM_RESERVE_ACCOUNT),
				session_keys,
			)],
			non_authority_keys: vec![],
		},
		treasury_pallet: pallet_treasury::GenesisConfig::<crate::Runtime> {
			treasury_account: Some(treasury.account),
		},
		vesting: pallet_vesting::GenesisConfig::<crate::Runtime> {
			schedules: vesting_schedules
				.try_into()
				.expect("genesis vesting table exceeds pallet_vesting::MAX_GENESIS_SCHEDULES"),
			anchor_to_first_timestamp: anchor_vesting_to_first_timestamp,
		},
		..Default::default()
	};

	let mut v = serde_json::to_value(config).expect("Could not build genesis config.");
	if !tech_collective_members.is_empty() {
		let arr = tech_collective_members
			.iter()
			.map(|a| Value::String(a.to_ss58check_with_version(ss58_version())))
			.collect::<Vec<_>>();
		v.as_object_mut()
			.expect("RuntimeGenesisConfig serializes to a JSON object")
			.insert(TECH_COLLECTIVE_SEED_MEMBERS_KEY.into(), Value::Array(arr));
	}
	v
}

/// Testnet vesting table for `dev` and `heisenberg`: Bob holds two schedules
/// (exercises multi-schedule-per-account), Charlie one.
fn testnet_vesting_schedules() -> Vec<VestingScheduleTuple> {
	let accounts = dilithium_default_accounts();
	vec![
		(
			accounts[1].clone(),
			GENESIS_VESTING_START_MS,
			GENESIS_VESTING_CLIFF_MS,
			GENESIS_VESTING_END_MS,
			GENESIS_VESTING_TOTAL,
		),
		(
			accounts[1].clone(),
			GENESIS_VESTING_START_MS,
			GENESIS_VESTING_CLIFF_MS,
			GENESIS_VESTING_END_MS,
			GENESIS_VESTING_TOTAL,
		),
		(
			accounts[2].clone(),
			GENESIS_VESTING_START_MS,
			GENESIS_VESTING_CLIFF_MS,
			GENESIS_VESTING_END_MS,
			GENESIS_VESTING_TOTAL,
		),
	]
}

/// Dev additionally vests the keyless test wormhole address: it can never sign, so its
/// grants are claimable only via the permissionless third-party `claim` — exercising the
/// exact path wormhole beneficiaries rely on.
fn development_vesting_schedules() -> Vec<VestingScheduleTuple> {
	let mut schedules = testnet_vesting_schedules();
	schedules.push((
		test_wormhole_account(),
		GENESIS_VESTING_START_MS,
		GENESIS_VESTING_CLIFF_MS,
		GENESIS_VESTING_END_MS,
		GENESIS_VESTING_TOTAL,
	));
	schedules
}

fn log_vesting_schedules(preset: &str, schedules: &[VestingScheduleTuple]) {
	let ss58 = ss58_version();
	let pot = pallet_vesting::Pallet::<crate::Runtime>::pot_account_id();
	log::info!("[{preset}] 🪙 Vesting pot: {:?}", pot.to_ss58check_with_version(ss58));
	for (beneficiary, start, cliff, end, total) in schedules {
		log::info!(
			"[{preset}] 🪙 Vesting: {:?} total={total} start={start} cliff={cliff} end={end}",
			beneficiary.to_ss58check_with_version(ss58),
		);
	}
}

fn log_genesis_accounts(
	preset: &str,
	endowed: &[AccountId],
	treasury_account: &AccountId,
	treasury_signers: &[AccountId],
	tech_collective: &[AccountId],
) {
	let ss58 = ss58_version();
	for account in endowed {
		log::info!("[{preset}] 💰 Endowed: {:?}", account.to_ss58check_with_version(ss58));
	}
	log::info!("[{preset}] 🏦 Treasury: {:?}", treasury_account.to_ss58check_with_version(ss58));
	for signer in treasury_signers {
		log::info!("[{preset}] 🔑 Treasury signer: {:?}", signer.to_ss58check_with_version(ss58));
	}
	for member in tech_collective {
		log::info!("[{preset}] 🏛️  Tech collective: {:?}", member.to_ss58check_with_version(ss58));
	}
}

/// Return the development genesis config.
pub fn development_config_genesis() -> Value {
	let mut endowed_accounts = dilithium_default_accounts();
	let test_account = test_wormhole_account();
	endowed_accounts.push(test_account.clone());
	let treasury_account = development_treasury_account();
	let tech_collective = development_tech_collective_seed();
	log_genesis_accounts(
		"dev",
		&endowed_accounts,
		&treasury_account,
		&dilithium_default_accounts(),
		&tech_collective,
	);
	log::info!("[dev] 🕳️  Test ZK: {:?}", test_account.to_ss58check_with_version(ss58_version()));
	let vesting_schedules = development_vesting_schedules();
	log_vesting_schedules("dev", &vesting_schedules);

	#[cfg(feature = "runtime-benchmarks")]
	{
		use crate::Runtime;
		use frame_benchmarking::v2::{account, whitelisted_caller};
		use pallet_multisig::Pallet as Multisig;

		const SEED: u32 = 0;
		let caller = whitelisted_caller::<AccountId>();
		let signer1 = account::<AccountId>("signer1", 0, SEED);
		let signer2 = account::<AccountId>("signer2", 1, SEED);
		let mut signers = vec![caller, signer1, signer2];
		signers.sort();
		let multisig_address = Multisig::<Runtime>::derive_multisig_address(&signers, 2, 0);
		let guardian = crystal_alice().into_account();
		let delay = 10u32;

		let rt_genesis = pallet_reversible_transfers::GenesisConfig::<Runtime> {
			initial_high_security_accounts: vec![(multisig_address, guardian, delay)],
		};

		let treasury = TreasuryGenesis { account: treasury_account };
		let mut template_value = genesis_template(
			endowed_accounts,
			treasury,
			tech_collective,
			vec![],
			vesting_schedules,
			false,
			genesis_session_keys(),
		);
		// `genesis_template` adds a chain-spec-only field that `RuntimeGenesisConfig` cannot
		// deserialize; strip it before deserializing, then restore it on the returned JSON so
		// `build_state` still seeds the tech collective (otherwise a benchmark dev chain starts
		// with an empty collective and nobody can pass RootOrMemberForTechReferendaOrigin).
		let tech_collective_members = template_value
			.as_object_mut()
			.expect("RuntimeGenesisConfig serializes to a JSON object")
			.remove(TECH_COLLECTIVE_SEED_MEMBERS_KEY);
		let mut config: RuntimeGenesisConfig =
			serde_json::from_value(template_value).expect("genesis_template returns valid config");
		config.reversible_transfers = rt_genesis;
		let mut out = serde_json::to_value(config).expect("Could not build genesis config.");
		if let Some(members) = tech_collective_members {
			out.as_object_mut()
				.expect("RuntimeGenesisConfig serializes to a JSON object")
				.insert(TECH_COLLECTIVE_SEED_MEMBERS_KEY.into(), members);
		}
		return out;
	}

	#[cfg(not(feature = "runtime-benchmarks"))]
	{
		let treasury = TreasuryGenesis { account: treasury_account };
		genesis_template(
			endowed_accounts,
			treasury,
			tech_collective,
			vec![],
			vesting_schedules,
			false,
			genesis_session_keys(),
		)
	}
}

pub fn heisenberg_config_genesis() -> Value {
	let endowed_accounts = dilithium_default_accounts();
	let treasury_signers = heisenberg_treasury_signers();
	let tech_collective = heisenberg_tech_collective_seed();
	let treasury_account = heisenberg_treasury_account();
	log_genesis_accounts(
		"heisenberg",
		&endowed_accounts,
		&treasury_account,
		&treasury_signers,
		&tech_collective,
	);
	let vesting_schedules = testnet_vesting_schedules();
	log_vesting_schedules("heisenberg", &vesting_schedules);
	let treasury = TreasuryGenesis { account: treasury_account };
	genesis_template(
		endowed_accounts,
		treasury,
		tech_collective,
		vec![],
		vesting_schedules,
		false,
		genesis_session_keys(),
	)
}

fn planck_faucet_account() -> AccountId {
	account_from_ss58("qzka7DZXAT7GnzgXQfxiSwrPKRWgW6m6G89QRsQiLThThZ6Cw")
}

fn planck_treasury_signers() -> Vec<AccountId> {
	vec![
		account_from_ss58("qzoRRfx5bUSdq2YWSXBXrmFFSwe24bNSUoMu3Vhz5hrtPri7D"),
		account_from_ss58("qzkscJp9ofGZzQbhAdySSNx3pmfKBDq9vqdfT8ZHNjp4GiwFq"),
		account_from_ss58("qzjxqVV6hzauZkBPBvvMxVv1o7ifp2XZj1J1qLTnze3yh7uhu"),
	]
}

fn planck_treasury_account() -> AccountId {
	Multisig::<crate::Runtime>::derive_multisig_address(&planck_treasury_signers(), 2, 0)
}

/// Parses genesis JSON, removes `TECH_COLLECTIVE_SEED_MEMBERS_KEY` if present, and returns
/// serialized config for [`frame_support::genesis_builder_helper::build_state`] plus the optional
/// member list.
///
/// # Trust model (deliberately no size limits)
///
/// This runs inside the `GenesisBuilder` runtime API, which is only invoked by the node
/// operator's own tooling (chain-spec building / genesis initialization) with the chain
/// spec that operator chose to launch. It is not reachable by network peers or on a
/// running chain. Whoever supplies this JSON already controls *everything* about the
/// chain being built — balances, keys, code — so input-size bounds here would not
/// protect anyone: an oversized or hostile genesis can only stall the chain of the
/// operator who supplied it. This matches upstream Substrate, whose `build_state`
/// helper deserializes the full unbounded config the same way.
///
/// The same reasoning covers failure semantics: semantically invalid genesis data
/// (duplicate balance entries, sub-ED endowments, ...) *panics* inside the pallets'
/// `BuildGenesisConfig::build` rather than returning `Err`. That is FRAME's design —
/// `build` returns `()` and has no error channel; only JSON deserialization (which runs
/// before the trait) can return `Err`. The panics are inherited verbatim from upstream
/// Substrate and are the intended fail-fast: they abort the operator's own chain-spec
/// build with the assertion message, and the failed build's candidate storage is
/// discarded, so nothing half-built can persist.
pub fn prepare_genesis_build_input(
	config: Vec<u8>,
) -> Result<(Vec<u8>, Option<Vec<AccountId>>), String> {
	let mut value: Value =
		serde_json::from_slice(&config).map_err(|e| alloc::format!("genesis JSON: {e}"))?;
	let obj = value
		.as_object_mut()
		.ok_or_else(|| "genesis config JSON must be an object".to_string())?;
	let raw = obj.remove(TECH_COLLECTIVE_SEED_MEMBERS_KEY);
	let members = match raw {
		Some(v) => Some(parse_tech_collective_members_array(v)?),
		None => None,
	};
	let out = serde_json::to_vec(&value).map_err(|e| alloc::format!("{e}"))?;
	Ok((out, members))
}

fn parse_tech_collective_members_array(v: Value) -> Result<Vec<AccountId>, String> {
	let arr = v.as_array().ok_or_else(|| {
		alloc::format!("{TECH_COLLECTIVE_SEED_MEMBERS_KEY} must be a JSON array of SS58 strings")
	})?;
	let mut out = Vec::with_capacity(arr.len());
	for el in arr {
		let s = el
			.as_str()
			.ok_or_else(|| "tech collective seed member must be an SS58 string".to_string())?;
		let (account, _) = AccountId::from_ss58check_with_version(s).map_err(|e| {
			alloc::format!("invalid SS58 in {TECH_COLLECTIVE_SEED_MEMBERS_KEY}: {e:?}")
		})?;
		out.push(account);
	}
	Ok(out)
}

/// Seed tech collective members at genesis. Call after `build_state` when the genesis JSON
/// included `TECH_COLLECTIVE_SEED_MEMBERS_KEY`.
///
/// The member list is caller-supplied via the genesis JSON, so adding can fail (duplicate
/// entries, accounts already members, `MaxMemberCount` exceeded). Failures are returned as
/// `Err(String)` for `build_state` to surface through `sp_genesis_builder::Result` instead
/// of trapping the runtime call.
pub fn seed_tech_collective(members: &[AccountId]) -> Result<(), String> {
	if members.is_empty() {
		return Ok(());
	}
	if members.len() < MIN_TECH_COLLECTIVE_MEMBERS {
		return Err(alloc::format!(
			"tech collective seed has {} members; the governance curves require at least {}",
			members.len(),
			MIN_TECH_COLLECTIVE_MEMBERS
		));
	}
	log::info!("🏛️ Seeding tech collective with {} members", members.len());
	let ss58 = ss58_version();
	for member in members {
		log::info!(
			"🏛️ Adding tech collective member: {:?}",
			member.to_ss58check_with_version(ss58)
		);
		pallet_ranked_collective::Pallet::<crate::Runtime>::do_add_member_to_rank(
			member.clone(),
			0,
			false,
		)
		.map_err(|e| {
			alloc::format!(
				"failed to seed tech collective member {}: {e:?}",
				member.to_ss58check_with_version(ss58)
			)
		})?;
	}
	Ok(())
}

/// Balance each Planck treasury signer is seeded with: one multisig creation plus
/// the first proposal at the configured (`FEE_SCALE`-scaled) prices — `MultisigFee`
/// and the proposal fee burned, `ProposalDeposit` reserved — plus the transient
/// `MaxInnerCallWeight` inclusion-fee prepay `propose` declares (refunded
/// post-dispatch, but free balance must cover it at inclusion), the existential
/// deposit, and scaled headroom for base/length fees. Derived so turning the fee
/// dial cannot strand treasury bootstrap.
pub fn treasury_signer_seed(signers_count: u32) -> crate::Balance {
	use crate::configs::{MaxInnerCallWeight, MultisigFee, ProposalDeposit, ScaledIdentityFee};
	use frame_support::weights::WeightToFee;
	MultisigFee::get() +
		Multisig::<crate::Runtime>::proposal_fee(signers_count) +
		ProposalDeposit::get() +
		ScaledIdentityFee::weight_to_fee(&MaxInnerCallWeight::get()) +
		EXISTENTIAL_DEPOSIT +
		crate::scale_fee(100 * crate::MILLI_UNIT)
}

/// Deposits a tech collective member needs to submit one referendum of the maximum proposal
/// size and place its decision deposit, plus scaled headroom for fees. Derived so turning
/// the deposit dial cannot strand a genesis-seeded collective member.
pub fn tech_referendum_cost() -> crate::Balance {
	use crate::{
		configs::{MaxReferendaProposalSize, ReferendumSubmissionDeposit},
		governance::definitions::{preimage_amount, TECH_COLLECTIVE_DECISION_DEPOSIT},
	};
	use frame_support::traits::Footprint;
	let max_preimage_deposit =
		preimage_amount(Footprint { count: 1, size: u64::from(MaxReferendaProposalSize::get()) });
	ReferendumSubmissionDeposit::get()
		.saturating_add(TECH_COLLECTIVE_DECISION_DEPOSIT)
		.saturating_add(max_preimage_deposit)
		.saturating_add(crate::scale_fee(100 * crate::MILLI_UNIT))
}

pub fn planck_config_genesis() -> Value {
	let treasury_signers = planck_treasury_signers();
	let tech_collective = planck_tech_collective_seed();
	let treasury_account = planck_treasury_account();
	let endowed_accounts = vec![planck_faucet_account()];
	let seed = treasury_signer_seed(treasury_signers.len() as u32);
	let signer_fee_seed: Vec<_> = treasury_signers.iter().cloned().map(|a| (a, seed)).collect();
	log_genesis_accounts(
		"planck",
		&endowed_accounts,
		&treasury_account,
		&treasury_signers,
		&tech_collective,
	);
	// No vesting allocations on Planck; the pot still receives its ED buffer so
	// `create_schedule` works post-genesis.
	log_vesting_schedules("planck", &[]);
	let treasury = TreasuryGenesis { account: treasury_account };
	genesis_template(
		endowed_accounts,
		treasury,
		tech_collective,
		signer_fee_seed,
		vec![],
		false,
		genesis_session_keys(),
	)
}

/// Mainnet genesis: the 27% TGE mint from `mainnet_vesting` — its vesting table, the
/// `SEED` endowments for the treasurers and the tech collective, and the treasury multisig
/// derived from the treasurers. Refuses to build until `mainnet_vesting::FINALIZED`.
pub fn mainnet_config_genesis() -> Value {
	let treasury_signers = mainnet_vesting::treasurers();
	let tech_collective = mainnet_vesting::tech_collective();
	let treasury_account = mainnet_vesting::treasury_account();
	let extra_balances = mainnet_vesting::seed_balances();
	let seeded: Vec<AccountId> = extra_balances.iter().map(|(who, _)| who.clone()).collect();
	log_genesis_accounts(
		MAINNET_RUNTIME_PRESET,
		&seeded,
		&treasury_account,
		&treasury_signers,
		&tech_collective,
	);
	let vesting_schedules = mainnet_vesting::schedules();
	log_vesting_schedules(MAINNET_RUNTIME_PRESET, &vesting_schedules);
	let treasury = TreasuryGenesis { account: treasury_account };
	genesis_template(
		vec![],
		treasury,
		tech_collective,
		extra_balances,
		vesting_schedules,
		true,
		genesis_session_keys(),
	)
}

/// Basalt mainnet genesis: 12.6M free-claim pool + 2.1M team + 2.1M ecosystem.
///
/// [`genesis_template`] already injects the pool, the team reserve and the
/// ecosystem reserve unconditionally, so this preset deliberately passes empty
/// endowed / vesting / tech-collective lists. Genesis issuance is therefore
/// exactly 16.8M BSLT, and because block rewards are switched off that is also
/// the final supply.
///
/// This is the opposite of [`mainnet_config_genesis`], which layers the upstream
/// Quantus allocation table on top and would push supply past the ceiling.
pub fn basalt_config_genesis() -> Value {
	let team = account_from_ss58(TEAM_RESERVE_ACCOUNT);
	let collective: Vec<AccountId> = BASALT_TECH_COLLECTIVE
		.iter()
		.map(|ss58| account_from_ss58(ss58))
		.collect();
	log_genesis_accounts(BASALT_RUNTIME_PRESET, &[], &team, &[], &collective);
	if BASALT_AURA_AUTHORITY == DEV_ALICE_AURA {
		log::error!(
			"🔴 主网创世仍在使用公开的开发出块密钥 `//Alice`。\
			 任何拿到源码的人都能为这条链签出块。\
			 请把 BASALT_AURA_AUTHORITY 换成验证人自己生成的 sr25519 公钥后重新编译。"
		);
	}
	if BASALT_GRANDPA_AUTHORITY == DEV_ALICE_GRANDPA {
		log::error!(
			"🔴 主网创世的 GRANDPA 权威仍是 `//Alice` 的公开 ed25519 公钥。\
			 单验证人集合下 1 票就是 100% 权重，任何人都能伪造最终性。\
			 请执行 `basalt-node key grandpa generate`，把 hex 公钥填进 \
			 BASALT_GRANDPA_AUTHORITY 后重新编译。"
		);
	}
	// 推广授权（能发 1–5 BSLT 档额度的那个钥）必须是**专用热钥**，绝不能是团队冷钥。
	// 一旦两者相同，就等于把 210 万 BSLT 的私钥放到一台 24 小时联网的服务器上。
	if crate::configs::PromotionAuthority::get() == team {
		log::error!(
			"🔴 推广授权地址等于团队预留地址（{}）。\
			 这会把团队冷钥放到热路径上：验证推文的那个服务必须持有它才能 grant_promotion。\
			 请把 runtime/src/configs/mod.rs 里的 PromotionAuthority 换成专用热钱包地址后重新编译。",
			TEAM_RESERVE_ACCOUNT
		);
	}
	// 出块津贴从生态池扣款。两处地址必须一致，否则津贴会从一个空账户里扣，
	// 每块都静默失败（日志里只有一行 warn）。
	if crate::configs::EcosystemReserveAccount::get() != account_from_ss58(ECOSYSTEM_RESERVE_ACCOUNT) {
		log::error!(
			"🔴 出块津贴资金来源（EcosystemReserveAccount）和 genesis 里的生态池地址\
			 （{}）不一致，津贴会全部发不出去。",
			ECOSYSTEM_RESERVE_ACCOUNT
		);
	}

	// 津贴按「生态池余额 / 除数」发放，除数直接决定衰减速度。这里把半衰期换算成
	// 年，落在 1–30 年之外就报红字——这条检查的意义是：改参数时一定会看到后果，
	// 而不是等跑了几个月才发现池子见底或者作者收入约等于零。
	{
		let divisor = crate::configs::AuthorStipendDivisor::get();
		let tenths_of_a_year = stipend_half_life_tenths_of_a_year(divisor);
		let initial = ECOSYSTEM_RESERVE / divisor;
		if tenths_of_a_year < 10 {
			log::error!(
				"🔴 出块津贴半衰期只有 {}.{} 年（除数 {}），生态池会在一年内掉一半。",
				tenths_of_a_year / 10,
				tenths_of_a_year % 10,
				divisor
			);
		} else if tenths_of_a_year > 300 {
			log::error!(
				"🔴 出块津贴半衰期超过 30 年（除数 {}），作者每块只能拿到约 {} planck，\
				 收入接近于零。",
				divisor,
				initial
			);
		}
		if initial == 0 {
			log::error!(
				"🔴 出块津贴初值算出来是 0：生态池 {} / 除数 {} 向下取整为 0，\
				 出块人一分钱都拿不到。",
				ECOSYSTEM_RESERVE,
				divisor
			);
		}
	}
	// 每人预置 1 BSLT 启动手续费，从团队预留划出（总量不变）。
	//
	// 空委员会是致命的：`AuthorizeUpgradeOrigin` 的两条路（Root / FastUpgrade）
	// 都只能由公投产生，而提公投要求提交者是现任委员。创世 0 个委员意味着
	// 这条链上线后**永远无法升级**，出 bug 都修不了；`ValidatorSet.set_validators`
	// 也一样按不动。所以主网创世必须带上成员。
	let collective_seed: Vec<(AccountId, u128)> = collective
		.iter()
		.map(|who| (who.clone(), TECH_COLLECTIVE_SEED_BALANCE))
		.collect();

	genesis_template(
		vec![],
		TreasuryGenesis { account: team },
		collective,
		collective_seed,
		vec![],
		false,
		basalt_session_keys(),
	)
}

/// Provides the JSON representation of predefined genesis config for given `id`.
pub fn get_preset(id: &PresetId) -> Option<Vec<u8>> {
	let patch = match id.as_ref() {
		sp_genesis_builder::DEV_RUNTIME_PRESET => development_config_genesis(),
		HEISENBERG_RUNTIME_PRESET => heisenberg_config_genesis(),
		PLANCK_RUNTIME_PRESET => planck_config_genesis(),
		BASALT_RUNTIME_PRESET => basalt_config_genesis(),
		_ => return None,
	};
	Some(
		serde_json::to_string(&patch)
			.expect("serialization to json is expected to work. qed.")
			.into_bytes(),
	)
}

pub(crate) fn account_from_ss58(ss58: &str) -> AccountId {
	AccountId::from_ss58check_with_version(ss58)
		.expect("Failed to decode SS58 address")
		.0
}

/// List of supported presets.
pub fn preset_names() -> Vec<PresetId> {
	let names = vec![
		PresetId::from(sp_genesis_builder::DEV_RUNTIME_PRESET),
		PresetId::from(HEISENBERG_RUNTIME_PRESET),
		PresetId::from(PLANCK_RUNTIME_PRESET),
		PresetId::from(BASALT_RUNTIME_PRESET),
	];
	names
}

#[cfg(test)]
mod tests {
	use super::{mainnet_vesting, *};
	use sp_runtime::BuildStorage;

	/// 推广档的授权账户必须是**真实生成、私钥有人持有**的账户。
	///
	/// 2026-12-11 之前这里是一个凭空写死的 32 字节值，谁都没有私钥，
	/// 于是 `grant_promotion` 永远调不通、1–5 BSLT 那一档永远发不出去，
	/// 而链上看起来一切正常。这个测试把「地址是哪一把」钉死，换钥时必须
	/// 同步改这里，改动会被 review 看到。
	#[test]
	fn promotion_authority_is_the_generated_verifier_account() {
		let authority = crate::configs::PromotionAuthority::get();
		let bytes: &[u8] = authority.as_ref();
		let expected: [u8; 32] = [
			0xa4, 0xe3, 0x34, 0x7b, 0x20, 0xe8, 0x3e, 0x07, 0xe3, 0x92, 0x0e, 0x7f, 0x9e, 0xea, 0xb2,
			0xa6, 0x8d, 0xb3, 0x60, 0x68, 0x64, 0x38, 0x37, 0x9f, 0x6e, 0x4e, 0x7e, 0x29, 0xce, 0xb3,
			0xd9, 0xa3,
		];
		assert_eq!(
			bytes,
			&expected[..],
			"推广授权账户变了：确认新钥的助记词已离线保存，再改这个断言"
		);
	}

	#[test]
	fn seed_tech_collective_rejects_undersized_seed() {
		let too_few: Vec<AccountId> = (0..(MIN_TECH_COLLECTIVE_MEMBERS as u8 - 1))
			.map(|i| AccountId::new([i; 32]))
			.collect();
		assert!(seed_tech_collective(&too_few).is_err());
		// An absent seed (empty) stays valid: it just means the collective is not seeded here.
		assert!(seed_tech_collective(&[]).is_ok());
	}

	#[test]
	fn all_presets_meet_the_tech_collective_floor() {
		for seed in [
			development_tech_collective_seed(),
			heisenberg_tech_collective_seed(),
			planck_tech_collective_seed(),
		] {
			assert!(seed.len() >= MIN_TECH_COLLECTIVE_MEMBERS);
		}
		assert!(mainnet_vesting::TECH_COLLECTIVE.len() >= MIN_TECH_COLLECTIVE_MEMBERS);
		assert_eq!(
			BASALT_TECH_COLLECTIVE.len(),
			MIN_TECH_COLLECTIVE_MEMBERS,
			"主网委员名单必须正好等于治理曲线要求的下限"
		);
	}

	/// 这两个常量是「主网是否还停在公开开发密钥上」的唯一判据。
	///
	/// 值写错 → `basalt_config_genesis` 里的红字守卫永远不触发 → 用 `//Alice`
	/// 上线也不会报警。之前 `DEV_ALICE_AURA` 就是错的（写成了
	/// `0xd6c71059…755e`，真实派生是 `0xd43593c7…6da27d`），守卫形同虚设。
	/// 这条测试把两个常量钉死在实际派生结果上。
	#[test]
	fn dev_authority_constants_match_the_alice_derivation() {
		use sp_core::crypto::ByteArray;
		assert_eq!(
			dev_aura_authority().to_raw_vec(),
			DEV_ALICE_AURA.to_vec(),
			"DEV_ALICE_AURA 必须等于 //Alice 的 sr25519 公钥"
		);
		assert_eq!(
			dev_grandpa_authority().to_raw_vec(),
			DEV_ALICE_GRANDPA.to_vec(),
			"DEV_ALICE_GRANDPA 必须等于 //Alice 的 ed25519 公钥"
		);
	}

	/// 2020-01-01 and 2100-01-01 UTC, sanity bounds for genesis vesting dates.
	const YEAR_2020_MS: u64 = 1_577_836_800_000;
	const YEAR_2100_MS: u64 = 4_102_444_800_000;

	#[test]
	fn days_ms_is_exact() {
		assert_eq!(days_ms(1), 86_400_000);
		assert_eq!(days_ms(365), 31_536_000_000);
	}

	/// 津贴半衰期的换算必须和文档里写的一致，否则创世守卫会放过错误参数。
	#[test]
	fn stipend_half_life_matches_the_documented_schedule() {
		let d = crate::configs::AuthorStipendDivisor::get();

		// 线上取值：3.0 年半衰期
		assert_eq!(stipend_half_life_tenths_of_a_year(d), 30, "应当对应 3.0 年半衰期");

		// 除数缩小 10 倍 → 半衰期 0.3 年，必须触发「太快」告警
		assert!(stipend_half_life_tenths_of_a_year(d / 10) < 10);

		// 除数放大 10 倍 → 30 年，刚好在「太慢」边界上，不报警
		assert_eq!(stipend_half_life_tenths_of_a_year(d * 10), 300);

		// 初值不能取整到 0，否则作者一分钱拿不到
		assert!(ECOSYSTEM_RESERVE / d > 0);
	}

	#[test]
	fn utc_midnight_ms_matches_known_epochs() {
		assert_eq!(utc_midnight_ms(1970, 1, 1), 0);
		assert_eq!(utc_midnight_ms(2000, 3, 1), 951_868_800_000);
		assert_eq!(utc_midnight_ms(2024, 2, 29), 1_709_164_800_000);
		// Each documented vesting epoch, pinned to its independently derived value.
		assert_eq!(GENESIS_VESTING_START_MS, 1_785_888_000_000); // 2026-08-05 UTC
	}

	#[test]
	fn genesis_vesting_times_are_sane() {
		assert_eq!(GENESIS_VESTING_START_MS % MILLIS_PER_DAY, 0, "start must be midnight UTC");
		assert!(GENESIS_VESTING_START_MS > YEAR_2020_MS);
		assert!(GENESIS_VESTING_START_MS < YEAR_2100_MS);
		assert!(GENESIS_VESTING_START_MS <= GENESIS_VESTING_CLIFF_MS);
		assert!(GENESIS_VESTING_CLIFF_MS <= GENESIS_VESTING_END_MS);
		assert!(GENESIS_VESTING_START_MS < GENESIS_VESTING_END_MS);
	}

	/// Every shipped preset must build genesis storage, including the vesting pallet's
	/// pot-balance assertions. Wormhole transfer proofs need no preset entry: they are
	/// derived from genesis balances at block 1.
	#[test]
	fn all_presets_build_genesis_storage() {
		for id in preset_names() {
			let bytes = get_preset(&id).expect("listed preset must resolve");
			let (config_bytes, _members) = prepare_genesis_build_input(bytes)
				.unwrap_or_else(|e| panic!("preset {:?}: invalid genesis JSON: {e}", id));
			let config: RuntimeGenesisConfig = serde_json::from_slice(&config_bytes)
				.unwrap_or_else(|e| panic!("preset {:?} must deserialize: {e}", id));
			config
				.build_storage()
				.unwrap_or_else(|e| panic!("preset {:?} must build genesis storage: {e:?}", id));
		}
	}

	/// The vesting pot's genesis endowment must exactly cover the schedule table.
	#[test]
	fn preset_pot_endowment_matches_schedules() {
		let raw = get_preset(&PresetId::from(HEISENBERG_RUNTIME_PRESET)).expect("preset exists");
		let (json, _) = prepare_genesis_build_input(raw).expect("well-formed");
		let config: RuntimeGenesisConfig = serde_json::from_slice(&json).expect("deserializes");
		let pot = pallet_vesting::Pallet::<crate::Runtime>::pot_account_id();
		let pot_balance = config
			.balances
			.balances
			.iter()
			.find(|(who, _)| *who == pot)
			.map(|(_, amount)| *amount)
			.expect("pot must be endowed");
		let schedule_sum: u128 =
			config.vesting.schedules.iter().map(|(_, _, _, _, total)| *total).sum();
		assert_eq!(pot_balance, schedule_sum + EXISTENTIAL_DEPOSIT);
	}

	/// Pin the known testnet/dev vesting tables (and their schedule counts) to the
	/// published cliff constants. Regression: Bob's second schedule shipped with the
	/// start timestamp in its cliff field, so it accrued linearly from day 0 in both
	/// `dev` and `heisenberg` instead of honoring the 90-day lock.
	///
	/// Counts are exact per preset: a `>= 4` floor would let a heisenberg drop slip
	/// through because `dev` alone contributes 4. The 90-day pin applies only to
	/// schedules that use [`GENESIS_VESTING_START_MS`]; a future allocation table
	/// that ships a different start/cliff pair is checked only for structural
	/// validity (`start <= cliff < end`).
	#[test]
	fn preset_vesting_schedules_enforce_the_published_cliff() {
		let expected: Vec<(&str, usize)> = vec![
			(sp_genesis_builder::DEV_RUNTIME_PRESET, 4),
			(HEISENBERG_RUNTIME_PRESET, 3),
			(PLANCK_RUNTIME_PRESET, 0),
			// Basalt 主网不发 vesting：创世只有 4 个账户、没有锁仓表。
			// 上游的 `MAINNET_RUNTIME_PRESET` 已被 `basalt` 取代，不再注册。
			(BASALT_RUNTIME_PRESET, 0),
		];
		let mut total = 0usize;
		for &(name, expected_count) in &expected {
			let id = PresetId::from(name);
			let raw = get_preset(&id).expect("listed preset must resolve");
			let (json, _) = prepare_genesis_build_input(raw).expect("well-formed");
			let config: RuntimeGenesisConfig = serde_json::from_slice(&json).expect("deserializes");
			assert_eq!(
				config.vesting.schedules.len(),
				expected_count,
				"preset {id:?}: unexpected vesting schedule count"
			);
			for (who, start, cliff, end, _) in &config.vesting.schedules {
				assert!(
					start <= cliff,
					"preset {id:?}: schedule for {who:?} must not cliff before it starts"
				);
				assert!(cliff < end, "preset {id:?}: cliff must precede the vesting end");
				if *start == GENESIS_VESTING_START_MS {
					assert_eq!(
						*cliff, GENESIS_VESTING_CLIFF_MS,
						"preset {id:?}: schedule for {who:?} using the published start \
						 must lock until GENESIS_VESTING_CLIFF_MS (start + 90 days)"
					);
				}
			}
			total += config.vesting.schedules.len();
		}
		let expected_total: usize = expected.iter().map(|(_, count)| count).sum();
		assert_eq!(
			total, expected_total,
			"per-preset vesting schedule counts must sum to the pinned total"
		);
	}

	/// 上游 Quantus 主网分配表（27% TGE + vesting）在本分叉里**不再发行**：
	/// `get_preset` 没有 `mainnet` 这个 arm，创世改由 `basalt` preset 产出。
	/// 这个测试保留是为了留下「上游表长什么样」的参照，跑不起来是预期结果，
	/// 因此 `#[ignore]`。要恢复上游分配时，先把 `mainnet` 加回 `get_preset` 再取消 ignore。
	#[test]
	#[ignore = "上游 mainnet preset 已被 basalt 取代，不再注册"]
	fn mainnet_preset_is_gated_until_vesting_is_finalized() {
		let minted_total = mainnet_vesting::GENESIS_ALLOCATION + EXISTENTIAL_DEPOSIT;
		if mainnet_vesting::FINALIZED {
			let raw = get_preset(&PresetId::from(MAINNET_RUNTIME_PRESET)).expect("preset exists");
			let (json, members) = prepare_genesis_build_input(raw).expect("well-formed");
			let config: RuntimeGenesisConfig = serde_json::from_slice(&json).expect("deserializes");
			let tech_collective = mainnet_vesting::tech_collective();
			assert_eq!(
				members.expect("tech collective must be seeded").len(),
				tech_collective.len()
			);
			let treasury = config.treasury_pallet.treasury_account.clone().expect("treasury");
			assert_eq!(treasury, mainnet_vesting::treasury_account());
			assert!(
				config.balances.balances.iter().all(|(who, _)| *who != treasury),
				"treasury holds no liquid genesis balance"
			);
			for who in mainnet_vesting::treasurers().iter().chain(&tech_collective) {
				let seed = config
					.balances
					.balances
					.iter()
					.find(|(account, _)| account == who)
					.map(|(_, amount)| *amount)
					.expect("seeded account must have a genesis balance");
				assert_eq!(seed, mainnet_vesting::SEED);
			}
			assert_eq!(config.vesting.schedules.len(), mainnet_vesting::schedules().len());
			assert_eq!(
				config.vesting.schedules.iter().filter(|(who, ..)| *who == treasury).count(),
				2
			);
			assert!(config.vesting.anchor_to_first_timestamp);
			let minted: u128 = config.balances.balances.iter().map(|(_, amount)| *amount).sum();
			assert_eq!(minted, minted_total);
			let storage = config.build_storage().expect("finalized mainnet genesis must build");
			sp_io::TestExternalities::new(storage).execute_with(|| {
				assert_eq!(pallet_balances::TotalIssuance::<crate::Runtime>::get(), minted_total);
			});
		} else {
			assert!(preset_names()
				.iter()
				.all(|id| AsRef::<str>::as_ref(id) != MAINNET_RUNTIME_PRESET));
			assert!(std::panic::catch_unwind(mainnet_config_genesis).is_err());
		}
	}

	/// Basalt 主网的创世账本必须能被**真正构建出来**，而不只是「JSON 里写着」。
	///
	/// 写这条测试的原因：`build-spec` 打印的是 patch JSON，链上状态是
	/// `build_storage()` 的产物，两者是不同路径。只核对 JSON 等于没验证——
	/// 创世里少一个账户，链起来就是一条空账本的链，而且没有任何报错。
	#[test]
	fn basalt_genesis_builds_the_documented_ledger() {
		use sp_core::Get as _;

		let raw =
			get_preset(&PresetId::from(BASALT_RUNTIME_PRESET)).expect("basalt preset exists");
		let (json, members) = prepare_genesis_build_input(raw).expect("well-formed");
		let members = members.expect("basalt 主网必须预置技术委员会成员");
		assert_eq!(
			members.len(),
			MIN_TECH_COLLECTIVE_MEMBERS,
			"委员数量必须达到治理曲线要求的下限"
		);
		let config: RuntimeGenesisConfig = serde_json::from_slice(&json).expect("deserializes");

		let team = account_from_ss58(TEAM_RESERVE_ACCOUNT);
		let eco = account_from_ss58(ECOSYSTEM_RESERVE_ACCOUNT);
		let pool = pallet_freeclaim::Pallet::<crate::Runtime>::pool_account();
		let pot = pallet_vesting::Pallet::<crate::Runtime>::pot_account_id();
		// 委员的启动手续费从团队预留划出，所以团队余额要相应减少。
		let collective_total = TECH_COLLECTIVE_SEED_BALANCE * MIN_TECH_COLLECTIVE_MEMBERS as u128;

		let amount_of = |who: &AccountId| {
			config
				.balances
				.balances
				.iter()
				.find(|(account, _)| account == who)
				.map(|(_, amount)| *amount)
		};

		assert_eq!(amount_of(&pool), Some(FREE_CLAIM_POOL), "领取池 12.6M");
		assert_eq!(
			amount_of(&team),
			Some(TEAM_RESERVE - collective_total),
			"团队预留 2.1M 减去委员启动费"
		);
		assert_eq!(amount_of(&eco), Some(ECOSYSTEM_RESERVE), "生态池 2.1M");
		// 没有 vesting 表时，金库只留一个 ED，不能凭空多出余额。
		assert_eq!(amount_of(&pot), Some(EXISTENTIAL_DEPOSIT), "金库只留 ED");
		for member in &members {
			assert_eq!(
				amount_of(member),
				Some(TECH_COLLECTIVE_SEED_BALANCE),
				"每个委员预置 1 BSLT 启动手续费"
			);
		}
		assert_eq!(
			config.balances.balances.len(),
			4 + MIN_TECH_COLLECTIVE_MEMBERS,
			"创世账户：池 + 团队 + 生态 + 金库 + 5 个委员"
		);
		assert!(config.vesting.schedules.is_empty(), "basalt 主网创世不带 vesting");

		let expected = FREE_CLAIM_POOL + TEAM_RESERVE + ECOSYSTEM_RESERVE + EXISTENTIAL_DEPOSIT;
		assert_eq!(expected, 16_800_000 * UNIT + EXISTENTIAL_DEPOSIT);
		let minted: u128 = config.balances.balances.iter().map(|(_, amount)| *amount).sum();
		assert_eq!(
			minted, expected,
			"创世总量必须正好 16,800,000.001 BSLT —— 委员那 5 BSLT 是从团队划的，不是新铸的"
		);

		let storage = config.build_storage().expect("basalt genesis must build");
		sp_io::TestExternalities::new(storage).execute_with(|| {
			assert_eq!(pallet_balances::TotalIssuance::<crate::Runtime>::get(), expected);
			// 注意：本 runtime 的 `AccountStore = System`，余额落在 `System.Account`
			// 的 `data.free` 上；`pallet_balances::Account` 是未使用的旧存储。
			let free =
				|who: &AccountId| frame_system::Account::<crate::Runtime>::get(who).data.free;
			assert_eq!(free(&pool), FREE_CLAIM_POOL);
			assert_eq!(free(&team), TEAM_RESERVE - collective_total);
			assert_eq!(free(&eco), ECOSYSTEM_RESERVE);

			// 出块权只来自 session.keys；Aura/GRANDPA 的 authorities 由它推导。
			assert_eq!(pallet_session::Validators::<crate::Runtime>::get(), vec![team.clone()]);
			assert_eq!(pallet_aura::Authorities::<crate::Runtime>::get().len(), 1);

			// 块奖励关闭：发行量不会随时间增长（EmissionDivisor = u128::MAX）。
			let emission_divisor: u128 =
				<crate::Runtime as pallet_mining_rewards::Config>::EmissionDivisor::get();
			assert_eq!(
				emission_divisor,
				u128::MAX,
				"块奖励必须是关掉的，否则 16.8M 就不是最终总量"
			);

			// 技术委员会：播种后 5 人全部在册、rank 0。0 个委员等于这条链
			// 上线后永远无法升级（提公投要求现任委员），所以这条断言是硬要求。
			seed_tech_collective(&members).expect("委员播种必须成功");
			assert_eq!(
				pallet_ranked_collective::Members::<crate::Runtime>::iter().count(),
				MIN_TECH_COLLECTIVE_MEMBERS,
				"创世委员必须全部在册"
			);
			for member in &members {
				assert!(
					pallet_ranked_collective::Members::<crate::Runtime>::contains_key(member),
					"委员 {member:?} 未进入集体"
				);
			}
		});
	}
}
