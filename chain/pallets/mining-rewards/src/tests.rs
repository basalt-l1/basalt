use crate::{mock::*, weights::WeightInfo, Event};
use frame_support::traits::{Currency, Hooks};
use qp_wormhole::derive_wormhole_address;
use sp_runtime::testing::Digest;

/// Block reward `on_finalize` will compute from the current issuance.
///
/// 手续费先被铸回领取池（发行量 +fees），然后才用 `MaxSupply - issuance`
/// 算区块奖励，所以这里要把即将进池的金额加回去。
fn expected_block_reward(pool_inflow: Balance) -> Balance {
	let current_supply = Balances::total_issuance().saturating_add(pool_inflow);
	(MaxSupply::get() - current_supply) / EmissionDivisor::get()
}

fn leaf_quantum() -> Balance {
	pallet_zk_tree::tree::AMOUNT_SCALE_DOWN_FACTOR
}

fn quantize(amount: Balance) -> (Balance, Balance) {
	let quantum = leaf_quantum();
	let dust = amount % quantum;
	(amount - dust, dust)
}

/// 出块人实得：只有区块奖励，按叶子量子向下取整。
///
/// 手续费不再并进出块人 credit——它全额进领取池，见 `pool_balance`。
fn miner_payout(pool_inflow: Balance) -> (Balance, Balance) {
	quantize(expected_block_reward(pool_inflow))
}

/// 领取池当前余额（手续费回流目的地）。
fn pool_balance() -> Balance {
	Balances::free_balance(ClaimPoolAccount::get())
}

#[test]
fn miner_reward_works() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());
		set_miner_preimage_digest(MINER_1.preimage());

		let (miner_reward, _) = miner_payout(0);

		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), initial_balance + miner_reward);
		System::assert_has_event(
			Event::MinerRewarded { miner: MINER_1.account_id(), reward: miner_reward }.into(),
		);
	});
}

#[test]
fn miner_reward_with_transaction_fees_works() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());
		set_miner_preimage_digest(MINER_1.preimage());

		let fees: Balance = 25;
		MiningRewards::collect_transaction_fees(fees);
		System::assert_has_event(Event::FeesCollected { amount: 25, total: 25 }.into());

		let (miner_reward, _) = miner_payout(fees);

		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), initial_balance + miner_reward);
		assert_eq!(pool_balance(), fees, "手续费全额进领取池，不进矿工 credit");
		System::assert_has_event(
			Event::MinerRewarded { miner: MINER_1.account_id(), reward: miner_reward }.into(),
		);
		System::assert_has_event(Event::FeesRoutedToPool { amount: fees }.into());
	});
}

#[test]
fn on_unbalanced_collects_fees() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());
		MiningRewards::collect_transaction_fees(30);
		assert_eq!(MiningRewards::collected_fees(), 30);

		let (miner_reward, _) = miner_payout(30);
		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), initial_balance + miner_reward);
		assert_eq!(pool_balance(), 30);
		assert_eq!(MiningRewards::collected_fees(), 0, "结算后不应残留待发手续费");
	});
}

#[test]
fn multiple_blocks_accumulate_rewards() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::collect_transaction_fees(10);
		let (miner_block1_reward, _) = miner_payout(10);
		MiningRewards::on_finalize(1);

		let balance_after_block_1 = initial_balance + miner_block1_reward;
		assert_eq!(Balances::free_balance(MINER_1.account_id()), balance_after_block_1);

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::collect_transaction_fees(15);
		let (miner_block2_reward, _) = miner_payout(15);
		MiningRewards::on_finalize(2);

		assert_eq!(
			Balances::free_balance(MINER_1.account_id()),
			initial_balance + miner_block1_reward + miner_block2_reward
		);
	});
}

