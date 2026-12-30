//! 上线前演练（一）：走**完整技术委员会公投**把新验证人加进名单。
//!
//! `validator_set_tests` 已经证明「Root 调 `set_validators` 能换人」。这里补的是
//! 它没覆盖的那一段：**Root 从哪来**。
//!
//! ```text
//! 新验证人  session.set_keys(...)                   （先登记 Aura + GRANDPA 密钥）
//! 委员 A    preimage.note_preimage(call)            （把 set_validators 调用挂上链）
//! 委员 A    tech_referenda.submit(Root, lookup, …)  （track 0）
//! 委员 A    tech_referenda.place_decision_deposit
//! 委员 ×3   tech_collective.vote(index, aye)        （5 席里 3 票赞成 = 60% 支持 / 100% 赞成）
//! 跑完 track 0 的计时                             → Approved → 调度执行
//! Root 来源调度 ValidatorSet.set_validators         → Queued = [老, 新]
//! 两个 session 边界                                 → Session/Aura/GRANDPA 全部变成 2 人
//! ```
//!
//! 用 `fast-governance` 编译时所有窗口压到 2 块（生产时序是 2h / 1d / 24h / 24h），
//! 其余逻辑与生产完全一致。

#[cfg(test)]
mod tests {
	use crate::common::TestCommons;
	use codec::Encode;
	use frame_support::{assert_ok, traits::Currency};
	use frame_system;
	use pallet_referenda::TracksInfo;
	use quantus_runtime::{
		configs::TechReferendaInstance,
		genesis_config_presets::{
			get_preset, prepare_genesis_build_input, tech_referendum_cost, BASALT_RUNTIME_PRESET,
		},
		Balances, OriginCaller, Preimage, Runtime, RuntimeCall, RuntimeOrigin, Session,
		SessionKeys, System, TechCollective, TechReferenda, UNIT,
	};
	use sp_genesis_builder::PresetId;
	use sp_runtime::{traits::Hash, BuildStorage, MultiAddress};

	type AccountId = <Runtime as frame_system::Config>::AccountId;

	const TRACK_ID: u16 = 0;
	const MEMBERS: u8 = 5;
	const AYES_NEEDED: u8 = 3;

	/// 主网创世（含 Session 创世验证人）+ 临时铺 5 名委员。
	fn basalt_ext() -> sp_io::TestExternalities {
		let raw = get_preset(&PresetId::from(BASALT_RUNTIME_PRESET)).expect("basalt preset exists");
		let (json, _) = prepare_genesis_build_input(raw).expect("well-formed");
		let config: quantus_runtime::RuntimeGenesisConfig =
			serde_json::from_slice(&json).expect("deserializes");
		let storage = config.build_storage().expect("basalt genesis must build");
		let mut ext = sp_io::TestExternalities::new(storage);
		ext.execute_with(|| {
			frame_system::Pallet::<Runtime>::set_block_number(1);
			for i in 1..=MEMBERS {
				assert_ok!(TechCollective::add_member(
					RuntimeOrigin::root(),
					MultiAddress::from(TestCommons::account_id(i))
				));
			}
			Balances::make_free_balance_be(&TestCommons::account_id(1), tech_referendum_cost());
		});
		ext
	}

	/// 创世里唯一的验证人（团队预留账户）。
	fn team() -> AccountId {
		pallet_session::Validators::<Runtime>::get()
			.first()
			.expect("创世至少有一个验证人")
			.clone()
	}

	fn session_keys(seed: u8) -> SessionKeys {
		use sp_core::Pair as _;
		let aura = sp_core::sr25519::Pair::from_seed(&[seed; 32]);
		let grandpa = sp_core::ed25519::Pair::from_seed(&[seed.wrapping_add(101); 32]);
		SessionKeys { aura: aura.public().into(), grandpa: grandpa.public().into() }
	}

