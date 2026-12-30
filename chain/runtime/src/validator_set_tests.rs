//! 验证人集合轮换的端到端测试 —— 跑在**真实 runtime** 上，不是 mock。
//!
//! 这些测试要回答的问题很具体：技术委员会公投通过之后，新验证人是不是真的会
//! 出块？`set_validators` 返回 `Ok` 不算证明 —— 必须让
//! `pallet_session::rotate_session` 真的跑一遍，再看 `Aura.Authorities` 和
//! `Grandpa.Authorities` 有没有跟着换。
//!
//! ## 一个容易搞错的时序
//!
//! `rotate_session` 里 `new_session` 被调用时传的是 `session_index + 1`，也就是
//! **「再下一届」**：
//!
//! ```text
//! 第 k 届期间调用 set_validators  -> 队列写入
//! 第 k 届结束（rotate）          -> 消费队列，写进 QueuedKeys
//! 第 k+1 届结束（rotate）        -> Validators 才真正变成新名单
//! ```
//!
//! 所以生效需要**两个** session 边界。`SessionPeriod = 600` 块（12 秒一块）
//! = 2 小时，最坏等 4 小时。这是 `pallet_session` 的调度方式，不是本 pallet
//! 能改的；测试里直接连转两次来覆盖。

use crate::{
	genesis_config_presets::{
		account_from_ss58, get_preset, prepare_genesis_build_input, BASALT_RUNTIME_PRESET,
	},
	Runtime, RuntimeOrigin, SessionKeys, ValidatorSet, ECOSYSTEM_RESERVE_ACCOUNT,
	TEAM_RESERVE_ACCOUNT,
};
use frame_support::{assert_noop, assert_ok};
use sp_genesis_builder::PresetId;
use sp_runtime::BuildStorage;

type AccountId = <Runtime as frame_system::Config>::AccountId;

fn basalt_ext() -> sp_io::TestExternalities {
	let raw = get_preset(&PresetId::from(BASALT_RUNTIME_PRESET)).expect("basalt preset exists");
	let (json, _) = prepare_genesis_build_input(raw).expect("well-formed");
	let config: crate::RuntimeGenesisConfig =
		serde_json::from_slice(&json).expect("deserializes");
	let storage = config.build_storage().expect("basalt genesis must build");
	let mut ext = sp_io::TestExternalities::new(storage);
	ext.execute_with(|| frame_system::Pallet::<Runtime>::set_block_number(1));
	ext
}

fn team() -> AccountId {
	account_from_ss58(TEAM_RESERVE_ACCOUNT)
}

fn eco() -> AccountId {
	account_from_ss58(ECOSYSTEM_RESERVE_ACCOUNT)
}

/// 造一把和 seed 绑定的 session key 对（Aura sr25519 + GRANDPA ed25519）。
fn session_keys(seed: u8) -> SessionKeys {
	use sp_core::Pair as _;
	let aura = sp_core::sr25519::Pair::from_seed(&[seed; 32]);
	let grandpa = sp_core::ed25519::Pair::from_seed(&[seed.wrapping_add(101); 32]);
	SessionKeys { aura: aura.public().into(), grandpa: grandpa.public().into() }
}

fn validators() -> Vec<AccountId> {
	pallet_session::Validators::<Runtime>::get()
}

fn rotate_twice() {
	// 第一次：消费队列，写 QueuedKeys。
	pallet_session::Pallet::<Runtime>::rotate_session();
	// 第二次：QueuedKeys 变成 Validators。
	pallet_session::Pallet::<Runtime>::rotate_session();
}

/// 创世只有团队一个验证人，而且 `SessionManager` 不能在创世阶段插一脚。
#[test]
fn genesis_ships_exactly_the_team_validator() {
	basalt_ext().execute_with(|| {
		assert_eq!(validators(), vec![team()]);
		assert_eq!(pallet_aura::Authorities::<Runtime>::get().len(), 1);
		assert_eq!(pallet_grandpa::Authorities::<Runtime>::get().len(), 1);
		assert!(
			pallet_validator_set::Queued::<Runtime>::get().is_none(),
			"创世不应留下待生效名单"
		);
	});
}

/// 主路径：Root（= 技术委员会公投通过）换人，两个 session 边界后真的换。
#[test]
fn root_can_swap_the_set_and_the_next_sessions_apply_it() {
	basalt_ext().execute_with(|| {
		assert_ok!(pallet_session::Pallet::<Runtime>::set_keys(
			RuntimeOrigin::signed(eco()),
			session_keys(7),
			vec![],
		));

		assert_ok!(ValidatorSet::set_validators(RuntimeOrigin::root(), vec![team(), eco()]));

		let queued = pallet_validator_set::Queued::<Runtime>::get()
			.expect("set_validators 必须留下待生效名单")
			.into_inner();
		assert_eq!(queued, vec![team(), eco()]);
		assert!(
			pallet_validator_set::QueuedAt::<Runtime>::get().is_some(),
			"要记下入队高度，前端才能显示进度"
		);

		// 换人之前名单没变 —— 证明不是「调用了就立刻生效」。
		assert_eq!(validators(), vec![team()]);

		rotate_twice();

		assert_eq!(validators(), vec![team(), eco()], "两个 session 边界后应生效");
		assert_eq!(pallet_aura::Authorities::<Runtime>::get().len(), 2);
		assert!(
			pallet_validator_set::Queued::<Runtime>::get().is_none(),
			"生效后队列必须清空，否则会反复套用"
		);

		// GRANDPA 的换人走 `schedule_change(delay = 0)`：rotate 时只登记
		// `PendingChange`，真正写 `Authorities` 发生在**同一块**的 `on_finalize`。
		// 也就是说 Aura 和 GRANDPA 在同一块切换，但验证方式不同 —— 这里把
		// `on_finalize` 显式跑一遍，否则看到的是「还没落地」的中间态。
		assert!(
			pallet_grandpa::PendingChange::<Runtime>::exists(),
			"rotate 之后 GRANDPA 必须留下待生效的换人记录"
		);
		let now = frame_system::Pallet::<Runtime>::block_number();
		<pallet_grandpa::Pallet<Runtime> as frame_support::traits::Hooks<
			crate::BlockNumber,
		>>::on_finalize(now);		assert_eq!(pallet_grandpa::Authorities::<Runtime>::get().len(), 2);
		assert!(!pallet_grandpa::PendingChange::<Runtime>::exists());
	});
}

