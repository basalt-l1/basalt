//! GRANDPA 最终性密钥管理（ed25519）。
//!
//! 为什么需要这个文件：`key aura` 只处理 sr25519 出块密钥，而 GRANDPA voter
//! 签名用的是 **ed25519**，两者在 keystore 里是不同的 key type（`aura` / `gran`）。
//! 上游 `sc_cli key insert` 在这个 fork 里是 `unimplemented!()`，`--scheme`
//! 只接受 Dilithium，所以没有任何 CLI 途径生成/写入 ed25519 密钥。
//!
//! 后果很具体：主网的 `BASALT_GRANDPA_AUTHORITY` 一直停在 `//Alice` 的公开
//! 公钥上。那是 Substrate 众所周知的开发种子，全世界都能推导出私钥 —— 单验证人
//! 集合下 1 票就是 100% 权重，等于最终性可被任意伪造。要么换成真密钥，要么
//! 最终性根本投不出来（keystore 里的密钥不在权威集合里）。两种都不能上线。
//!
//! 这个子命令把那条路补上：`generate` 造一对，`insert` 写进 keystore，
//! 公钥填进 runtime 的 `BASALT_GRANDPA_AUTHORITY`。
//!
//! 私钥只写进 keystore，不打印、不落日志。`generate` 是唯一会把助记词打到
//! 终端的命令，且只在用户自己主动执行时发生。

use clap::{Parser, Subcommand};
use sc_cli::{Error, Result};
use sc_keystore::LocalKeystore;
use sp_application_crypto::key_types::GRANDPA;
use sp_core::{crypto::Ss58Codec, ed25519, Pair};
use sp_keystore::Keystore;
use std::path::PathBuf;

/// 主网的 SS58 前缀。`to_ss58check()` 的默认前缀是 42（通用地址），跟创世里
/// 用的 1338 编码出来的字符串不一样，容易让人误以为「公钥对不上」。这里统一
/// 按 1338 打印，跟 `BASALT_GRANDPA_AUTHORITY` 的注释保持一致。
const SS58_PREFIX: u16 = 1338;

fn ss58_of(public: &ed25519::Public) -> String {
	public.to_ss58check_with_version(sp_core::crypto::Ss58AddressFormat::custom(SS58_PREFIX))
}

#[derive(Debug, Subcommand)]
pub enum GrandpaKeyCmd {
	/// 生成一对新的 ed25519 GRANDPA 密钥（打印助记词和公钥）
	Generate(GrandpaKeyGenerateCmd),
	/// 从 URI 推导公钥，不写盘（用来核对助记词和创世公钥是否一致）
	Inspect(GrandpaKeyInspectCmd),
	/// 把密钥写进指定 keystore 目录
	Insert(GrandpaKeyInsertCmd),
}

#[derive(Debug, Parser)]
pub struct GrandpaKeyGenerateCmd {}

impl GrandpaKeyGenerateCmd {
	pub fn run(&self) -> Result<()> {
		let (pair, phrase, _seed) = ed25519::Pair::generate_with_phrase(None);
		let public = pair.public();

		println!("GRANDPA 最终性密钥已生成。");
		println!();
		println!("  公钥 (hex)  0x{}", hex::encode(public.0));
		println!("  公钥 (ss58) {}", ss58_of(&public));
		println!();
		println!("  助记词（离线抄下来，不要发到任何聊天工具里）");
		println!("  {phrase}");
		println!();
		println!("下一步：");
		println!("  1. 把上面的 hex 公钥填进 runtime 的 BASALT_GRANDPA_AUTHORITY，重新编译");
		println!("  2. 用 key grandpa insert 把助记词写进验证人节点的 keystore");
		println!();
		println!("注意：这是 ed25519 密钥，跟 Aura 的 sr25519 出块密钥是两把，不能混用。");
		Ok(())
	}
}

#[derive(Debug, Parser)]
pub struct GrandpaKeyInspectCmd {
	/// 助记词，或 `//Alice` 这类开发种子
	#[arg(long, value_name = "URI")]
	pub suri: String,
}

impl GrandpaKeyInspectCmd {
	pub fn run(&self) -> Result<()> {
		let pair = ed25519::Pair::from_string(&self.suri, None)
			.map_err(|e| Error::Input(format!("无法解析 URI：{e:?}")))?;
		let public = pair.public();
		println!("  公钥 (hex)  0x{}", hex::encode(public.0));
		println!("  公钥 (ss58) {}", ss58_of(&public));
		Ok(())
	}
}

#[derive(Debug, Parser)]
pub struct GrandpaKeyInsertCmd {
	/// 助记词，或 `//Alice` 这类开发种子。也可以用 `--suri-file` 从文件读。
	#[arg(long, value_name = "URI", conflicts_with = "suri_file")]
	pub suri: Option<String>,

	/// 从一个文件读 URI（避免助记词出现在 shell 历史和进程列表里）
	#[arg(long, value_name = "PATH")]
	pub suri_file: Option<PathBuf>,

	/// keystore 目录，例如 /var/lib/basalt/chains/basalt/keystore
	#[arg(long, value_name = "DIR")]
	pub keystore_path: PathBuf,
}

impl GrandpaKeyInsertCmd {
	pub fn run(&self) -> Result<()> {
		let suri = match (&self.suri, &self.suri_file) {
			(Some(uri), _) => uri.trim().to_string(),
			(None, Some(path)) => std::fs::read_to_string(path)
				.map_err(|e| Error::Input(format!("读不了 {}：{e}", path.display())))?
				.trim()
				.to_string(),
			(None, None) => return Err(Error::Input("需要 --suri 或 --suri-file 之一".into())),
		};
		if suri.is_empty() {
			return Err(Error::Input("URI 是空的".into()));
		}

		// 必须先推导出公钥，再调 `insert` 持久化。
		// 不能用 `ed25519_generate_new` —— 它走的是 `insert_ephemeral_from_seed`，
		// 只写内存不落盘，进程退出后 keystore 目录仍然是空的。
		let pair = ed25519::Pair::from_string(&suri, None)
			.map_err(|e| Error::Input(format!("无法解析 URI：{e:?}")))?;
		let public = pair.public();

		// `open` 会在目录不存在时创建它。
		let keystore = LocalKeystore::open(&self.keystore_path, None)
			.map_err(|e| Error::Input(format!("打不开 keystore：{e:?}")))?;

		keystore
			.insert(GRANDPA, &suri, &public.0)
			.map_err(|_| Error::Input("写入 keystore 失败（URI 无效或权限不足）".into()))?;

		// 回读确认真的落盘了，而不是只在内存里。
		let stored = keystore
			.keys(GRANDPA)
			.map_err(|e| Error::Input(format!("回读 keystore 失败：{e:?}")))?;
		if !stored.iter().any(|k| k.as_slice() == public.0.as_slice()) {
			return Err(Error::Input(
				"写入后回读不到该公钥：keystore 没有真正持久化".into(),
			));
		}

		println!("已写入 keystore：{}", self.keystore_path.display());
		println!("  公钥 (hex)  0x{}", hex::encode(public.0));
		println!("  公钥 (ss58) {}", ss58_of(&public));
		println!();
		println!(
			"确认这个公钥和 runtime 里的 BASALT_GRANDPA_AUTHORITY 完全一致，否则 GRANDPA 一票都投不出去。"
		);
		Ok(())
	}
}