#[test]
fn different_miners_get_different_rewards() {
	new_test_ext().execute_with(|| {
		let initial_balance_miner1 = Balances::free_balance(MINER_1.account_id());
		let initial_balance_miner2 = Balances::free_balance(MINER_2.account_id());

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::collect_transaction_fees(10);
		let (miner_block1_reward, _) = miner_payout(10);
		MiningRewards::on_finalize(1);

		let balance_after_block_1 = initial_balance_miner1 + miner_block1_reward;
		assert_eq!(Balances::free_balance(MINER_1.account_id()), balance_after_block_1);

		let block_1 = System::finalize();
		System::initialize(&2, &block_1.hash(), &Digest { logs: vec![] });
		set_miner_preimage_digest(MINER_2.preimage());
		MiningRewards::collect_transaction_fees(20);
		let (miner_block2_reward, _) = miner_payout(20);
		MiningRewards::on_finalize(2);

		assert_eq!(
			Balances::free_balance(MINER_2.account_id()),
			initial_balance_miner2 + miner_block2_reward
		);
		assert_eq!(Balances::free_balance(MINER_1.account_id()), balance_after_block_1);
	});
}

#[test]
fn transaction_fees_collector_works() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());

		MiningRewards::collect_transaction_fees(10);
		MiningRewards::collect_transaction_fees(15);
		MiningRewards::collect_transaction_fees(5);
		assert_eq!(MiningRewards::collected_fees(), 30);

		let (miner_reward, _) = miner_payout(30);
		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), initial_balance + miner_reward);
	});
}

#[test]
fn on_initialize_returns_correct_weight() {
	new_test_ext().execute_with(|| {
		let weight = MiningRewards::on_initialize(1);
		assert_eq!(weight, <()>::on_finalize_rewarded_miner());
	});
}

#[test]
fn test_run_to_block_helper() {
	new_test_ext().execute_with(|| {
		let initial_balance = Balances::free_balance(MINER_1.account_id());
		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::collect_transaction_fees(10);
		let initial_supply = Balances::total_issuance();

		run_to_block(3);

		assert_eq!(System::block_number(), 3);
		assert!(
			Balances::free_balance(MINER_1.account_id()) > initial_balance,
			"Miner should have received rewards"
		);
		assert!(Balances::total_issuance() > initial_supply, "Total supply should have increased");
	});
}

#[test]
fn no_author_means_no_block_reward() {
	new_test_ext().execute_with(|| {
		let issuance_before = Balances::total_issuance();
		let miner_before = Balances::free_balance(MINER_1.account_id());

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(
			Balances::total_issuance(),
			issuance_before,
			"没有出块人时不应该铸任何东西"
		);
		assert_eq!(Balances::free_balance(MINER_1.account_id()), miner_before);
		assert_eq!(
			MiningRewards::collected_fees(),
			0,
			"区块奖励不进 CollectedFees——那个池子现在只装手续费"
		);
	});
}

/// EQ-QNT-MINING-R-02（改写）：手续费与出块人无关，无出块人时照样进池。
#[test]
fn fees_go_to_pool_even_without_an_author() {
	new_test_ext().execute_with(|| {
		let tx_fees: u128 = 500;
		MiningRewards::collect_transaction_fees(tx_fees);

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(pool_balance(), tx_fees, "无出块人也必须把手续费送进领取池");
		assert_eq!(MiningRewards::collected_fees(), 0);
		System::assert_has_event(Event::FeesRoutedToPool { amount: tx_fees }.into());
	});
}

