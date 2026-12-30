//! Constructs a signed `pallet-freeclaim` extrinsic and prints its hex.
//!
//! This exists so the byte layout never has to be hand-derived. It uses the
//! runtime's own `UncheckedExtrinsic`, `TxExtension` tuple and signature type, so
//! whatever it prints is by construction the encoding the chain expects. The
//! wallet's JS implementation is validated against this tool's output.
//!
//! ```text
//! BASALT_MNEMONIC="word word ..." basalt-claim-cli claim    <index> <tx_nonce> <genesis_hex> [tip]
//! BASALT_MNEMONIC="word word ..." basalt-claim-cli promoted <index> <tx_nonce> <genesis_hex> [tip]
//! BASALT_MNEMONIC="word word ..." basalt-claim-cli grant    <index> <tx_nonce> <genesis_hex> <who_ss58> [tip]
//! ```
//!
//! `tx_nonce` is the account's transaction counter from `System.Account`, not a
//! claim argument — neither `claim` nor `claim_promoted` takes an argument.
//!
//! `grant` must be run with the promotion authority's mnemonic: the runtime
//! rejects it from anyone else. It is the step that turns a tweet into a usable
//! credit, and the only place where trust enters the design.

use codec::Encode;
use frame_metadata_hash_extension::CheckMetadataHash;
use frame_system::{
	CheckEra, CheckGenesis, CheckNonce, CheckNonZeroSender, CheckSpecVersion, CheckTxVersion,
	CheckWeight, WeightReclaim,
};
use pallet_transaction_payment::ChargeTransactionPayment;
use qp_dilithium_crypto::{types::DilithiumSignatureScheme, Dilithium87Pair};
use qp_rusty_crystals_hdwallet::derive_key_from_mnemonic;
use quantus_runtime::{
	transaction_extensions::{ReversibleTransactionExtension, WormholeProofRecorderExtension},
	AccountId, Runtime, RuntimeCall, TxExtension, UncheckedExtrinsic, VERSION,
};
use sp_core::{crypto::Ss58Codec, Pair};
use sp_runtime::{generic::Era, traits::IdentifyAccount};

/// BIP44 coin type used by the upstream HD wallet crate. Kept identical to the
/// wallet so both derive the same account from the same phrase.
const DILITHIUM_CHAIN_ID: &str = "189189'";

fn die(msg: &str) -> ! {
	eprintln!("error: {msg}");
	std::process::exit(1);
}

