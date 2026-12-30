//! Service and ServiceFactory implementation. Specialized wrapper over substrate service.
//!
//! Basalt authors blocks with **Aura** (slot-based, 12 s) instead of QPoW. Block
//! production no longer burns hashrate: the authority named in `Aura.Authorities`
//! signs one block per slot it owns, and every other node only verifies the seal.
//!
//! What this module does:
//! - Network configuration and setup
//! - Transaction pool management
//! - Aura import queue + Aura block-authoring task
//! - RPC endpoint configuration
//!
//! The QPoW miner server, the external-miner protocol and the local hash loop are
//! gone, and so is `pallet-qpow` itself: the runtime no longer registers it, so the
//! per-block difficulty retarget in its `on_finalize` no longer runs. Pallet index 5
//! is left vacant so downstream indices do not shift.

use futures::FutureExt;
#[cfg(feature = "tx-logging")]
use futures::StreamExt;
use quantus_runtime::{self, apis::RuntimeApi, opaque::Block};
use sc_basic_authorship::ProposerFactory;
use sc_client_api::{Backend, HeaderBackend};
use sc_consensus::LongestChain;
use sc_consensus_aura::{ImportQueueParams, SlotProportion, StartAuraParams};
use sc_consensus_grandpa::{self, LinkHalf, SharedVoterState};
use sc_service::{error::Error as ServiceError, Configuration, DatabaseSource, TaskManager};
use sc_telemetry::{Telemetry, TelemetryWorker};
#[cfg(feature = "tx-logging")]
use sc_transaction_pool_api::InPoolTransaction;
use sc_transaction_pool_api::OffchainTransactionPoolFactory;
use sp_consensus_aura::sr25519::AuthorityPair as AuraPair;
use sp_keystore::Keystore;
use sp_timestamp::InherentDataProvider as TimestampIDP;
use std::sync::Arc;
use std::time::Duration;

/// Chain id of the `--dev` spec. Only this chain gets the well-known development
/// authority key injected automatically.
const DEV_CHAIN_ID: &str = "basalt-dev";

// ============================================================================
// Type Definitions
// ============================================================================

/// WASM host functions. The `runtime-benchmarks` build adds `ext_benchmarking_*`.
#[cfg(not(feature = "runtime-benchmarks"))]
pub type HostFunctions = sp_io::SubstrateHostFunctions;

#[cfg(feature = "runtime-benchmarks")]
pub type HostFunctions =
	(sp_io::SubstrateHostFunctions, frame_benchmarking::benchmarking::HostFunctions);

pub(crate) type FullClient =
	sc_service::TFullClient<Block, RuntimeApi, sc_executor::WasmExecutor<HostFunctions>>;
type FullBackend = sc_service::TFullBackend<Block>;
type FullSelectChain = sc_consensus::LongestChain<FullBackend, Block>;

/// Justification generation cadence, in blocks. 512 is the upstream default and
/// is what every other Substrate chain uses; changing it changes the size of the
/// justification payload peers must ship around.
///
/// Note: the block import is `sc_consensus_grandpa::GrandpaBlockImport`, built in
/// `new_partial`. Without that wrapper the client never advances `finalized`,
/// which is what exchanges and bridges wait on.
const GRANDPA_JUSTIFICATION_PERIOD: u32 = 512;

pub type Service = sc_service::PartialComponents<
	FullClient,
	FullBackend,
	FullSelectChain,
	sc_consensus::DefaultImportQueue<Block>,
	sc_transaction_pool::TransactionPoolHandle<Block, FullClient>,
	(Option<Telemetry>, LinkHalf<Block, FullClient, FullSelectChain>),
>;