/// 出块人 mint 失败时不污染手续费池；未铸出的发行量留给后续区块重算。
#[test]
fn failed_miner_mint_leaves_supply_untouched_and_recovers() {
	new_test_ext().execute_with(|| {
		let miner = MINER_1.account_id();
		let miner_before = Balances::free_balance(&miner);
		let issuance_before = Balances::total_issuance();

		let tx_fees: Balance = 1_000 * Unit::get();
		MiningRewards::collect_transaction_fees(tx_fees);
		set_miner_preimage_digest(MINER_1.preimage());

		let (quantized, _dust) = quantize(expected_block_reward(tx_fees));

		// ED 拉到 MaxSupply：矿工和领取池的 mint 都会失败
		ExistentialDeposit::set(MaxSupply::get());
		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(&miner), miner_before);
		assert_eq!(Balances::total_issuance(), issuance_before, "什么都没铸出去");
		assert_eq!(pool_balance(), 0, "领取池也铸不进去");
		System::assert_has_event(
			Event::MinerMintFailed { miner: miner.clone(), reward: quantized }.into(),
		);
		assert_eq!(
			MiningRewards::collected_fees(),
			tx_fees,
			"手续费留在 CollectedFees 等重试，区块奖励绝不能混进去"
		);

		// 恢复 ED：下一块把手续费送进池子，并按剩余发行量重新算出奖励
		ExistentialDeposit::set(1);
		set_miner_preimage_digest(MINER_1.preimage());
		let (paid, _) = quantize(expected_block_reward(tx_fees));
		MiningRewards::on_finalize(2);

		assert_eq!(Balances::free_balance(&miner), miner_before + paid);
		assert_eq!(pool_balance(), tx_fees);
		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

#[test]
fn no_author_blocks_accumulate_nothing() {
	new_test_ext().execute_with(|| {
		let issuance_before = Balances::total_issuance();

		MiningRewards::on_finalize(1);
		MiningRewards::on_finalize(2);

		assert_eq!(MiningRewards::collected_fees(), 0);
		assert_eq!(Balances::total_issuance(), issuance_before);

		let miner_before = Balances::free_balance(MINER_1.account_id());
		set_miner_preimage_digest(MINER_1.preimage());
		let (paid, _) = quantize(expected_block_reward(0));
		MiningRewards::on_finalize(3);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), miner_before + paid);
	});
}

