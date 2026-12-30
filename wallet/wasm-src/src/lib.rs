//! Basalt 钱包的密码学内核（WebAssembly）
//!
//! 这个模块**只做三件事**：生成助记词、从助记词派生密钥并算出链上地址、签名。
//! 它不碰网络、不碰存储、不知道 RPC 长什么样 —— 那些在 JS 层。
//!
//! ## 为什么不用 wasm-bindgen
//!
//! 用裸 C ABI（`alloc` / `dealloc` / 返回长度 + 固定结果缓冲）就够用了，
//! 省掉 `wasm-bindgen-cli` 这一整条工具链依赖。JS 侧用
//! `new Uint8Array(wasm.memory.buffer)` 直接读写线性内存。
//!
//! ## 地址是怎么算出来的
//!
//! 链上的 `AccountId32` **不是**公钥的 blake2，而是：
//!
//! ```text
//! address = poseidon2_hash(ml_dsa_87_public_key_bytes)   // 2592 字节 -> 32 字节
//! ```
//!
//! 所以钱包必须能算 Poseidon2，纯 JS 重写有参数对不齐的风险，这里直接复用
//! 链上同一个 `qp-poseidon-core`。
//!
//! ## 签名上下文不能改
//!
//! runtime 用 `b"QUANTUS_EXTRINSIC"` 作为 FIPS 204 的 context 去验签，
//! 钱包必须用同一个字符串，否则签名上链必然失败。这个名字带 QUANTUS 是历史
//! 遗留（链 fork 自 Quantus），要改必须同时改 runtime 的验签路径。
//!
//! ## 派生路径
//!
//! `m/44'/189189'/{index}'/0'/0'`，与 node 的 `key quantus` 子命令完全一致，
//! 所以同一句助记词在命令行和钱包里算出的地址是同一个。

use qp_poseidon_core::hash_bytes;
use qp_rusty_crystals_dilithium::ml_dsa_87;
use qp_rusty_crystals_hdwallet::{derive_key_from_mnemonic, generate_mnemonic, SensitiveBytes32};

/// runtime 验签时使用的 FIPS 204 context。**不要改**。
const SIGNING_CONTEXT: &[u8] = b"QUANTUS_EXTRINSIC";

/// HD 派生时用的币种号，与 `qp_rusty_crystals_hdwallet::QUANTUS_DILITHIUM_CHAIN_ID` 一致。
const CHAIN_ID: &str = "189189'";

/// 结果缓冲。签名最大 4627 字节，派生结果 32 + 2592 = 2624 字节，16384 绰绰有余。
const RESULT_CAP: usize = 16_384;

static mut RESULT: [u8; RESULT_CAP] = [0u8; RESULT_CAP];

fn write_result(bytes: &[u8]) -> usize {
	let n = bytes.len().min(RESULT_CAP);
	// SAFETY: 单线程 wasm 实例，写的是本模块私有的静态缓冲，n 已被 clamp 到容量内。
	unsafe {
		let dst = core::ptr::addr_of_mut!(RESULT) as *mut u8;
		core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, n);
	}
	n
}

fn path_for(index: u32) -> String {
	format!("m/44'/{CHAIN_ID}/{index}'/0'/0'")
}

/// # Safety
/// `ptr` 必须指向至少 `len` 个可读字节，或 `len == 0`。
unsafe fn str_from<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
	if ptr.is_null() {
		return None;
	}
	let bytes = core::slice::from_raw_parts(ptr, len);
	core::str::from_utf8(bytes).ok()
}

// ---------------------------------------------------------------------------
// 内存管理：JS 侧 alloc -> 写入 -> 调用 -> dealloc
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
	let mut v: Vec<u8> = Vec::with_capacity(len.max(1));
	let p = v.as_mut_ptr();
	core::mem::forget(v);
	p
}

/// # Safety
/// `ptr` 必须是本模块 `alloc` 返回的指针，且 `len` 与分配时一致。
#[no_mangle]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
	if ptr.is_null() {
		return;
	}
	drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

/// 结果缓冲的起始地址。每次调用下面的函数后，从这里读返回值那么多字节。
#[no_mangle]
pub extern "C" fn result_ptr() -> *const u8 {
	core::ptr::addr_of!(RESULT) as *const u8
}

// ---------------------------------------------------------------------------
// 常量（JS 侧据此切分结果缓冲）
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn abi_version() -> u32 {
	1
}

#[no_mangle]
pub extern "C" fn address_len() -> usize {
	32
}

