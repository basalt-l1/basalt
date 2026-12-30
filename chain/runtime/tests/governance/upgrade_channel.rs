//! 上线前演练（二）：runtime 升级通道（hash-then-apply）。
//!
//! 流程（与 `docs/RUNTIME_UPGRADE_VIA_GOVERNANCE.md` 一致）：
//!
//! ```text
//! 8/10 委员在 fast-upgrade track (track 1) 投赞成
//!   → system.authorize_upgrade(code_hash) 以 FastUpgrade origin 执行
//!   → System.AuthorizedUpgrade = { code_hash, check_version: true }
//! 任何人（不需要权限）提交 system.apply_authorized_upgrade(wasm)
//!   → 先校验 hash 与授权一致
//!   → 再校验版本（spec_name 一致 + spec_version 必须大于当前）
//!   → 通过则替换 :code，否则只记事件、清掉授权，不会把链搞坏
//! ```
//!
//! 这里把「授权 → 应用」的正反路径都跑一遍。真实的新版本 wasm 应用（spec_version
//! 从 154 升到 155）需要另外编一份 wasm，用环境变量 `BASALT_REHEARSAL_WASM`
//! 指定路径即可启用最后一个 `#[ignore]` 测试，默认不跑。

#[cfg(test)]
mod tests {
	use crate::common::TestCommons;
	use codec::Encode;
	use frame_support::{assert_noop, assert_ok, traits::Currency};
	use quantus_runtime::{
		configs::TechReferendaInstance,
		genesis_config_presets::tech_referendum_cost,
		governance::definitions::FAST_UPGRADE_TRACK_ID,
		pallet_custom_origins, Balances, OriginCaller, Preimage, Runtime, RuntimeCall,
		RuntimeEvent, RuntimeOrigin, System, TechCollective, TechReferenda,
	};
	use sp_runtime::{traits::Hash, MultiAddress};

	fn upgrade_hash(code: &[u8]) -> <Runtime as frame_system::Config>::Hash {
		<Runtime as frame_system::Config>::Hashing::hash(code)
	}

	/// 10 名委员（account 1..=10），1 号有足够押金。
	fn seed_ten_member_collective() -> sp_core::crypto::AccountId32 {
		for i in 1..=10u8 {
			assert_ok!(TechCollective::add_member(
				RuntimeOrigin::root(),
				MultiAddress::from(TestCommons::account_id(i))
			));
		}
		let proposer = TestCommons::account_id(1);
		Balances::make_free_balance_be(&proposer, tech_referendum_cost());
		proposer
	}