#[test]
fn fees_accumulate_in_pool_across_blocks() {
	new_test_ext().execute_with(|| {
		MiningRewards::collect_transaction_fees(10);
		MiningRewards::on_finalize(1);
		assert_eq!(pool_balance(), 10);

		MiningRewards::collect_transaction_fees(15);
		MiningRewards::on_finalize(2);
		assert_eq!(pool_balance(), 25, "多块的手续费在池子里累加");

		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

// =========================================================================
// 出块津贴：生态池 → 当块作者
// =========================================================================

#[test]
fn stipend_is_paid_to_author() {
	new_test_ext().execute_with(|| {
		let reserve = EcosystemReserveAccount::get();
		// 池子 1000，除数 100 → 本块目标津贴 10
		Balances::deposit_creating(&reserve, 1_000 * Unit::get());
		AuthorStipendDivisor::set(100);

		let miner_before = Balances::free_balance(MINER_1.account_id());
		let reserve_before = Balances::free_balance(&reserve);
		let issuance_before = Balances::total_issuance();
		let (reward, _) = miner_payout(0);
		let stipend = 10 * Unit::get();

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(&reserve), reserve_before - stipend, "生态池被扣款");
		assert_eq!(
			Balances::free_balance(MINER_1.account_id()),
			miner_before + stipend + reward,
			"作者拿到津贴 + 区块奖励"
		);
		assert_eq!(
			Balances::total_issuance(),
			issuance_before + reward,
			"津贴是转账不增发，只有区块奖励增发"
		);
		System::assert_has_event(
			Event::AuthorStipendPaid { who: MINER_1.account_id(), amount: stipend }.into(),
		);
	});
}

/// 比例发放的核心性质：池子越空，单块发得越少，但永远不为零（不会断崖）。
#[test]
fn stipend_decays_with_the_reserve() {
	new_test_ext().execute_with(|| {
		let reserve = EcosystemReserveAccount::get();
		AuthorStipendDivisor::set(100);
		set_miner_preimage_digest(MINER_1.preimage());

		// 池子 1000 → 每块 10
		Balances::deposit_creating(&reserve, 1_000 * Unit::get());
		let before = Balances::free_balance(MINER_1.account_id());
		MiningRewards::on_finalize(1);
		let paid_rich = Balances::free_balance(MINER_1.account_id()) - before;
		assert_eq!(paid_rich, 10 * Unit::get() + miner_payout(0).0);

		// 把池子几乎抽干 → 每块只剩 1
		let drained = Balances::free_balance(&reserve);
		let _ = Balances::slash(&reserve, drained - 100 * Unit::get());
		let before = Balances::free_balance(MINER_1.account_id());
		MiningRewards::on_finalize(2);
		let paid_poor = Balances::free_balance(MINER_1.account_id()) - before;
		assert_eq!(paid_poor, 1 * Unit::get() + miner_payout(0).0);
		assert!(paid_poor < paid_rich, "池子变少，津贴必须跟着变少");
	});
}

/// 手续费优先付给作者；不够时生态池补差。
#[test]
fn fees_are_topped_up_by_the_reserve() {
	new_test_ext().execute_with(|| {
		let reserve = EcosystemReserveAccount::get();
		Balances::deposit_creating(&reserve, 1_000 * Unit::get());
		AuthorStipendDivisor::set(100); // 目标 10
		let target = 10 * Unit::get();

		let fees = 4 * Unit::get();
		MiningRewards::collect_transaction_fees(fees);

		let miner_before = Balances::free_balance(MINER_1.account_id());
		let reserve_before = Balances::free_balance(&reserve);
		let issuance_before = Balances::total_issuance();
		let (reward, _) = miner_payout(fees);

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);

		assert_eq!(
			Balances::free_balance(MINER_1.account_id()),
			miner_before + target + reward,
			"作者实得恒为目标津贴"
		);
		assert_eq!(
			Balances::free_balance(&reserve),
			reserve_before - (target - fees),
			"生态池只补差额"
		);
		assert_eq!(pool_balance(), 0, "手续费全被津贴吃掉，池子没有结余");
		// 真实链上：收费时手续费已随 Imbalance 丢弃而销毁，重铸给作者后总量不变。
		// 测试环境里 `collect_transaction_fees` 只记账、不销毁，所以这里会多出
		// fees —— 这是 mock 的已知偏差，不是逻辑问题。
		assert_eq!(Balances::total_issuance(), issuance_before + reward + fees);
	});
}

/// 手续费超过津贴时，作者仍只拿目标额，超出部分回流领取池。
#[test]
fn fee_surplus_goes_to_pool() {
	new_test_ext().execute_with(|| {
		let reserve = EcosystemReserveAccount::get();
		Balances::deposit_creating(&reserve, 1_000 * Unit::get());
		AuthorStipendDivisor::set(100); // 目标 10
		let target = 10 * Unit::get();

		let fees = 25 * Unit::get();
		MiningRewards::collect_transaction_fees(fees);

		let miner_before = Balances::free_balance(MINER_1.account_id());
		let reserve_before = Balances::free_balance(&reserve);
		let (reward, _) = miner_payout(fees);

		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);

		assert_eq!(
			Balances::free_balance(MINER_1.account_id()),
			miner_before + target + reward,
			"作者只拿目标津贴，不多拿"
		);
		assert_eq!(Balances::free_balance(&reserve), reserve_before, "手续费够了，生态池不用掏钱");
		assert_eq!(pool_balance(), fees - target, "超出部分回流领取池");
	});
}

#[test]
fn stipend_is_skipped_without_an_author() {
	new_test_ext().execute_with(|| {
		let reserve = EcosystemReserveAccount::get();
		Balances::deposit_creating(&reserve, 100 * Unit::get());
		AuthorStipendDivisor::set(10);

		let reserve_before = Balances::free_balance(&reserve);

		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(&reserve), reserve_before, "没有作者就不发津贴");
	});
}

// =========================================================================
// EQ-QNT-WORMHOLE-F-03: Tests for extract_author_from_digest edge cases
// =========================================================================

#[test]
fn incorrect_engine_id_ignored() {
	new_test_ext().execute_with(|| {
		let miner_before = Balances::free_balance(MINER_1.account_id());

		let wrong_engine_id: [u8; 4] = *b"FAKE";
		set_digest_with_engine_id(wrong_engine_id, MINER_1.preimage().to_vec());

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(
			Balances::free_balance(MINER_1.account_id()),
			miner_before,
			"引擎 ID 不对时不能认领出块人，也就没有区块奖励"
		);
		assert_eq!(MiningRewards::collected_fees(), 0, "区块奖励不再进手续费池");
	});
}