/// 签名的普通账户拿不到 Root，所以改不了名单。这条是「没有管理员密钥」的证据。
#[test]
fn a_signed_account_cannot_change_the_set() {
	basalt_ext().execute_with(|| {
		assert_ok!(pallet_session::Pallet::<Runtime>::set_keys(
			RuntimeOrigin::signed(eco()),
			session_keys(9),
			vec![],
		));

		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::signed(team()), vec![team(), eco()]),
			sp_runtime::DispatchError::BadOrigin
		);
		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::signed(eco()), vec![eco()]),
			sp_runtime::DispatchError::BadOrigin
		);
	});
}

/// 空名单会把链停掉，必须拒绝。
#[test]
fn an_empty_set_is_rejected() {
	basalt_ext().execute_with(|| {
		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::root(), vec![]),
			pallet_validator_set::Error::<Runtime>::EmptySet
		);
	});
}

/// 重复账户会被 `pallet_session` 当成两个验证人，必须拒绝。
#[test]
fn a_duplicate_account_is_rejected() {
	basalt_ext().execute_with(|| {
		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::root(), vec![team(), team()]),
			pallet_validator_set::Error::<Runtime>::DuplicateValidator
		);
	});
}

/// 超过 `MaxValidators` 直接拒绝，不要等下游 Aura/GRANDPA 截断。
#[test]
fn a_set_larger_than_the_bound_is_rejected() {
	basalt_ext().execute_with(|| {
		let too_many: Vec<AccountId> =
			(0u8..33).map(|i| AccountId::new([i; 32])).collect();
		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::root(), too_many),
			pallet_validator_set::Error::<Runtime>::TooManyValidators
		);
	});
}

/// 没注册 session key 的账户不能进名单 —— 否则 `rotate_session` 会静默丢掉他，
/// 名单看着是 2 个人，实际只有 1 个在出块。
#[test]
fn a_validator_without_session_keys_is_rejected_at_queue_time() {
	basalt_ext().execute_with(|| {
		let stranger = AccountId::new([42u8; 32]);
		assert_noop!(
			ValidatorSet::set_validators(RuntimeOrigin::root(), vec![team(), stranger]),
			pallet_validator_set::Error::<Runtime>::MissingSessionKeys
		);
	});
}

/// 安全网：入队之后钥匙被清掉，`new_session` 必须**丢掉队列**而不是把空名单
/// 交给 `pallet_session`。这一条决定「公投出错能不能把链搞停」。
#[test]
fn losing_keys_after_queueing_drops_the_queue_instead_of_the_chain() {
	basalt_ext().execute_with(|| {
		assert_ok!(pallet_session::Pallet::<Runtime>::set_keys(
			RuntimeOrigin::signed(eco()),
			session_keys(11),
			vec![],
		));
		assert_ok!(ValidatorSet::set_validators(RuntimeOrigin::root(), vec![team(), eco()]));

		// 入队之后钥匙被清掉。
		assert_ok!(pallet_session::Pallet::<Runtime>::purge_keys(RuntimeOrigin::signed(eco())));

		rotate_twice();

		assert_eq!(validators(), vec![team()], "名单必须保持原样，不能被清空");
		assert!(pallet_validator_set::Queued::<Runtime>::get().is_none());
		assert!(
			frame_system::Pallet::<Runtime>::events().iter().any(|r| matches!(
				r.event,
				crate::RuntimeEvent::ValidatorSet(pallet_validator_set::Event::QueueDropped { .. })
			)),
			"丢弃队列必须留事件，否则运维查不到为什么公投没生效"
		);
	});
}

/// 公投写错了要能撤回，不用等两个 session 熬过去。
#[test]
fn a_queued_set_can_be_cancelled_before_it_applies() {
	basalt_ext().execute_with(|| {
		assert_ok!(pallet_session::Pallet::<Runtime>::set_keys(
			RuntimeOrigin::signed(eco()),
			session_keys(13),
			vec![],
		));
		assert_ok!(ValidatorSet::set_validators(RuntimeOrigin::root(), vec![team(), eco()]));

		assert_ok!(ValidatorSet::cancel_queued(RuntimeOrigin::root()));
		assert!(pallet_validator_set::Queued::<Runtime>::get().is_none());

		rotate_twice();
		assert_eq!(validators(), vec![team()], "撤回之后名单不应变化");

		// 没东西可撤时给出明确错误，而不是静默成功。
		assert_noop!(
			ValidatorSet::cancel_queued(RuntimeOrigin::root()),
			pallet_validator_set::Error::<Runtime>::NothingQueued
		);
	});
}

