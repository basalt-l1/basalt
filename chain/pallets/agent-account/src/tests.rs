//! 单元测试。
//!
//! 覆盖四类：
//! 1. `create_session` / `update_session` 的参数校验
//! 2. `execute` 的四道闸门（有效期、单笔、窗口、地址）
//! 3. 窗口滚动与撤销
//! 4. 失败回滚与额度查询

use crate::{mock::*, Error, Event, SessionCount, Sessions};
use frame_support::{
	assert_noop, assert_ok,
	traits::{Currency, Get},
};
use sp_runtime::DispatchError;

fn dests(list: Vec<u8>) -> crate::DestListOf<Test> {
	list.into_iter()
		.map(account)
		.collect::<Vec<_>>()
		.try_into()
		.expect("白名单长度在 MaxAllowedDests 之内")
}

fn transfer(dest: u8, amount: Balance) -> RuntimeCall {
	RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
		dest: account(dest),
		value: amount,
	})
}

fn create_default(key: u8) -> sp_runtime::DispatchResult {
	AgentAccount::create_session(
		RuntimeOrigin::signed(account(OWNER)),
		account(key),
		100u64,
		5 * UNIT,
		20 * UNIT,
		10u64,
		dests(vec![MERCHANT]),
	)
}

// ---------- create_session ----------

#[test]
fn create_session_works() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));

		let s = Sessions::<Test>::get(account(OWNER), account(AGENT)).expect("会话已创建");
		assert_eq!(s.per_tx_limit, 5 * UNIT);
		assert_eq!(s.window_limit, 20 * UNIT);
		assert_eq!(s.window_blocks, 10);
		assert_eq!(s.window_start, 1);
		assert_eq!(s.spent_in_window, 0);
		assert_eq!(s.allowed_dests.len(), 1);
		assert_eq!(SessionCount::<Test>::get(account(OWNER)), 1);

		System::assert_last_event(
			Event::SessionCreated {
				owner: account(OWNER),
				key: account(AGENT),
				expires_at: 100,
			}
			.into(),
		);
	});
}

#[test]
fn create_session_rejects_short_expiry() {
	new_test_ext().execute_with(|| {
		// 当前块 1，MinSessionBlocks = 10，所以 5 太近
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(AGENT),
				5u64,
				UNIT,
				10 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::ExpiryTooSoon
		);
	});
}

#[test]
fn create_session_rejects_far_expiry() {
	new_test_ext().execute_with(|| {
		// MaxSessionBlocks = 10_000，现在 1，所以 20_000 太远
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(AGENT),
				20_000u64,
				UNIT,
				10 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::ExpiryTooFar
		);
	});
}

#[test]
fn create_session_rejects_bad_limits() {
	new_test_ext().execute_with(|| {
		// 单笔 0
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(AGENT),
				100u64,
				0,
				10 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::InvalidLimit
		);
		// 窗口上限小于单笔上限
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(AGENT),
				100u64,
				10 * UNIT,
				5 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::InvalidLimit
		);
		// 窗口长度为 0
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(AGENT),
				100u64,
				UNIT,
				10 * UNIT,
				0u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::WindowTooShort
		);
	});
}

#[test]
fn create_session_rejects_self_and_duplicate() {
	new_test_ext().execute_with(|| {
		// key 不能是 owner 自己
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::signed(account(OWNER)),
				account(OWNER),
				100u64,
				UNIT,
				10 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			Error::<Test>::KeyIsOwner
		);

		assert_ok!(create_default(AGENT));
		// 同一个 key 不能建两次
		assert_noop!(create_default(AGENT), Error::<Test>::SessionExists);
	});
}

#[test]
fn create_session_caps_count() {
	new_test_ext().execute_with(|| {
		// MaxSessionsPerOwner = 3
		assert_ok!(create_default(AGENT));
		assert_ok!(create_default(AGENT2));
		assert_ok!(create_default(STRANGER));
		assert_noop!(create_default(9), Error::<Test>::TooManySessions);
	});
}