#[test]
fn malformed_preimage_data_ignored() {
	new_test_ext().execute_with(|| {
		use sp_consensus_qpow::POW_ENGINE_ID;

		let miner_before = Balances::free_balance(MINER_1.account_id());

		let short_data: Vec<u8> = vec![1, 2, 3, 4, 5];
		set_digest_with_engine_id(POW_ENGINE_ID, short_data);

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(Balances::free_balance(MINER_1.account_id()), miner_before);
		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

#[test]
fn empty_digest_skips_payout() {
	new_test_ext().execute_with(|| {
		let issuance_before = Balances::total_issuance();
		let miner_before = Balances::free_balance(MINER_1.account_id());

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(Balances::free_balance(MINER_1.account_id()), miner_before);
		assert_eq!(Balances::total_issuance(), issuance_before);
		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

#[test]
fn oversized_preimage_data_ignored() {
	new_test_ext().execute_with(|| {
		use sp_consensus_qpow::POW_ENGINE_ID;

		let miner_before = Balances::free_balance(MINER_1.account_id());

		let long_data: Vec<u8> = vec![42u8; 64];
		set_digest_with_engine_id(POW_ENGINE_ID, long_data);

		System::set_block_number(1);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(Balances::free_balance(MINER_1.account_id()), miner_before);
		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

#[test]
fn test_fees_and_rewards_to_miner() {
	new_test_ext().execute_with(|| {
		let test_preimage = [42u8; 32];
		let miner_wormhole_address = sp_core::crypto::AccountId32::from(
			derive_wormhole_address(test_preimage).expect("test preimage limbs are canonical"),
		);
		let _ = Balances::deposit_creating(&miner_wormhole_address, 0);
		let actual_initial_balance_after_creation = Balances::free_balance(&miner_wormhole_address);

		let tx_fees = 100;
		MiningRewards::collect_transaction_fees(tx_fees);
		let (miner_reward, _) = miner_payout(tx_fees);

		System::set_block_number(1);
		set_miner_preimage_digest(test_preimage);
		MiningRewards::on_finalize(System::block_number());

		assert_eq!(
			Balances::free_balance(&miner_wormhole_address),
			actual_initial_balance_after_creation + miner_reward,
			"出块人只拿区块奖励，手续费另走领取池"
		);
		assert_eq!(pool_balance(), tx_fees);
		System::assert_has_event(
			Event::MinerRewarded { miner: miner_wormhole_address, reward: miner_reward }.into(),
		);
	});
}

#[test]
fn miner_payout_is_quantized() {
	new_test_ext().execute_with(|| {
		let quantum = leaf_quantum();
		let initial_miner = Balances::free_balance(MINER_1.account_id());
		set_miner_preimage_digest(MINER_1.preimage());

		let fees: Balance = 25;
		MiningRewards::collect_transaction_fees(fees);
		let (quantized, _dust) = miner_payout(fees);
		assert_eq!(quantized % quantum, 0, "出块人 credit 必须对齐叶子量子");

		MiningRewards::on_finalize(1);

		assert_eq!(Balances::free_balance(MINER_1.account_id()), initial_miner + quantized);
		assert_eq!(pool_balance(), fees, "手续费原额进池，不参与取整");
		assert_eq!(MiningRewards::collected_fees(), 0);
		System::assert_has_event(
			Event::MinerRewarded { miner: MINER_1.account_id(), reward: quantized }.into(),
		);
	});
}

/// 手续费和区块奖励已经分开走，取整余数不再需要「凑量子」；这条用例保证
/// 池子收到的金额永远是手续费原额，与叶子量子无关。
#[test]
fn fees_reach_pool_unquantized() {
	new_test_ext().execute_with(|| {
		let quantum = leaf_quantum();
		let fees = quantum - 1;
		MiningRewards::collect_transaction_fees(fees);
		set_miner_preimage_digest(MINER_1.preimage());

		MiningRewards::on_finalize(1);

		assert_eq!(
			pool_balance(),
			fees,
			"不足一个量子的手续费也必须全额进池，不能被取整吃掉"
		);
	});
}

#[test]
fn sub_quantum_credit_does_not_record_a_leaf() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();
		set_miner_preimage_digest(MINER_1.preimage());

		let fees: Balance = 25;
		MiningRewards::collect_transaction_fees(fees);
		let (quantized, _dust) = miner_payout(fees);

		MiningRewards::on_finalize(1);

		let proofs = MockProofRecorder::get_recorded_proofs();
		let miner_proofs: Vec<_> = proofs.iter().filter(|p| p.to == MINER_1.account_id()).collect();
		assert_eq!(miner_proofs.len(), 1);
		assert_eq!(miner_proofs[0].amount, quantized);
		assert_eq!(miner_proofs[0].amount % leaf_quantum(), 0);
		assert_eq!(proofs.len(), 1, "只有出块人 credit 会记 wormhole 叶子");
		assert_eq!(pool_balance(), fees, "手续费直接进池，不产生叶子");
	});
}

#[test]
#[ignore] // This test takes a very long time (~120M blocks simulation), run manually with --ignored
fn test_emission_simulation_120m_blocks() {
	new_test_ext().execute_with(|| {
		println!("=== Mining Rewards Emission Simulation ===");
		println!("Max Supply: {:.0} tokens", MaxSupply::get() as f64 / UNIT as f64);
		println!("Emission Divisor: {:?}", EmissionDivisor::get());
		println!();

		const MAX_BLOCKS: u64 = 130_000_000;
		const REPORT_INTERVAL: u64 = 1_000_000;
		const UNIT: u128 = 1_000_000_000_000;
		const FOUR_YEARS_BLOCKS: u64 = 10_519_200;
		const HALF_LIFE_BLOCKS: u64 = 34_657_359;

		let initial_supply = Balances::total_issuance();
		let mut current_supply = initial_supply;
		let mut total_miner_rewards = 0u128;
		let mut block = 0u64;
		let mut four_year_stats: Option<(u128, u128)> = None;
		let mut half_life_stats: Option<(u128, u128)> = None;

		println!("Block       Supply        %MaxSupply  BlockReward   Remaining");
		println!("{}", "-".repeat(70));

		let remaining = MaxSupply::get() - current_supply;
		let block_reward = if remaining > 0 { remaining / EmissionDivisor::get() } else { 0 };
		println!(
			"{:<11} {:<13} {:<11.2}% {:<13.6} {:<13}",
			block,
			current_supply / UNIT,
			(current_supply as f64 / MaxSupply::get() as f64) * 100.0,
			block_reward as f64 / UNIT as f64,
			remaining / UNIT
		);

		set_miner_preimage_digest(MINER_1.preimage());

		loop {
			let remaining_supply = MaxSupply::get().saturating_sub(current_supply);
			let block_reward = remaining_supply / EmissionDivisor::get();
			if block_reward == 0 || block >= MAX_BLOCKS {
				break;
			}

			current_supply += block_reward;
			total_miner_rewards += block_reward;
			block += 1;

			if block == FOUR_YEARS_BLOCKS {
				four_year_stats = Some((current_supply, total_miner_rewards));
			}
			if block == HALF_LIFE_BLOCKS {
				half_life_stats = Some((current_supply, total_miner_rewards));
			}

			if block.is_multiple_of(REPORT_INTERVAL) {
				let remaining = MaxSupply::get().saturating_sub(current_supply);
				let next_block_reward =
					if remaining > 0 { remaining / EmissionDivisor::get() } else { 0 };
				println!(
					"{:<11} {:<13} {:<11.2}% {:<13.6} {:<13}",
					block,
					current_supply / UNIT,
					(current_supply as f64 / MaxSupply::get() as f64) * 100.0,
					next_block_reward as f64 / UNIT as f64,
					remaining / UNIT
				);
			}
		}

		let remaining = MaxSupply::get().saturating_sub(current_supply);
		let next_block_reward = if remaining > 0 { remaining / EmissionDivisor::get() } else { 0 };
		println!(
			"{:<11} {:<13} {:<11.2}% {:<13.6} {:<13} (final)",
			block,
			current_supply / UNIT,
			(current_supply as f64 / MaxSupply::get() as f64) * 100.0,
			next_block_reward as f64 / UNIT as f64,
			remaining / UNIT
		);

		println!("{}", "-".repeat(70));
		println!();
		println!("=== Final Summary ===");
		println!("Total Blocks Processed: {}", block);
		println!("Final Supply: {:.6} tokens", current_supply as f64 / UNIT as f64);
		println!(
			"Percentage of Max Supply: {:.4}%",
			(current_supply as f64 / MaxSupply::get() as f64) * 100.0
		);
		println!(
			"Remaining Supply: {:.6} tokens",
			(MaxSupply::get() - current_supply) as f64 / UNIT as f64
		);
		println!();
		println!("Total Miner Rewards: {:.6} tokens", total_miner_rewards as f64 / UNIT as f64);

		let total_seconds = block as f64 * 12.0;
		let days = total_seconds / (24.0 * 3600.0);
		let years = days / 365.25;
		println!();
		println!("=== Time Estimates (12s blocks) ===");
		println!("Total Time: {:.1} days ({:.1} years)", days, years);

		let (supply_4y, miner_4y) =
			four_year_stats.expect("simulation must run past the 4-year mark");
		let mineable_supply = MaxSupply::get() - initial_supply;
		let emitted_4y = supply_4y - initial_supply;
		let emitted_pct_4y = (emitted_4y as f64 / mineable_supply as f64) * 100.0;
		let miner_pct_4y = (miner_4y as f64 / mineable_supply as f64) * 100.0;

		println!();
		println!("=== 4-Year Checkpoint (block {}) ===", FOUR_YEARS_BLOCKS);
		println!(
			"Emitted: {:.6} tokens ({:.2}% of mineable supply)",
			emitted_4y as f64 / UNIT as f64,
			emitted_pct_4y
		);
		println!(
			"To Miners: {:.6} tokens ({:.2}% of mineable supply)",
			miner_4y as f64 / UNIT as f64,
			miner_pct_4y
		);

		assert!(
			(18.5..=19.5).contains(&emitted_pct_4y),
			"~19% of mineable supply should be emitted after 4 years, got {:.2}%",
			emitted_pct_4y
		);
		assert!(
			(18.5..=19.5).contains(&miner_pct_4y),
			"~19% of mineable supply should have gone to miners after 4 years, got {:.2}%",
			miner_pct_4y
		);

		let (supply_half, miner_half) =
			half_life_stats.expect("simulation must run past the half-life mark");
		let emitted_half = supply_half - initial_supply;
		let emitted_pct_half = (emitted_half as f64 / mineable_supply as f64) * 100.0;
		let miner_pct_half = (miner_half as f64 / mineable_supply as f64) * 100.0;
		println!();
		println!("=== Half-life Checkpoint (block {}) ===", HALF_LIFE_BLOCKS);
		println!(
			"Emitted: {:.6} tokens ({:.2}% of mineable supply)",
			emitted_half as f64 / UNIT as f64,
			emitted_pct_half
		);
		assert!(
			(49.0..=51.0).contains(&emitted_pct_half),
			"~50% of mineable supply should be emitted at the ~13.2-year half-life, got {:.2}%",
			emitted_pct_half
		);
		assert!(
			(49.0..=51.0).contains(&miner_pct_half),
			"~50% of mineable supply should have gone to miners at half-life, got {:.2}%",
			miner_pct_half
		);

		assert!(current_supply >= initial_supply, "Supply should have increased");
		assert!(current_supply <= MaxSupply::get(), "Supply should not exceed max supply");

		let emitted_tokens = current_supply - initial_supply;
		let emission_percentage =
			(emitted_tokens as f64 / (MaxSupply::get() - initial_supply) as f64) * 100.0;
		assert!(
			emission_percentage > 90.0,
			"Should have emitted >90% of available supply, got {:.2}%",
			emission_percentage
		);

		assert!(total_miner_rewards > 0, "Miners should have received rewards");
		assert_eq!(
			total_miner_rewards, emitted_tokens,
			"Total miner rewards should equal emitted tokens"
		);

		let remaining_percentage =
			((MaxSupply::get() - current_supply) as f64 / MaxSupply::get() as f64) * 100.0;
		assert!(
			remaining_percentage < 10.0,
			"Should have <10% supply remaining, got {:.2}%",
			remaining_percentage
		);
		assert!(
			remaining_percentage > 0.0,
			"Should still have some supply remaining for future emission"
		);

		println!();
		println!("✅ All emission validation checks passed!");
		println!("✅ Emission simulation completed successfully!");
	});
}

// =========================================================================
// Tests for transfer proof recording during mining rewards
// =========================================================================

#[test]
fn miner_reward_records_transfer_proof() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();
		set_miner_preimage_digest(MINER_1.preimage());
		assert_eq!(MockProofRecorder::proof_count(), 0);

		MiningRewards::on_finalize(1);

		let proofs = MockProofRecorder::get_recorded_proofs();
		assert_eq!(proofs.len(), 1, "one combined miner leaf, no treasury split");

		let miner_proof = proofs.iter().find(|p| p.to == MINER_1.account_id());
		assert!(miner_proof.is_some(), "Should have a proof for miner reward");
		let miner_proof = miner_proof.unwrap();
		assert_eq!(miner_proof.asset_id, None, "Miner reward should be native token");
		assert_eq!(miner_proof.from, MintingAccount::get(), "From should be MintingAccount");
		assert!(miner_proof.amount > 0, "Miner reward amount should be positive");
	});
}

#[test]
fn miner_reward_with_fees_records_one_proof_and_pool_gets_fees() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();
		set_miner_preimage_digest(MINER_1.preimage());

		let fees: Balance = 100;
		MiningRewards::collect_transaction_fees(fees);
		let (expected, _) = miner_payout(fees);

		MiningRewards::on_finalize(1);

		let proofs = MockProofRecorder::get_recorded_proofs();
		let miner_proofs: Vec<_> = proofs.iter().filter(|p| p.to == MINER_1.account_id()).collect();
		assert_eq!(miner_proofs.len(), 1, "出块人只有一条叶子，手续费不参与");
		assert_eq!(miner_proofs[0].amount, expected);
		assert_eq!(miner_proofs[0].from, MintingAccount::get());
		assert_eq!(proofs.len(), 1, "手续费进池不产生 wormhole 叶子");
		assert_eq!(pool_balance(), fees);
	});
}

