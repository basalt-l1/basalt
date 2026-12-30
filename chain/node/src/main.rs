//! Substrate Node Template CLI library.
#![warn(missing_docs)]

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
mod aura_key;
mod chain_spec;
mod cli;
mod command;
mod grandpa_key;
mod rpc;
mod service;
#[cfg(test)]
mod tests;
mod txwatch;
mod zktree_rpc;

#[allow(clippy::result_large_err)]
fn main() -> sc_cli::Result<()> {
	command::run()
}