#[no_mangle]
pub extern "C" fn public_key_len() -> usize {
	ml_dsa_87::PUBLICKEYBYTES
}

#[no_mangle]
pub extern "C" fn signature_len() -> usize {
	ml_dsa_87::SIGNBYTES
}

// ---------------------------------------------------------------------------
// 功能
// ---------------------------------------------------------------------------

/// 从 32 字节外部熵生成 24 词 BIP39 助记词。返回 UTF-8 字节数，失败返回 0。
///
/// 熵由 JS 侧用 `crypto.getRandomValues` 提供 —— 浏览器和 Node 都有 CSPRNG，
/// 没必要把 `getrandom` 打进 wasm（那会连带把 wasm-bindgen 拖进来，模块就不再是
/// 零 import 的纯 wasm 了）。
///
/// # Safety
/// `ptr` 必须指向 32 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn mnemonic_from_entropy(ptr: *const u8) -> usize {
	if ptr.is_null() {
		return 0;
	}
	let mut entropy = [0u8; 32];
	core::ptr::copy_nonoverlapping(ptr, entropy.as_mut_ptr(), 32);
	let sensitive = SensitiveBytes32::from(&mut entropy);
	match generate_mnemonic(sensitive) {
		Ok(words) => write_result(words.as_bytes()),
		Err(_) => 0,
	}
}

/// 校验助记词是否合法（BIP39 校验和 + 词表）。返回 1 合法 / 0 非法。
///
/// # Safety
/// 见 [`str_from`]。
#[no_mangle]
pub unsafe extern "C" fn mnemonic_validate(ptr: *const u8, len: usize) -> u32 {
	let phrase = match str_from(ptr, len) {
		Some(s) => s.trim(),
		None => return 0,
	};
	if phrase.is_empty() {
		return 0;
	}
	// 派生成功即说明助记词可用；错误路径不泄漏任何东西。
	match derive_key_from_mnemonic(phrase, None, &path_for(0)) {
		Ok(_) => 1,
		Err(_) => 0,
	}
}

/// 从助记词派生地址与公钥。
///
/// 结果缓冲布局：`[32 字节地址][2592 字节公钥]`，返回总长度（2624）。
/// 失败返回 0。
///
/// # Safety
/// 见 [`str_from`]。
#[no_mangle]
pub unsafe extern "C" fn mnemonic_derive(ptr: *const u8, len: usize, index: u32) -> usize {
	let phrase = match str_from(ptr, len) {
		Some(s) => s.trim(),
		None => return 0,
	};
	if phrase.is_empty() {
		return 0;
	}
	let keypair = match derive_key_from_mnemonic(phrase, None, &path_for(index)) {
		Ok(k) => k,
		Err(_) => return 0,
	};

	let public = keypair.public().to_bytes();
	let address = hash_bytes(&public);

	let mut out = Vec::with_capacity(32 + public.len());
	out.extend_from_slice(&address);
	out.extend_from_slice(&public);
	write_result(&out)
}

/// 从公钥算地址。结果缓冲写 32 字节，返回 32；长度不对返回 0。
///
/// # Safety
/// `ptr` 必须指向至少 `len` 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn address_from_public(ptr: *const u8, len: usize) -> usize {
	if ptr.is_null() || len != ml_dsa_87::PUBLICKEYBYTES {
		return 0;
	}
	let public = core::slice::from_raw_parts(ptr, len);
	write_result(&hash_bytes(public))
}

/// 用助记词派生的密钥签名任意消息（context = `QUANTUS_EXTRINSIC`）。
///
/// 结果缓冲写 4627 字节签名，返回 4627；失败返回 0。
///
/// # Safety
/// 两个指针都必须指向各自长度内可读的内存。
#[no_mangle]
pub unsafe extern "C" fn sign_message(
	mnem_ptr: *const u8,
	mnem_len: usize,
	index: u32,
	msg_ptr: *const u8,
	msg_len: usize,
) -> usize {
	let phrase = match str_from(mnem_ptr, mnem_len) {
		Some(s) => s.trim(),
		None => return 0,
	};
	if phrase.is_empty() || (msg_ptr.is_null() && msg_len > 0) {
		return 0;
	}
	let message = if msg_len == 0 {
		&[][..]
	} else {
		core::slice::from_raw_parts(msg_ptr, msg_len)
	};

	// 助记词只在这一次调用内以明文存在，派生完立刻丢。
	let keypair = match derive_key_from_mnemonic(phrase, None, &path_for(index)) {
		Ok(k) => k,
		Err(_) => return 0,
	};

	let signature = match keypair.secret().sign(message, Some(SIGNING_CONTEXT), None) {
		Ok(s) => s,
		Err(_) => return 0,
	};

	let bytes: &[u8] = signature.as_ref();
	write_result(bytes)
}