/// Inject the development session keys (`//Alice`) into the keystore.
///
/// Two keys are needed, and forgetting either one produces a silent failure:
/// - **Aura (sr25519)** — signs blocks. Without it the node never authors.
/// - **GRANDPA (ed25519)** — signs finality votes. Without it blocks are produced
///   but `finalized` stays pinned to genesis forever, which looks like a healthy
///   chain until something asks for a finalised block.
///
/// `//Alice` is a **publicly known** seed. It is only used by the `basalt-dev`
/// spec, which carries no value and is expected to be thrown away. Any other
/// chain must provide its own keys with:
///
/// ```text
/// basalt-node key aura insert --chain <spec> --suri "<your secret URI>" ...
/// ```
fn insert_dev_session_keys(
	keystore_container: &sc_service::KeystoreContainer,
) -> Result<(), ServiceError> {
	use sp_application_crypto::key_types::{AURA, GRANDPA};

	let keystore = keystore_container.keystore();
	keystore
		.sr25519_generate_new(AURA, Some("//Alice"))
		.map_err(|e| ServiceError::Other(format!("failed to insert dev aura key: {e}")))?;
	keystore
		.ed25519_generate_new(GRANDPA, Some("//Alice"))
		.map_err(|e| ServiceError::Other(format!("failed to insert dev grandpa key: {e}")))?;
	log::warn!(
		"🔑 Inserted the PUBLIC development session keys (//Alice: aura sr25519 + grandpa ed25519). \
		 Never use the `{}` chain id for a network that holds value.",
		DEV_CHAIN_ID
	);
	Ok(())
}

/// Spawn the transaction logger task.
///
/// This task logs transactions as they are added to the pool.
/// Only available when the `tx-logging` feature is enabled.
#[cfg(feature = "tx-logging")]
fn spawn_transaction_logger(
	task_manager: &TaskManager,
	transaction_pool: Arc<sc_transaction_pool::TransactionPoolHandle<Block, FullClient>>,
	tx_stream: impl futures::Stream<Item = sp_core::H256> + Send + 'static,
) {
	task_manager.spawn_handle().spawn("tx-logger", None, async move {
		let tx_stream = tx_stream;
		futures::pin_mut!(tx_stream);
		while let Some(tx_hash) = tx_stream.next().await {
			if let Some(tx) = transaction_pool.ready_transaction(&tx_hash) {
				log::trace!(target: "miner", "New transaction: Hash = {:?}", tx_hash);
				let extrinsic = tx.data();
				log::trace!(target: "miner", "Payload: {:?}", extrinsic);
			} else {
				log::warn!("Transaction {:?} not found in pool", tx_hash);
			}
		}
	});
}

