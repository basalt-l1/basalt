//! Basalt chain specs.
//!
//! Basalt is a fork of Quantus with a different genesis economics (70 / 20 / 10)
//! and its own SS58 prefix. Nothing here points at Quantus infrastructure: the
//! upstream bootnodes, telemetry endpoints and chain ids are all removed, so a
//! node started from this binary cannot accidentally join the Quantus network.

use quantus_runtime::{
	genesis_config_presets::{BASALT_RUNTIME_PRESET, HEISENBERG_RUNTIME_PRESET},
	WASM_BINARY,
};
use sc_service::{ChainType, Properties};
use serde_json::json;

/// Specialized `ChainSpec`. This is a specialization of the general Substrate ChainSpec type.
pub type ChainSpec = sc_service::GenericChainSpec;

/// Basalt's SS58 prefix.
///
/// 1338 is not claimed in `paritytech/ss58-registry` (1337 belongs to Bajun).
/// Addresses encoded with it start with `ba`, which is a coincidence worth keeping:
/// the team address renders as `bamcAE1A9yvEMR1x7Z6NUnGbr2gHMP3dazPsRVVvEcdBkjLFj`.
///
/// This is provisional until the prefix is registered upstream. Changing it later
/// changes every address *string* on the chain while leaving the underlying
/// `AccountId32` untouched, so it must be settled before mainnet launch.
pub const SS58_PREFIX: u16 = 1338;

/// Display ticker. Matches `TEAM_RESERVE` / `FREE_CLAIM_POOL` units in the runtime.
pub const TOKEN_SYMBOL: &str = "BSLT";

fn basalt_properties() -> Properties {
	let mut properties = Properties::new();
	properties.insert("tokenDecimals".into(), json!(12));
	properties.insert("tokenSymbol".into(), json!(TOKEN_SYMBOL));
	properties.insert("ss58Format".into(), json!(SS58_PREFIX));
	properties
}

/// Local development chain. Single validator, instant blocks, `--dev` uses this.
pub fn development_chain_spec() -> Result<ChainSpec, String> {
	Ok(ChainSpec::builder(
		WASM_BINARY.ok_or_else(|| "Basalt runtime wasm not available".to_string())?,
		None,
	)
	.with_name("Basalt Dev")
	.with_id("basalt-dev")
	.with_protocol_id("basalt")
	.with_chain_type(ChainType::Development)
	.with_genesis_config_preset_name(sp_genesis_builder::DEV_RUNTIME_PRESET)
	.with_properties(basalt_properties())
	.build())
}

/// Public testnet. Genesis endows the well-known Dilithium accounts
/// (`crystal_alice` / `dilithium_bob` / `crystal_charlie`) so integrators and CI
/// can exercise transfers and governance without distributing secrets. Tokens
/// have no monetary value and the network may be reset at any time.
///
/// No bootnodes yet: they are added once there is more than one node to dial.
pub fn testnet_chain_spec() -> Result<ChainSpec, String> {
	Ok(ChainSpec::builder(
		WASM_BINARY.ok_or_else(|| "Basalt runtime wasm not available".to_string())?,
		None,
	)
	.with_name("Basalt Testnet")
	.with_id("basalt-testnet")
	.with_protocol_id("basalt")
	.with_chain_type(ChainType::Live)
	.with_genesis_config_preset_name(HEISENBERG_RUNTIME_PRESET)
	.with_properties(basalt_properties())
	.build())
}

/// Mainnet.
///
/// Genesis is exactly 16.8M BSLT — 12.6M in the free-claim pool, 2.1M to the
/// team account, 2.1M to the airdrop/ecosystem account — and that is the whole
/// supply: block rewards are switched off, so the remaining 4.2M of the 21M
/// ceiling is never minted. No test accounts, no vesting table, no treasury
/// endowment beyond the team account itself. Bootnodes are added once
/// infrastructure exists.
pub fn mainnet_chain_spec() -> Result<ChainSpec, String> {
	Ok(ChainSpec::builder(
		WASM_BINARY.ok_or_else(|| "Basalt runtime wasm not available".to_string())?,
		None,
	)
	.with_name("Basalt")
	.with_id("basalt")
	.with_protocol_id("basalt")
	.with_chain_type(ChainType::Live)
	.with_genesis_config_preset_name(BASALT_RUNTIME_PRESET)
	.with_properties(basalt_properties())
	.build())
}