// ---------- execute 的四道闸门 ----------

#[test]
fn execute_transfers_within_limits() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		let before = Balances::free_balance(account(MERCHANT));

		assert_ok!(AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(MERCHANT, 3 * UNIT)),
		));

		assert_eq!(
			Balances::free_balance(account(MERCHANT)),
			before + 3 * UNIT
		);
		let s = Sessions::<Test>::get(account(OWNER), account(AGENT)).unwrap();
		assert_eq!(s.spent_in_window, 3 * UNIT);

		System::assert_last_event(
			Event::Executed {
				owner: account(OWNER),
				key: account(AGENT),
				dest: account(MERCHANT),
				amount: 3 * UNIT,
			}
			.into(),
		);
	});
}

#[test]
fn execute_rejects_expired() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		// expires_at = 100
		System::set_block_number(100);
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, UNIT)),
			),
			Error::<Test>::SessionExpired
		);
	});
}

#[test]
fn execute_rejects_over_per_tx_limit() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		// 单笔上限 5 UNIT
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, 6 * UNIT)),
			),
			Error::<Test>::PerTxLimitExceeded
		);
	});
}

#[test]
fn execute_rejects_over_window_limit() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		// 窗口上限 20 UNIT，单笔 5 UNIT，连做 4 笔刚好用完
		for _ in 0..4 {
			assert_ok!(AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, 5 * UNIT)),
			));
		}
		// 第 5 笔超窗口
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, 1 * UNIT)),
			),
			Error::<Test>::WindowLimitExceeded
		);
	});
}

#[test]
fn execute_rejects_dest_not_whitelisted() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		// 白名单里只有 MERCHANT
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(STRANGER, UNIT)),
			),
			Error::<Test>::DestNotAllowed
		);
	});
}

#[test]
fn empty_whitelist_allows_any_dest() {
	new_test_ext().execute_with(|| {
		// 空白名单 = 只靠额度约束
		assert_ok!(AgentAccount::create_session(
			RuntimeOrigin::signed(account(OWNER)),
			account(AGENT),
			100u64,
			5 * UNIT,
			20 * UNIT,
			10u64,
			dests(vec![]),
		));
		assert_ok!(AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(STRANGER, UNIT)),
		));
	});
}

#[test]
fn execute_rejects_non_transfer_call() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));

		// 非转账 call 一律拒 —— 这条同时挡住嵌套 execute 和 batch 包装
		let remark = RuntimeCall::System(frame_system::Call::remark { remark: vec![] });
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(remark),
			),
			Error::<Test>::CallNotAllowed
		);

		// 嵌套 execute 也不行
		let nested = RuntimeCall::AgentAccount(crate::Call::revoke_session {
			key: account(AGENT),
		});
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(nested),
			),
			Error::<Test>::CallNotAllowed
		);
	});
}

#[test]
fn execute_requires_existing_session() {
	new_test_ext().execute_with(|| {
		// 没建会话
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, UNIT)),
			),
			Error::<Test>::NoSuchSession
		);
	});
}

// ---------- 窗口滚动 / 撤销 / 更新 ----------

#[test]
fn window_rollover_resets_quota() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		for _ in 0..4 {
			assert_ok!(AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, 5 * UNIT)),
			));
		}
		// 窗口用完
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, UNIT)),
			),
			Error::<Test>::WindowLimitExceeded
		);

		// window_start = 1，window_blocks = 10，到 11 滚动
		System::set_block_number(11);
		assert_ok!(AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(MERCHANT, 5 * UNIT)),
		));

		let s = Sessions::<Test>::get(account(OWNER), account(AGENT)).unwrap();
		assert_eq!(s.window_start, 11);
		assert_eq!(s.spent_in_window, 5 * UNIT);
	});
}