#[allow(clippy::result_large_err)]
pub fn new_partial(config: &Configuration) -> Result<Service, ServiceError> {
	let telemetry = config
		.telemetry_endpoints
		.clone()
		.filter(|x| !x.is_empty())
		.map(|endpoints| -> Result<_, sc_telemetry::Error> {
			let worker = TelemetryWorker::new(16)?;
			let telemetry = worker.handle().new_telemetry(endpoints);
			Ok((worker, telemetry))
		})
		.transpose()?;

	let executor = sc_service::new_wasm_executor::<HostFunctions>(&config.executor);
	let (client, backend, keystore_container, task_manager) =
		sc_service::new_full_parts::<Block, RuntimeApi, _>(
			config,
			telemetry.as_ref().map(|(_, telemetry)| telemetry.handle()),
			executor,
		)?;
	let client = Arc::new(client);

	let telemetry = telemetry.map(|(worker, telemetry)| {
		task_manager.spawn_handle().spawn("telemetry", None, worker.run());
		telemetry
	});

	// Pool type/limits come from CLI (`--pool-type`, `--pool-limit`, `--pool-kbytes`, …)
	// via `Configuration::transaction_pool`. Builder logs the selected type at create time.
	let transaction_pool = Arc::from(
		sc_transaction_pool::Builder::new(
			task_manager.spawn_essential_handle(),
			client.clone(),
			config.role.is_authority().into(),
		)
		.with_options(config.transaction_pool.clone())
		.with_prometheus(config.prometheus_registry())
		.build(),
	);

	// Aura's authoring loop needs a fork-choice rule. `LongestChain` is the same
	// rule the runtime's own fork choice assumes: the chain with the most blocks
	// wins, ties broken by the lower hash. It is also handed to GRANDPA below, so
	// it must be created here rather than in `new_full`.
	let select_chain = LongestChain::new(backend.clone());

	// GRANDPA needs its own block-import wrapper: every imported block is fed to
	// the voter so it can track the authority set and the last finalised block.
	// The `LinkHalf` is the channel between that wrapper and the voter task, which
	// `new_full` spawns. Without this pair the client never finalises anything.
	let (grandpa_block_import, grandpa_link) = sc_consensus_grandpa::block_import(
		client.clone(),
		GRANDPA_JUSTIFICATION_PERIOD,
		&client,
		select_chain.clone(),
		telemetry.as_ref().map(|x| x.handle()),
	)?;

	let slot_duration = sc_consensus_aura::slot_duration(&*client)?;

	let import_queue = sc_consensus_aura::import_queue::<AuraPair, _, _, _, _, _>(
		ImportQueueParams {
			// Blocks flow through the GRANDPA wrapper, not straight into the client,
			// otherwise the voter would never see them.
			block_import: grandpa_block_import.clone(),
			justification_import: Some(Box::new(grandpa_block_import)),
			client: client.clone(),
			create_inherent_data_providers: move |_, ()| async move {
				let timestamp = TimestampIDP::from_system_time();
				let slot = sp_consensus_aura::inherents::InherentDataProvider::
					from_timestamp_and_slot_duration(*timestamp, slot_duration);
				Ok((slot, timestamp))
			},
			spawner: &task_manager.spawn_essential_handle(),
			registry: config.prometheus_registry(),
			check_for_equivocation: Default::default(),
			telemetry: None,
			compatibility_mode: Default::default(),
		},
	)?;

	Ok(sc_service::PartialComponents {
		client,
		backend,
		task_manager,
		import_queue,
		keystore_container,
		select_chain,
		transaction_pool,
		other: (telemetry, grandpa_link),
	})
}

/// The runtime's `DbWeight` is priced for ParityDb; a RocksDB node imports DB-heavy
/// blocks slower than their weight claims. Called after the database has been opened, so
/// for `Auto` a RocksDB manifest at `rocksdb_path` means RocksDB is what was opened.
fn warn_if_rocksdb(database: &DatabaseSource) {
	let path = match database {
		DatabaseSource::RocksDb { path, .. } => path,
		DatabaseSource::Auto { rocksdb_path, .. } if rocksdb_path.join("CURRENT").is_file() =>
			rocksdb_path,
		_ => return,
	};
	log::warn!(
		"Running on RocksDB at {}. This chain's weights assume ParityDb, which is several \
		 times faster for state access; block import will be slower than priced. Migrate \
		 with `export-blocks`, then `import-blocks --database paritydb --state-pruning \
		 archive-canonical` into a fresh base path (see README, \"Database Backend\").",
		path.display()
	);
}

/// Builds a new service for a full client.
#[allow(clippy::result_large_err)]
pub fn new_full<
	N: sc_network::NetworkBackend<Block, <Block as sp_runtime::traits::Block>::Hash>,