	/// 把 `set_validators([...])` 塞进 track 0 公投，拉到通过并执行完。
	fn pass_set_validators_referendum(validators: Vec<AccountId>) {
		let proposer = TestCommons::account_id(1);
		let call = RuntimeCall::ValidatorSet(pallet_validator_set::Call::set_validators {
			validators: validators.clone(),
		});
		let encoded = call.encode();
		let preimage_hash = <Runtime as frame_system::Config>::Hashing::hash(&encoded);

		assert_ok!(Preimage::note_preimage(
			RuntimeOrigin::signed(proposer.clone()),
			encoded.clone()
		));

		// 提案执行时用 Root 身份 —— 和 mainnet 上的 `set_validators` 要求一致。
		assert_ok!(TechReferenda::submit(
			RuntimeOrigin::signed(proposer.clone()),
			Box::new(OriginCaller::system(frame_system::RawOrigin::Root)),
			frame_support::traits::Bounded::Lookup {
				hash: preimage_hash,
				len: encoded.len() as u32,
			},
			frame_support::traits::schedule::DispatchTime::After(0u32),
		));
		let index = pallet_referenda::ReferendumCount::<Runtime, TechReferendaInstance>::get() - 1;

		assert_ok!(TechReferenda::place_decision_deposit(
			RuntimeOrigin::signed(proposer.clone()),
			index
		));

		for member in 1..=AYES_NEEDED {
			assert_ok!(TechCollective::vote(
				RuntimeOrigin::signed(TestCommons::account_id(member)),
				index,
				true
			));
		}

		let info = <quantus_runtime::governance::definitions::TechCollectiveTracksInfo as TracksInfo<
			_,
			_,
		>>::info(TRACK_ID)
		.expect("track 0 must exist");
		let target = System::block_number() +
			TestCommons::calculate_governance_blocks(
				info.prepare_period,
				info.decision_period,
				info.confirm_period,
				info.min_enactment_period,
			);
		TestCommons::run_to_block(target);

		assert!(
			matches!(
				pallet_referenda::ReferendumInfoFor::<Runtime, TechReferendaInstance>::get(index),
				Some(pallet_referenda::ReferendumInfo::Approved(..))
			),
			"3/5 赞成必须让公投通过"
		);
	}

	/// 主路径：委员公投 → Root 执行 → 两个 session 边界后新验证人真的进 Aura 和 GRANDPA。
	#[test]
	fn new_validator_joins_via_full_committee_referendum() {
		basalt_ext().execute_with(|| {
			let new_validator = TestCommons::account_id(7);
			// set_keys 会给账户加一个 consumer 引用，账户必须先存在（有余额）。
			// 主网上同理：新验证人得先有点 BSLT 才能注册密钥。
			Balances::make_free_balance_be(&new_validator, 100 * UNIT);

			// 1. 新验证人先登记 session keys（没这步 set_validators 会直接拒）
			assert_ok!(Session::set_keys(
				RuntimeOrigin::signed(new_validator.clone()),
				session_keys(9),
				vec![],
			));

			// 2. 公投通过并执行
			pass_set_validators_referendum(vec![team(), new_validator.clone()]);

			// 3. 调用已生效，但验证人名单还没换 —— 要等 session 边界
			let queued = pallet_validator_set::Queued::<Runtime>::get()
				.expect("公投通过后队列里必须有待生效名单")
				.into_inner();
			assert_eq!(queued, vec![team(), new_validator.clone()]);
			assert_eq!(pallet_session::Validators::<Runtime>::get(), vec![team()]);

			// 4. 转两次 session：第一次消费队列写 QueuedKeys，第二次才换 Validators
			pallet_session::Pallet::<Runtime>::rotate_session();
			pallet_session::Pallet::<Runtime>::rotate_session();

			assert_eq!(
				pallet_session::Validators::<Runtime>::get(),
				vec![team(), new_validator.clone()],
				"两个 session 边界后 Validators 应包含新验证人"
			);
			assert_eq!(
				pallet_aura::Authorities::<Runtime>::get().len(),
				2,
				"Aura 出块权应变成 2 人"
			);
			// GRANDPA 走 `schedule_change(delay = 0)`：rotate 时只登记 PendingChange，
			// 同一块的 on_finalize 才写 Authorities（和 Aura 同块切换，但落地时机不同）。
			assert!(
				pallet_grandpa::PendingChange::<Runtime>::exists(),
				"rotate 之后 GRANDPA 必须留下待生效的换人记录"
			);
			let now = System::block_number();
			<pallet_grandpa::Pallet<Runtime> as frame_support::traits::Hooks<u32>>::on_finalize(
				now,
			);
			assert_eq!(
				pallet_grandpa::Authorities::<Runtime>::get().len(),
				2,
				"GRANDPA 投票权应变成 2 人"
			);
			assert!(!pallet_grandpa::PendingChange::<Runtime>::exists());
			assert!(
				pallet_validator_set::Queued::<Runtime>::get().is_none(),
				"生效后队列必须清空"
			);
		});
	}