fn parse_u64(s: &str, name: &str) -> u64 {
	s.parse().unwrap_or_else(|_| die(&format!("{name} must be a u64, got {s:?}")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
	Claim,
	Promoted,
	Grant,
}

fn main() {
	// SS58 prefix 1338 is Basalt's own, and `from_ss58check` refuses unknown
	// formats until the process-wide default is set.
	sp_core::crypto::set_default_ss58_version(sp_core::crypto::Ss58AddressFormat::custom(
		quantus_runtime::SS58_PREFIX,
	));

	let args: Vec<String> = std::env::args().skip(1).collect();
	if args.len() < 2 {
		die(
			"usage:\n  \
			 basalt-claim-cli claim-to <who_ss58>            (unsigned, no fee, no account needed)\n  \
			 basalt-claim-cli promoted-to <who_ss58>         (unsigned, needs a promotion credit)\n  \
			 BASALT_MNEMONIC=... basalt-claim-cli claim    <index> <tx_nonce> <genesis> [tip]\n  \
			 BASALT_MNEMONIC=... basalt-claim-cli promoted <index> <tx_nonce> <genesis> [tip]\n  \
			 BASALT_MNEMONIC=... basalt-claim-cli grant    <index> <tx_nonce> <genesis> <who_ss58> [tip]",
		);
	}

	// ---- unsigned modes: no mnemonic, no nonce, no fee ----
	if args[0] == "claim-to" || args[0] == "promoted-to" {
		let promoted = args[0] == "promoted-to";
		let who = AccountId::from_ss58check(&args[1])
			.unwrap_or_else(|e| die(&format!("bad <who_ss58>: {e:?}")));

		// `claim_to` is call 3, `claim_promoted_to` is call 4, both take the
		// AccountId as their only argument.
		let call = if promoted {
			RuntimeCall::FreeClaim(pallet_freeclaim::Call::<Runtime>::claim_promoted_to {
				who: who.clone(),
			})
		} else {
			RuntimeCall::FreeClaim(pallet_freeclaim::Call::<Runtime>::claim_to { who: who.clone() })
		};

		// Unsigned extrinsic: compact(len) ‖ 0x04 ‖ call
		let call_bytes = call.encode();
		let mut body = Vec::with_capacity(call_bytes.len() + 1);
		body.push(0x04);
		body.extend_from_slice(&call_bytes);

		let mut out = Vec::with_capacity(body.len() + 4);
		let mut len = body.len() as u64;
		// SCALE compact length prefix
		if len < 1 << 6 {
			out.push((len as u8) << 2);
		} else if len < 1 << 14 {
			out.extend_from_slice(&(((len as u16) << 2) | 0b01).to_le_bytes());
		} else {
			let raw = len.to_le_bytes();
			let mut n = 8;
			while n > 4 && raw[n - 1] == 0 {
				n -= 1;
			}
			out.push((((n - 4) as u8) << 2) | 0b11);
			out.extend_from_slice(&raw[..n]);
		}
		out.extend_from_slice(&body);

		println!("mode={}", args[0]);
		println!("who={}", who.to_ss58check());
		println!("call_hex={}", hex::encode(&call_bytes));
		println!("body_len={}", out.len());
		println!("extrinsic=0x{}", hex::encode(&out));
		return;
	}

	let args: Vec<String> = args;
	if args.len() < 4 {
		die("signed modes need <index> <tx_nonce> <genesis_hash_hex>");
	}

	let mode = match args[0].as_str() {
		"claim" => Mode::Claim,
		"promoted" => Mode::Promoted,
		"grant" => Mode::Grant,
		other => die(&format!("unknown mode {other:?}, expected claim | promoted | grant")),
	};

	let mnemonic = std::env::var("BASALT_MNEMONIC")
		.unwrap_or_else(|_| die("set BASALT_MNEMONIC to the 24-word phrase"));

	let index: u32 = args[1].parse().unwrap_or_else(|_| die("index must be a u32"));
	let tx_nonce = parse_u64(&args[2], "tx_nonce");
	let genesis_hex = args[3].trim_start_matches("0x");

	// `grant` takes the target address where the others take the tip, so the
	// optional argument moves one slot to the right for that mode.
	let (target, tip_arg) = if mode == Mode::Grant {
		let who = args.get(4).unwrap_or_else(|| die("grant needs <who_ss58>"));
		(Some(who.as_str()), args.get(5))
	} else {
		(None, args.get(4))
	};
	let tip: u128 = tip_arg.map(|t| parse_u64(t, "tip")).unwrap_or(0) as u128;

	let genesis_bytes = hex::decode(genesis_hex).unwrap_or_else(|_| die("genesis hash must be hex"));
	if genesis_bytes.len() != 32 {
		die("genesis hash must be 32 bytes");
	}
	let mut genesis_hash = [0u8; 32];
	genesis_hash.copy_from_slice(&genesis_bytes);
	let genesis_hash = sp_core::H256::from(genesis_hash);

	// ---- key derivation (identical to the wallet and to `quantus-node key quantus`)
	let path = format!("m/44'/{DILITHIUM_CHAIN_ID}/{index}'/0'/0'");
	let keypair = derive_key_from_mnemonic(&mnemonic, None, &path)
		.unwrap_or_else(|e| die(&format!("HD derivation failed: {e:?}")));
	let pair = Dilithium87Pair::from_keypair(keypair);
	let account = pair.public().into_account();
	let address = account.to_ss58check_with_version(sp_core::crypto::Ss58AddressFormat::custom(
		quantus_runtime::SS58_PREFIX,
	));

	// ---- call
	let call = match mode {
		Mode::Claim => RuntimeCall::FreeClaim(pallet_freeclaim::Call::<Runtime>::claim {}),
		Mode::Promoted =>
			RuntimeCall::FreeClaim(pallet_freeclaim::Call::<Runtime>::claim_promoted {}),
		Mode::Grant => {
			let who = AccountId::from_ss58check(target.unwrap())
				.unwrap_or_else(|e| die(&format!("bad <who_ss58>: {e:?}")));
			RuntimeCall::FreeClaim(pallet_freeclaim::Call::<Runtime>::grant_promotion { who })
		},
	};

	// ---- signed extensions, in the exact order of `TxExtension`
	let extra: TxExtension = (
		CheckNonZeroSender::<Runtime>::new(),
		CheckSpecVersion::<Runtime>::new(),
		CheckTxVersion::<Runtime>::new(),
		CheckGenesis::<Runtime>::new(),
		CheckEra::<Runtime>::from(Era::immortal()),
		CheckNonce::<Runtime>::from(tx_nonce as u32),
		CheckWeight::<Runtime>::new(),
		ReversibleTransactionExtension::<Runtime>::new(),
		WormholeProofRecorderExtension::<Runtime>::new(),
		ChargeTransactionPayment::<Runtime>::from(tip),
		CheckMetadataHash::<Runtime>::new(false),
		WeightReclaim::<Runtime>::new(),
	);

	// The signed payload is `call ++ extra ++ implicit`. `implicit` is assembled
	// here rather than through `SignedPayload::new` because `CheckGenesis` and
	// `CheckEra` read `System.BlockHash(0)` from storage, which a plain process
	// does not have. For an immortal era both resolve to the genesis hash, so the
	// tuple below is exactly what the runtime would produce:
	//
	//   CheckNonZeroSender        ()
	//   CheckSpecVersion          u32
	//   CheckTxVersion            u32
	//   CheckGenesis              H256
	//   CheckEra                  H256
	//   CheckNonce                ()
	//   CheckWeight               ()
	//   ReversibleTransaction     ()
	//   WormholeProofRecorder     ()
	//   ChargeTransactionPayment  ()
	//   CheckMetadataHash         Option<[u8; 32]>  (None)
	//   WeightReclaim             ()
	let implicit = (
		(),
		VERSION.spec_version,
		VERSION.transaction_version,
		genesis_hash,
		genesis_hash,
		(),
		(),
		(),
		(),
		(),
		Option::<[u8; 32]>::None,
		(),
	);

	let call_bytes = call.encode();
	let extra_bytes = extra.encode();
	let implicit_bytes = implicit.encode();

	let mut payload = call_bytes.clone();
	payload.extend(&extra_bytes);
	payload.extend(&implicit_bytes);

	// `Pair::sign` applies the `EXTRINSIC` FIPS-204 context internally, which is
	// exactly what `DilithiumSignatureScheme::verify` expects on chain.
	let signature = DilithiumSignatureScheme::Dilithium87(pair.sign(&payload));

	let xt = UncheckedExtrinsic::new_signed(call, account.into(), signature, extra);

	println!("signer={address}");
	println!("mode={}", match mode {
		Mode::Claim => "claim",
		Mode::Promoted => "promoted",
		Mode::Grant => "grant",
	});
	println!("spec_version={}", VERSION.spec_version);
	println!("transaction_version={}", VERSION.transaction_version);
	println!("genesis={genesis_hex}");
	println!("tx_nonce={tx_nonce}");
	println!("call_hex={}", hex::encode(&call_bytes));
	println!("extra_hex={}", hex::encode(&extra_bytes));
	let body = xt.encode();
	println!("body_len={}", body.len());
	println!("extrinsic=0x{}", hex::encode(&body));
}