/// 计算领取用的工作量证明哈希：
/// `blake2b_256("basalt-claim/v1" ‖ 地址32字节 ‖ nonce 小端8字节)`
///
/// 结果缓冲写 32 字节，返回 32；参数不对返回 0。
/// 这个必须和 `pallet-freeclaim::proof_hash` 逐字节一致，否则算出来的证明链上不认。
///
/// # Safety
/// `addr_ptr` 必须指向 32 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn claim_hash(addr_ptr: *const u8, nonce: u64) -> usize {
	use blake2::{digest::consts::U32, Blake2b, Digest};
	if addr_ptr.is_null() {
		return 0;
	}
	let address = core::slice::from_raw_parts(addr_ptr, 32);
	let mut hasher = Blake2b::<U32>::new();
	hasher.update(b"basalt-claim/v1");
	hasher.update(address);
	hasher.update(nonce.to_le_bytes());
	let out = hasher.finalize();
	write_result(&out)
}

/// 把 32 字节地址编码成 SS58 字符串。
///
/// SS58 只是显示层：base58(prefix ‖ address ‖ checksum) 加 Blake2b-512 校验。
/// 放在 Rust 里做是为了和 node 的 `to_ss58check_with_version` 逐字节一致。
///
/// 结果缓冲写 UTF-8 字符串，返回字节数；失败返回 0。
///
/// # Safety
/// `ptr` 必须指向 32 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn ss58_encode(ptr: *const u8, prefix: u16) -> usize {
	if ptr.is_null() {
		return 0;
	}
	let address = core::slice::from_raw_parts(ptr, 32);
	match ss58::encode(address, prefix) {
		Some(s) => write_result(s.as_bytes()),
		None => 0,
	}
}

// ---------------------------------------------------------------------------
// 存储键拼装
// ---------------------------------------------------------------------------
//
// Substrate 的 `StorageMap<_, Blake2_128Concat, K, _>` 键布局是：
//     twox128(pallet) ++ twox128(item) ++ blake2_128(key) ++ key
// 前 32 字节只跟两个名字有关，永远不变，由 `pqif/prefixes.py` 生成后写死在 JS 侧。
// 这里只负责后两段：blake2_128 和原样拼接。

/// blake2b-128。Substrate 的 `Blake2_128Concat` 用的就是它（16 字节输出）。
fn blake2_128(data: &[u8]) -> [u8; 16] {
	use blake2::{digest::consts::U16, Blake2b, Digest};
	let mut hasher = Blake2b::<U16>::new();
	hasher.update(data);
	let out = hasher.finalize();
	let mut buf = [0u8; 16];
	buf.copy_from_slice(&out);
	buf
}

fn build_map_key(prefix: &[u8], key: &[u8]) -> Vec<u8> {
	let mut out = Vec::with_capacity(prefix.len() + 16 + key.len());
	out.extend_from_slice(prefix);
	out.extend_from_slice(&blake2_128(key));
	out.extend_from_slice(key);
	out
}

/// 通用形式：prefix 和 key 长度都可变。
///
/// 用途举例（资产管理）：
///   `Assets.Metadata[id]`  = map_key_raw(PREFIX.metadata, 32, id_le4, 4)
///   `Assets.Account[(id, who)]` = map_key_raw(上面那 52 字节, 52, who32, 32)
///
/// # Safety
/// `prefix_ptr` 指向 `prefix_len` 字节，`key_ptr` 指向 `key_len` 字节。
#[no_mangle]
pub unsafe extern "C" fn map_key_raw(
	prefix_ptr: *const u8,
	prefix_len: usize,
	key_ptr: *const u8,
	key_len: usize,
) -> usize {
	if prefix_ptr.is_null() || key_ptr.is_null() {
		return 0;
	}
	let prefix = core::slice::from_raw_parts(prefix_ptr, prefix_len);
	let key = core::slice::from_raw_parts(key_ptr, key_len);
	write_result(&build_map_key(prefix, key))
}