	/// 反证：2 票赞成（2/5 = 40% 支持）过不了 60% 支持线，名单不变。
	#[test]
	fn two_ayes_out_of_five_does_not_change_the_set() {
		basalt_ext().execute_with(|| {
			let new_validator = TestCommons::account_id(7);
			Balances::make_free_balance_be(&new_validator, 100 * UNIT);
			assert_ok!(Session::set_keys(
				RuntimeOrigin::signed(new_validator.clone()),
				session_keys(9),
				vec![],
			));

			let proposer = TestCommons::account_id(1);
			let call = RuntimeCall::ValidatorSet(pallet_validator_set::Call::set_validators {
				validators: vec![team(), new_validator.clone()],
			});
			let encoded = call.encode();
			let preimage_hash = <Runtime as frame_system::Config>::Hashing::hash(&encoded);
			assert_ok!(Preimage::note_preimage(
				RuntimeOrigin::signed(proposer.clone()),
				encoded.clone()
			));
			assert_ok!(TechReferenda::submit(
				RuntimeOrigin::signed(proposer.clone()),
				Box::new(OriginCaller::system(frame_system::RawOrigin::Root)),
				frame_support::traits::Bounded::Lookup {
					hash: preimage_hash,
					len: encoded.len() as u32,
				},
				frame_support::traits::schedule::DispatchTime::After(0u32),
			));
			let index =
				pallet_referenda::ReferendumCount::<Runtime, TechReferendaInstance>::get() - 1;
			assert_ok!(TechReferenda::place_decision_deposit(
				RuntimeOrigin::signed(proposer.clone()),
				index
			));
			for member in 1..=2u8 {
				assert_ok!(TechCollective::vote(
					RuntimeOrigin::signed(TestCommons::account_id(member)),
					index,
					true
				));
			}

			let info = <quantus_runtime::governance::definitions::TechCollectiveTracksInfo as TracksInfo<
				_,
				_,
			>>::info(TRACK_ID)
			.expect("track 0 must exist");
			let target = System::block_number() +
				TestCommons::calculate_governance_blocks(
					info.prepare_period,
					info.decision_period,
					info.confirm_period,
					info.min_enactment_period,
				);
			TestCommons::run_to_block(target);

			assert!(
				matches!(
					pallet_referenda::ReferendumInfoFor::<Runtime, TechReferendaInstance>::get(index),
					Some(pallet_referenda::ReferendumInfo::Rejected(..))
				),
				"2/5 支持过不了 60% 门槛，必须被否"
			);
			assert!(pallet_validator_set::Queued::<Runtime>::get().is_none());
			assert_eq!(pallet_session::Validators::<Runtime>::get(), vec![team()]);
		});
	}

	/// 提案写了个没登记 session keys 的地址：公投照样能通过，但 dispatch 必须失败、
	/// 队列保持为空 —— 治理可以被浪费，但链不能因此停。
	#[test]
	fn referendum_naming_a_keyless_account_is_rejected_at_dispatch() {
		basalt_ext().execute_with(|| {
			let keyless = TestCommons::account_id(8);
			pass_set_validators_referendum(vec![team(), keyless]);

			assert!(
				pallet_validator_set::Queued::<Runtime>::get().is_none(),
				"缺 session keys 的名单不能被写入队列"
			);
			assert_eq!(pallet_session::Validators::<Runtime>::get(), vec![team()]);
		});
	}
}