	/// 8 赞成 / 2 反对，走完 fast-upgrade track，返回是否已授权。
	fn authorize_via_fast_track(proposer: &sp_core::crypto::AccountId32, code_hash: [u8; 32]) {
		let call = RuntimeCall::System(frame_system::Call::authorize_upgrade {
			code_hash: code_hash.into(),
		});
		let encoded = call.encode();
		let preimage_hash = <Runtime as frame_system::Config>::Hashing::hash(&encoded);
		assert_ok!(Preimage::note_preimage(
			RuntimeOrigin::signed(proposer.clone()),
			encoded.clone()
		));
		assert_ok!(TechReferenda::submit(
			RuntimeOrigin::signed(proposer.clone()),
			Box::new(OriginCaller::Origins(pallet_custom_origins::Origin::FastUpgrade)),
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
		for member in 1..=8u8 {
			assert_ok!(TechCollective::vote(
				RuntimeOrigin::signed(TestCommons::account_id(member)),
				index,
				true
			));
		}
		for member in 9..=10u8 {
			assert_ok!(TechCollective::vote(
				RuntimeOrigin::signed(TestCommons::account_id(member)),
				index,
				false
			));
		}
		let info =
			<quantus_runtime::governance::definitions::TechCollectiveTracksInfo as pallet_referenda::TracksInfo<
				_,
				_,
			>>::info(FAST_UPGRADE_TRACK_ID)
			.expect("fast-upgrade track must exist");
		let target = System::block_number() +
			TestCommons::calculate_governance_blocks(
				info.prepare_period,
				info.decision_period,
				info.confirm_period,
				info.min_enactment_period,
			);
		TestCommons::run_to_block(target);
	}


	fn current_code() -> Vec<u8> {
		frame_support::storage::unhashed::get_raw(sp_core::storage::well_known_keys::CODE)
			.unwrap_or_default()
	}

	fn current_code_hash() -> <Runtime as frame_system::Config>::Hash {
		upgrade_hash(&current_code())
	}


	/// 测试用的版本读取器：从 wasm 字节里找 `spec_name = "basalt-runtime"` 的编码
	/// （compact 长度 0x38 + 名字 + impl_name + authoring_version + spec_version u32 LE），读出 spec_version。
	/// 生产环境这一步由 wasmtime 宿主函数完成；这里只为了让 `can_set_code`
	/// 的版本门在测试里真的跑起来。
	struct WasmVersionReader;

	impl sp_core::traits::ReadRuntimeVersion for WasmVersionReader {
		fn read_runtime_version(
			&self,
			wasm: &[u8],
			_ext: &mut dyn sp_externalities::Externalities,
		) -> Result<Vec<u8>, String> {
			// SCALE 里 str 是 compact 长度 + 字节：14 = 14<<2 = 0x38，所以是 0x38 + "basalt-runtime"。
			let needle = b"\x38basalt-runtime\x2cbasalt-node";
			let pos = wasm
				.windows(needle.len())
				.position(|w| w == needle)
				.ok_or_else(|| "runtime_version section for basalt-runtime not found in wasm".to_string())?;
			// needle 之后紧接 authoring_version(4 字节)，再后面才是 spec_version。
			let vpos = pos + needle.len() + 4;
			if vpos + 4 > wasm.len() {
				return Err("truncated runtime version".into());
			}
			let spec_version =
				u32::from_le_bytes([wasm[vpos], wasm[vpos + 1], wasm[vpos + 2], wasm[vpos + 3]]);
			let v = sp_version::RuntimeVersion {
				spec_name: "basalt-runtime".into(),
				spec_version,
				..Default::default()
			};
			Ok(v.encode())
		}
	}

	fn ext_with_version_reader() -> sp_io::TestExternalities {
		let mut ext = TestCommons::new_fast_governance_test_ext();
		ext.register_extension(sp_core::traits::ReadRuntimeVersionExt::new(WasmVersionReader));
		ext
	}

	fn has_event(pred: impl Fn(&RuntimeEvent) -> bool) -> bool {
		System::events().iter().any(|r| pred(&r.event))
	}

	/// 没授权直接 apply：NothingAuthorized。
	#[test]
	fn apply_without_authorization_is_rejected() {
		TestCommons::new_fast_governance_test_ext().execute_with(|| {
			assert!(System::authorized_upgrade().is_none());
			assert_noop!(
				System::apply_authorized_upgrade(
					RuntimeOrigin::signed(TestCommons::account_id(99)),
					vec![1, 2, 3],
				),
				frame_system::Error::<Runtime>::NothingAuthorized
			);
		});
	}

	/// 授权了 A 的 hash，拿 B 的代码去 apply：Unauthorized，且授权保留（不是一次性的）。
	#[test]
	fn apply_with_wrong_code_is_rejected_and_authorization_survives() {
		TestCommons::new_fast_governance_test_ext().execute_with(|| {
			let proposer = seed_ten_member_collective();
			let authorized_code = b"\0asm rehearsal authorized blob";
			let other_code = b"\0asm some other blob";

			authorize_via_fast_track(&proposer, upgrade_hash(authorized_code).into());
			assert_eq!(
				System::authorized_upgrade().map(|a| *a.code_hash()),
				Some(upgrade_hash(authorized_code)),
				"8/10 赞成后必须留下授权"
			);

			assert_noop!(
				System::apply_authorized_upgrade(
					RuntimeOrigin::signed(TestCommons::account_id(99)),
					other_code.to_vec(),
				),
				frame_system::Error::<Runtime>::Unauthorized
			);
			assert_eq!(
				System::authorized_upgrade().map(|a| *a.code_hash()),
				Some(upgrade_hash(authorized_code)),
				"失败的 apply 不能吃掉授权"
			);
		});
	}

	/// 授权通过、hash 也对，但内容不是合法 runtime wasm：版本检查不过，记事件 + 清授权，
	/// `:code` 保持原样 —— 升级通道不能成为把链砖掉的入口。
	#[test]
	fn apply_of_invalid_wasm_is_rejected_without_bricking() {
		ext_with_version_reader().execute_with(|| {
			let proposer = seed_ten_member_collective();
			let not_wasm = b"this is definitely not a runtime wasm".to_vec();

			authorize_via_fast_track(&proposer, upgrade_hash(&not_wasm).into());

			let code_before = current_code_hash();
			// 调用本身返回 Ok（走的是 Pays::No 的「拒绝但不报错」分支）
			assert_ok!(System::apply_authorized_upgrade(
				RuntimeOrigin::signed(TestCommons::account_id(99)),
				not_wasm.clone(),
			));
			assert!(
				has_event(|e| matches!(
					e,
					RuntimeEvent::System(frame_system::Event::RejectedInvalidAuthorizedUpgrade { .. })
				)),
				"必须留下 RejectedInvalidAuthorizedUpgrade 事件"
			);
			assert!(
				System::authorized_upgrade().is_none(),
				"无效升级的授权要被清掉，不能反复试"
			);
			assert_eq!(
				current_code_hash(),
				code_before,
				":code 不能被动过"
			);
		});
	}

	/// 真实新版本 wasm（spec_version 154 → 155）的完整应用演练。
	///
	/// 需要一个 spec_version 已提升的 runtime wasm：
	///   BASALT_REHEARSAL_WASM=D:/pqif-target/rehearsal-155.wasm \
	///     cargo test -p quantus-runtime --features fast-governance \
	///     --test mod -- --ignored rehearsal_apply_real_higher_version_wasm
	/// 没设环境变量就跳过。
	#[test]
	#[ignore]
	fn rehearsal_apply_real_higher_version_wasm() {
		let path = match std::env::var("BASALT_REHEARSAL_WASM") {
			Ok(p) => p,
			Err(_) => {
				println!("skip: BASALT_REHEARSAL_WASM 未设置");
				return;
			},
		};
		let wasm = std::fs::read(&path).expect("rehearsal wasm readable");
		assert!(
			wasm.starts_with(b"\0asm"),
			"{path} 不是 wasm 文件（前 4 字节应为 \\0asm）"
		);

		ext_with_version_reader().execute_with(|| {
			let proposer = seed_ten_member_collective();
			let old_hash = current_code_hash();
			let new_hash = upgrade_hash(&wasm);
			assert_ne!(old_hash, new_hash, "新 wasm 必须与当前 :code 不同");

			authorize_via_fast_track(&proposer, new_hash.into());
			assert_eq!(System::authorized_upgrade().map(|a| *a.code_hash()), Some(new_hash));

			assert_ok!(System::apply_authorized_upgrade(
				RuntimeOrigin::signed(TestCommons::account_id(99)),
				wasm.clone(),
			));
			assert_eq!(
				current_code_hash(),
				new_hash,
				":code 必须被替换成新 wasm 的 hash"
			);
			assert!(System::authorized_upgrade().is_none(), "应用后授权必须清空");
			assert!(
				has_event(|e| matches!(e, RuntimeEvent::System(frame_system::Event::CodeUpdated))),
				"必须发出 CodeUpdated 事件"
			);
			let stored = current_code();
			assert_eq!(stored, wasm, "链上 :code 必须逐字节等于新 wasm");
		});
	}
}