/// 32 字节 key 的常用形式（账户地址），返回 80 字节。
///
/// # Safety
/// 两个指针都必须指向 32 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn map_key(prefix_ptr: *const u8, key_ptr: *const u8) -> usize {
	if prefix_ptr.is_null() || key_ptr.is_null() {
		return 0;
	}
	write_result(&build_map_key(
		core::slice::from_raw_parts(prefix_ptr, 32),
		core::slice::from_raw_parts(key_ptr, 32),
	))
}

// ---------------------------------------------------------------------------
// 无签名领取交易
// ---------------------------------------------------------------------------

/// 给裸交易（不含长度前缀的部分）加 SCALE 的 `Compact<u32>` 长度前缀。
///
/// `author_submitExtrinsic` 内部是 `Decode::decode`，对这个类型会先读长度前缀，
/// 漏了它节点会把版本字节当成 compact 长度去解，直接报错。
fn with_compact_len(inner: &[u8]) -> Vec<u8> {
	let n = inner.len();
	let mut out = Vec::with_capacity(n + 4);
	if n < 64 {
		out.push((n as u8) << 2);
	} else if n < 16_384 {
		out.extend_from_slice(&(((n as u16) << 2) | 1).to_le_bytes());
	} else {
		out.extend_from_slice(&(((n as u32) << 2) | 2).to_le_bytes());
	}
	out.extend_from_slice(inner);
	out
}

/// 构造「无签名领取」交易，返回**可直接提交的完整字节**（含长度前缀）。
///
/// 布局（用重建前的二进制逐字节对拍过）：
///     compact(35) ‖ 0x04 ‖ 29 ‖ call_index ‖ who32
///   `0x04` = BARE 裸交易（extrinsic format v4，无签名）；
///   `29`   = FreeClaim 的 pallet index；
///   `call_index` = 3 `claim_to` / 4 `claim_promoted_to`，两者都是 `ensure_none`。
///
/// 领取故意不签名：链上按地址发钱，不需要 nonce、不扣手续费，
/// 一分钱都没有的新账户也能领第一笔。
///
/// # Safety
/// `addr_ptr` 必须指向 32 个可读字节。
#[no_mangle]
pub unsafe extern "C" fn build_unsigned_claim(addr_ptr: *const u8, promoted: u32) -> usize {
	if addr_ptr.is_null() {
		return 0;
	}
	let who = core::slice::from_raw_parts(addr_ptr, 32);
	let mut inner = Vec::with_capacity(35);
	inner.push(0x04u8);
	inner.push(29u8);
	inner.push(if promoted != 0 { 4 } else { 3 });
	inner.extend_from_slice(who);
	write_result(&with_compact_len(&inner))
}

/// 最小 SS58 实现，只支持 0..=16383 的前缀区间。
mod ss58 {
	const PREFIX: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

	fn base58(input: &[u8]) -> String {
		let mut digits: Vec<u8> = Vec::new();
		for &byte in input {
			let mut carry = byte as u32;
			for d in digits.iter_mut() {
				let v = (*d as u32) * 256 + carry;
				*d = (v % 58) as u8;
				carry = v / 58;
			}
			while carry > 0 {
				digits.push((carry % 58) as u8);
				carry /= 58;
			}
		}
		// 前导零字节映射为字符 '1'
		let leading = input.iter().take_while(|b| **b == 0).count();
		let mut out = String::with_capacity(leading + digits.len());
		for _ in 0..leading {
			out.push('1');
		}
		for d in digits.iter().rev() {
			out.push(PREFIX[*d as usize] as char);
		}
		out
	}

	pub fn encode(address: &[u8], prefix: u16) -> Option<String> {
		if address.len() != 32 {
			return None;
		}
		let mut body: Vec<u8> = Vec::with_capacity(34);
		if prefix < 64 {
			body.push(prefix as u8);
		} else {
			// 两位前缀编码，见 SS58 规范
			let first = ((prefix & 0b0000_0000_1111_1100) >> 2) as u8 | 0b0100_0000;
			let second = ((prefix >> 8) as u8) | ((prefix & 0b11) as u8) << 6;
			body.push(first);
			body.push(second);
		}
		body.extend_from_slice(address);

		let checksum = ss58_checksum(&body);
		body.extend_from_slice(&checksum);
		Some(base58(&body))
	}

	fn ss58_checksum(body: &[u8]) -> [u8; 2] {
		use blake2::{Blake2b512, Digest};
		let mut hasher = Blake2b512::new();
		hasher.update(b"SS58PRE");
		hasher.update(body);
		let hash = hasher.finalize();
		[hash[0], hash[1]]
	}

}