#[test]
fn revoke_kills_session_immediately() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		assert_ok!(AgentAccount::revoke_session(
			RuntimeOrigin::signed(account(OWNER)),
			account(AGENT),
		));

		assert_eq!(SessionCount::<Test>::get(account(OWNER)), 0);
		assert_noop!(
			AgentAccount::execute(
				RuntimeOrigin::signed(account(AGENT)),
				account(OWNER),
				Box::new(transfer(MERCHANT, UNIT)),
			),
			Error::<Test>::NoSuchSession
		);
		// 别人不能撤我的会话
		assert_ok!(create_default(AGENT));
		assert_noop!(
			AgentAccount::revoke_session(
				RuntimeOrigin::signed(account(STRANGER)),
				account(AGENT),
			),
			Error::<Test>::NoSuchSession
		);
	});
}

#[test]
fn update_keeps_spent() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		assert_ok!(AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(MERCHANT, 5 * UNIT)),
		));

		// 调高额度，但已用额度不能被清零
		assert_ok!(AgentAccount::update_session(
			RuntimeOrigin::signed(account(OWNER)),
			account(AGENT),
			200u64,
			10 * UNIT,
			50 * UNIT,
			dests(vec![MERCHANT]),
		));

		let s = Sessions::<Test>::get(account(OWNER), account(AGENT)).unwrap();
		assert_eq!(s.per_tx_limit, 10 * UNIT);
		assert_eq!(s.window_limit, 50 * UNIT);
		assert_eq!(s.spent_in_window, 5 * UNIT);
	});
}

// ---------- 失败回滚 ----------

#[test]
fn failed_dispatch_rolls_back_quota() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		// 把 owner 的余额压到不够转账，制造 dispatch 失败
		Balances::make_free_balance_be(&account(OWNER), 1 * UNIT);

		let res = AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(MERCHANT, 5 * UNIT)),
		);
		// 内层 `transfer_keep_alive` 因余额不足失败。具体错误变体随
		// pallet-balances 版本变化（当前是 Token 类），这里只断言「确实失败了」。
		assert!(res.is_err(), "owner 余额不足，转账应当失败");

		// 整笔回滚，额度没被扣
		let s = Sessions::<Test>::get(account(OWNER), account(AGENT)).unwrap();
		assert_eq!(s.spent_in_window, 0);
	});
}

// ---------- 额度查询 ----------

#[test]
fn remaining_quota_tracks_state() {
	new_test_ext().execute_with(|| {
		assert_ok!(create_default(AGENT));
		assert_eq!(
			AgentAccount::remaining_quota(&account(OWNER), &account(AGENT)),
			Some(20 * UNIT)
		);

		assert_ok!(AgentAccount::execute(
			RuntimeOrigin::signed(account(AGENT)),
			account(OWNER),
			Box::new(transfer(MERCHANT, 5 * UNIT)),
		));
		assert_eq!(
			AgentAccount::remaining_quota(&account(OWNER), &account(AGENT)),
			Some(15 * UNIT)
		);

		// 过期后返回 None
		System::set_block_number(100);
		assert_eq!(
			AgentAccount::remaining_quota(&account(OWNER), &account(AGENT)),
			None
		);

		// 不存在的会话
		assert_eq!(
			AgentAccount::remaining_quota(&account(OWNER), &account(AGENT2)),
			None
		);
	});
}

#[test]
fn only_owner_can_create() {
	new_test_ext().execute_with(|| {
		// 无签名 origin
		assert_noop!(
			AgentAccount::create_session(
				RuntimeOrigin::none(),
				account(AGENT),
				100u64,
				UNIT,
				10 * UNIT,
				10u64,
				dests(vec![MERCHANT]),
			),
			DispatchError::BadOrigin
		);
	});
}

#[test]
fn constants_are_sane() {
	new_test_ext().execute_with(|| {
		// 这几个常量如果被改坏，前面的测试可能仍然通过但语义变了
		assert_eq!(MaxSessionsPerOwner::get(), 3);
		assert_eq!(MaxAllowedDests::get(), 4);
		assert_eq!(MinSessionBlocks::get(), 10);
		assert_eq!(MaxSessionBlocks::get(), 10_000);
	});
}