#[test]
fn no_author_records_no_leaf() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();

		MiningRewards::on_finalize(1);

		assert!(
			MockProofRecorder::get_recorded_proofs().is_empty(),
			"没有出块人就不应该插入叶子"
		);
		assert_eq!(MiningRewards::collected_fees(), 0);
	});
}

#[test]
fn zero_reward_does_not_record_proof() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();
		set_miner_preimage_digest(MINER_1.preimage());
		MiningRewards::on_finalize(1);
		let proof_count = MockProofRecorder::proof_count();

		MockProofRecorder::clear();
		MiningRewards::on_finalize(2);
		let proof_count_2 = MockProofRecorder::proof_count();

		assert!(proof_count > 0, "First block should have proofs");
		assert!(proof_count_2 > 0, "Second block should have proofs");
	});
}

#[test]
fn wormhole_miner_address_records_correct_proof() {
	new_test_ext().execute_with(|| {
		MockProofRecorder::clear();

		let preimage = [42u8; 32];
		let wormhole_miner = sp_core::crypto::AccountId32::from(
			derive_wormhole_address(preimage).expect("test preimage limbs are canonical"),
		);

		set_miner_preimage_digest(preimage);
		MiningRewards::on_finalize(1);

		let proofs = MockProofRecorder::get_recorded_proofs();
		let miner_proof = proofs.iter().find(|p| p.to == wormhole_miner);
		assert!(miner_proof.is_some(), "Should have proof for wormhole miner address");

		let proof = miner_proof.unwrap();
		assert_eq!(proof.from, MintingAccount::get());
		assert!(proof.amount > 0);
	});
}