>(
	config: Configuration,
	enable_peer_sharing: bool,
	sync_max_timeouts_before_drop: u32,
	sync_disable_major_sync_gating: bool,
	sync_block_request_timeout: u64,
) -> Result<TaskManager, ServiceError> {
	let sc_service::PartialComponents {
		client,
		backend,
		mut task_manager,
		import_queue,
		keystore_container,
		select_chain,
		transaction_pool,
		other: (mut telemetry, grandpa_link),
	} = new_partial(&config)?;

	warn_if_rocksdb(&config.database);

	#[cfg(feature = "tx-logging")]
	let tx_stream_for_logger = transaction_pool.clone().import_notification_stream();

	let timeout = std::time::Duration::from_secs(sync_block_request_timeout);
	sc_network_sync::set_block_request_timeout(timeout);
	sc_network::set_transport_timeout(timeout);

	let mut net_config = sc_network::config::FullNetworkConfiguration::<
		Block,
		<Block as sp_runtime::traits::Block>::Hash,
		N,
	>::new(&config.network, config.prometheus_registry().cloned());
	let metrics = N::register_notification_metrics(config.prometheus_registry());

	// GRANDPA talks over its own notification protocol, and that protocol must be
	// registered *before* the network is built — afterwards there is no way to add
	// one. The protocol name is derived from the genesis hash so that nodes on a
	// different chain (or a different `fork_id`) never see each other's votes.
	let grandpa_protocol_name: sc_network::ProtocolName = {
		let genesis = client.info().genesis_hash;
		let chain_prefix = match config.chain_spec.fork_id() {
			Some(fork_id) => format!("/{}/{}", hex::encode(genesis), fork_id),
			None => format!("/{}", hex::encode(genesis)),
		};
		format!("{chain_prefix}/grandpa/1").into()
	};
	let (grandpa_notification_config, grandpa_notification_service) =
		sc_consensus_grandpa::grandpa_peers_set_config::<Block, N>(
			grandpa_protocol_name.clone(),
			metrics.clone(),
			net_config.peer_store_handle(),
		);
	net_config.add_notification_protocol(grandpa_notification_config);

	let (network, system_rpc_tx, tx_handler_controller, sync_service) =
		sc_service::build_network(sc_service::BuildNetworkParams {
			config: &config,
			net_config,
			client: client.clone(),
			transaction_pool: transaction_pool.clone(),
			spawn_handle: task_manager.spawn_handle(),
			import_queue,
			block_announce_validator_builder: None,
			warp_sync_config: None,
			block_relay: None,
			metrics,
		})?;

	sync_service.set_max_timeouts_before_drop(sync_max_timeouts_before_drop);
	sync_service.set_disable_major_sync_gating(sync_disable_major_sync_gating);
	log::debug!(
		"Applied CLI sync flags: max_timeouts_before_drop={}, disable_major_sync_gating={}",
		sync_max_timeouts_before_drop,
		sync_disable_major_sync_gating
	);

	if config.offchain_worker.enabled {
		let offchain_workers =
			sc_offchain::OffchainWorkers::new(sc_offchain::OffchainWorkerOptions {
				runtime_api_provider: client.clone(),
				is_validator: config.role.is_authority(),
				keystore: Some(keystore_container.keystore()),
				offchain_db: backend.offchain_storage(),
				transaction_pool: Some(OffchainTransactionPoolFactory::new(
					transaction_pool.clone(),
				)),
				network_provider: Arc::new(network.clone()),
				enable_http_requests: true,
				custom_extensions: |_| vec![],
			})?;
		task_manager.spawn_handle().spawn(
			"offchain-workers-runner",
			"offchain-worker",
			offchain_workers.run(client.clone(), task_manager.spawn_handle()).boxed(),
		);
	}

	let role = config.role;
	let force_authoring = config.force_authoring;
	let is_dev_chain = config.chain_spec.id() == DEV_CHAIN_ID;
	let node_name = config.network.node_name.clone();
	let prometheus_registry = config.prometheus_registry().cloned();

	let rpc_extensions_builder = {
		let client = client.clone();
		let pool = transaction_pool.clone();
		let network_for_rpc = if enable_peer_sharing { Some(network.clone()) } else { None };

		Box::new(move |_| {
			let deps = crate::rpc::FullDeps {
				client: client.clone(),
				pool: pool.clone(),
				network: network_for_rpc.clone(),
			};
			crate::rpc::create_full(deps).map_err(Into::into)
		})
	};

	log::info!("🧹 Blocks pruning mode: {:?}", config.blocks_pruning);
	log::info!("📦 State pruning mode: {:?}", config.state_pruning);

	let _rpc_handlers = sc_service::spawn_tasks(sc_service::SpawnTasksParams {
		network: network.clone(),
		client: client.clone(),
		keystore: keystore_container.keystore(),
		task_manager: &mut task_manager,
		transaction_pool: transaction_pool.clone(),
		rpc_builder: rpc_extensions_builder,
		backend,
		system_rpc_tx,
		tx_handler_controller,
		sync_service: sync_service.clone(),
		config,
		telemetry: telemetry.as_mut(),
		tracing_execute_block: None,
	})?;

	// ---- 开发链的会话密钥 ----
	//
	// 必须赶在 GRANDPA voter 启动之前插入：voter 第一轮就要在 keystore 里找自己的
	// 授权钥，找不到就直接不投票，之后即使补上也不会自动恢复。
	if is_dev_chain && role.is_authority() {
		insert_dev_session_keys(&keystore_container)?;
	}

	// ---- GRANDPA voter ----
	//
	// This is what makes `finalized` advance. Without it `best` grows forever while
	// `finalized` stays on the genesis block: nothing is ever irreversibly confirmed,
	// which breaks exchange deposits, bridges and light clients.
	//
	// A non-authority full node runs the same voter in observer mode; it still tracks
	// finality, it just does not vote.
	{
		let shared_voter_state = SharedVoterState::empty();
		let grandpa_config = sc_consensus_grandpa::Config {
			// Upstream default. Controls how long a vote is gossiped before the voter
			// gives up on waiting for it in the current round.
			gossip_duration: Duration::from_millis(333),
			justification_generation_period: GRANDPA_JUSTIFICATION_PERIOD,
			observer_enabled: false,
			local_role: role,
			name: Some(node_name.clone()),
			keystore: Some(keystore_container.keystore()),
			telemetry: telemetry.as_ref().map(|x| x.handle()),
			protocol_name: grandpa_protocol_name,
		};

		let grandpa_voter = sc_consensus_grandpa::run_grandpa_voter(
			sc_consensus_grandpa::GrandpaParams {
				config: grandpa_config,
				link: grandpa_link,
				network: network.clone(),
				sync: sync_service.clone(),
				notification_service: grandpa_notification_service,
				voting_rule: sc_consensus_grandpa::VotingRulesBuilder::default().build(),
				prometheus_registry: prometheus_registry.clone(),
				shared_voter_state,
				telemetry: telemetry.as_ref().map(|x| x.handle()),
				offchain_tx_pool_factory: OffchainTransactionPoolFactory::new(
					transaction_pool.clone(),
				),
			},
		)?;

		task_manager
			.spawn_essential_handle()
			.spawn_blocking("grandpa-voter", None, grandpa_voter);
		log::info!("🟢 GRANDPA voter spawned");
	}

	if role.is_authority() {
		let proposer_factory = ProposerFactory::new(
			task_manager.spawn_handle(),
			client.clone(),
			transaction_pool.clone(),
			prometheus_registry.as_ref(),
			None,
		);

		let slot_duration = sc_consensus_aura::slot_duration(&*client)?;
		log::info!("⏱️  Aura slot duration: {} ms", slot_duration.as_millis());

		let aura = sc_consensus_aura::start_aura::<AuraPair, _, _, _, _, _, _, _, _, (), _>(
			StartAuraParams {
				slot_duration,
				client: client.clone(),
				select_chain,
				block_import: client.clone(),
				proposer_factory,
				sync_oracle: sync_service.clone(),
				justification_sync_link: sync_service.clone(),
				create_inherent_data_providers: move |_, ()| async move {
					let timestamp = TimestampIDP::from_system_time();
					let slot = sp_consensus_aura::inherents::InherentDataProvider::
						from_timestamp_and_slot_duration(*timestamp, slot_duration);
					Ok((slot, timestamp))
				},
				force_authoring,
				backoff_authoring_blocks: Option::<()>::None,
				keystore: keystore_container.keystore(),
				block_proposal_slot_portion: SlotProportion::new(2f32 / 3f32),
				max_block_proposal_slot_portion: None,
				telemetry: telemetry.as_ref().map(|x| x.handle()),
				compatibility_mode: Default::default(),
			},
		)?;

		task_manager
			.spawn_essential_handle()
			.spawn("aura", Some("block-authoring"), aura);

		log::info!("🟣 Aura block authoring task spawned");

		#[cfg(feature = "tx-logging")]
		spawn_transaction_logger(&task_manager, transaction_pool, tx_stream_for_logger);
	}

	Ok(task_manager)
}
