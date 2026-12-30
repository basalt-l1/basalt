//! Aura 出块密钥管理。
//!
//! 上游的 `sc_cli key insert` 在这个 fork 里是 `unimplemented!()`：作者的理由是
//! Dilithium 公钥（2592 字节）没法当 keystore 的文件名，于是把整个实现注释掉了。
//! 但 Aura 用的是 32 字节的 sr25519 公钥，当文件名完全没问题。
//!
//! 结果就是：**没有任何 CLI 途径把出块密钥写进 keystore**，只有硬编码的 `//Alice`。
//! 主网部署必须有这条通路，所以这里实现一个只处理 sr25519 的最小版本。
//!
//! 注意：私钥只写进 keystore，不打印、不落日志。`generate` 是唯一会把助记词打到
//! 终端的命令，且只在用户自己主动执行时发生。

use clap::{Parser, Subcommand};
use sc_cli::{Error, Result};
use sc_keystore::LocalKeystore;
use sp_application_crypto::key_types::AURA;
use sp_core::{crypto::Ss58Codec, sr25519, Pair};
use sp_keystore::Keystore;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum AuraKeyCmd {
    /// 生成一对新的 sr25519 出块密钥（打印助记词和公钥）
    Generate(AuraKeyGenerateCmd),
    /// 从 URI 推导公钥，不写盘（用来核对助记词和创世公钥是否一致）
    Inspect(AuraKeyInspectCmd),
    /// 把密钥写进指定 keystore 目录
    Insert(AuraKeyInsertCmd),
}

#[derive(Debug, Parser)]
pub struct AuraKeyGenerateCmd {}

impl AuraKeyGenerateCmd {
    pub fn run(&self) -> Result<()> {
        let (pair, phrase, _seed) = sr25519::Pair::generate_with_phrase(None);
        let public = pair.public();

        println!("出块密钥已生成。");
        println!();
        println!("  公钥 (hex)  0x{}", hex::encode(public.0));
        println!("  公钥 (ss58) {}", public.to_ss58check());
        println!();
        println!("  助记词（离线抄下来，不要发到任何聊天工具里）");
        println!("  {phrase}");
        println!();
        println!("下一步：");
        println!("  1. 把上面的 hex 公钥填进 runtime 的 BASALT_AURA_AUTHORITY，重新编译");
        println!("  2. 用 key aura insert 把助记词写进验证人节点的 keystore");
        Ok(())
    }
}

#[derive(Debug, Parser)]
pub struct AuraKeyInspectCmd {
    /// 助记词，或 `//Alice` 这类开发种子
    #[arg(long, value_name = "URI")]
    pub suri: String,
}

impl AuraKeyInspectCmd {
    pub fn run(&self) -> Result<()> {
        let pair = sr25519::Pair::from_string(&self.suri, None)
            .map_err(|e| Error::Input(format!("无法解析 URI：{e:?}")))?;
        let public = pair.public();
        println!("  公钥 (hex)  0x{}", hex::encode(public.0));
        println!("  公钥 (ss58) {}", public.to_ss58check());
        Ok(())
    }
}

#[derive(Debug, Parser)]
pub struct AuraKeyInsertCmd {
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

impl AuraKeyInsertCmd {
    pub fn run(&self) -> Result<()> {
        let suri = match (&self.suri, &self.suri_file) {
            (Some(uri), _) => uri.trim().to_string(),
            (None, Some(path)) => std::fs::read_to_string(path)
                .map_err(|e| Error::Input(format!("读不了 {}：{e}", path.display())))?
                .trim()
                .to_string(),
            (None, None) => {
                return Err(Error::Input(
                    "需要 --suri 或 --suri-file 之一".into(),
                ))
            }
        };
        if suri.is_empty() {
            return Err(Error::Input("URI 是空的".into()));
        }

        // 必须先推导出公钥，再调 `insert` 持久化。
        // 不能用 `sr25519_generate_new` —— 它走的是 `insert_ephemeral_from_seed`，
        // 只写内存不落盘，进程退出后 keystore 目录仍然是空的。
        let pair = sr25519::Pair::from_string(&suri, None)
            .map_err(|e| Error::Input(format!("无法解析 URI：{e:?}")))?;
        let public = pair.public();

        // `open` 会在目录不存在时创建它。
        let keystore = LocalKeystore::open(&self.keystore_path, None)
            .map_err(|e| Error::Input(format!("打不开 keystore：{e:?}")))?;

        keystore
            .insert(AURA, &suri, &public.0)
            .map_err(|_| Error::Input("写入 keystore 失败（URI 无效或权限不足）".into()))?;

        // 回读确认真的落盘了，而不是只在内存里。
        let stored = keystore
            .keys(AURA)
            .map_err(|e| Error::Input(format!("回读 keystore 失败：{e:?}")))?;
        if !stored.iter().any(|k| k.as_slice() == public.0.as_slice()) {
            return Err(Error::Input(
                "写入后回读不到该公钥：keystore 没有真正持久化".into(),
            ));
        }

        println!("已写入 keystore：{}", self.keystore_path.display());
        println!("  公钥 (hex)  0x{}", hex::encode(public.0));
        println!("  公钥 (ss58) {}", public.to_ss58check());
        println!();
        println!("确认这个公钥和 runtime 里的 BASALT_AURA_AUTHORITY 完全一致，否则节点不会出块。");
        Ok(())
    }
}
