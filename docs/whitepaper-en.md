# Basalt Whitepaper

**A post-quantum Layer 1 · Lattice signatures from genesis**

Version v1.0 · 2026-12-30 (Mainnet live: public RPC, P2P domain and block explorer)

---

## Abstract

Basalt is a quantum-resistant Layer 1 blockchain. Almost every public chain today uses elliptic-curve signatures (secp256k1, ed25519); a sufficiently large quantum computer can recover the private key from a public key with Shor's algorithm. More realistically, the threat is "store now, break later": an attacker can archive every public key on chain today and reverse them one by one once the machine arrives. From the genesis block, Basalt replaces account signatures with **ML-DSA-87 (Dilithium5)** — the NIST 2024 post-quantum standard, whose security reduces to lattice problems (Module-LWE / Module-SIS), with no known quantum polynomial-time attack.

**Why Basalt — three designs that hold at the same time**

1. **Post-quantum from genesis, no legacy debt.** Not "migrate later": from block 0 account signatures are ML-DSA-87; there is not a single elliptic-curve signature on chain, so there is no "store now, break later" ledger.
2. **An account system designed for AI agents.** The master key stays cold; the agent gets a restricted session key with an expiry block, per-transaction limit, rolling-window limit and destination whitelist (up to 32 addresses). `revoke_session` invalidates it immediately without the agent's cooperation; worst-case compromise = the session key's own gas + transfers within quota. This is not an external contract; it is a native runtime pallet.
3. **An integrated feature layer, not stitched together from contracts.** Post-quantum accounts + referendum governance (no sudo) + permissionless asset issuance + privacy pool (Wormhole/ZK) + high-security accounts are all built into the same runtime, upgradable through governance, with no hard forks.

**Key parameters**

- **Supply**: 16,800,000 BSLT, created once at genesis, fixed, no inflation
- **Consensus**: Aura 12-second blocks + GRANDPA 2/3-threshold instant finality
- **Distribution**: 75% claim pool (held by a keyless on-chain account, claimable by anyone under the rules), 12.5% team reserve, 12.5% ecosystem reserve. No premine, no private sale; the team allocation is on chain and publicly observable from genesis
- **Governance**: Technical collective referenda; no sudo; Root only comes from a passed referendum. Validator changes and runtime upgrades both go through referenda
- **Wallet**: a single HTML file; keys generated locally, signing works offline, zero install
- **Upgrades**: Rust + WASM runtime, hash-then-apply channel through on-chain governance, no hard forks
- **Mainnet**: live since December 2026, public RPC `https://rpc.basaltpq.com`, P2P `p2p.basaltpq.com`, block explorer `https://basaltpq.com/explorer.html`

---

## 1. Background: why now

### 1.1 The quantum threat comes in two steps

1. **Step one is already possible**: copy every public key on chain and store it. Every spend exposes a public key (addresses derive from public keys), so the archive grows from day one.
2. **Step two waits for the machine**: recover private keys with Shor's algorithm and drain the balances.

"Migrate when quantum computers arrive" does not work: migration requires replacing every address, wallet and contract, while historical signatures remain retroactively breakable. **Only a chain that is quantum-resistant from genesis has no legacy debt.**

### 1.2 The boundary of quantum resistance

To be clear: quantum resistance addresses the **signature** layer. It does **not** prevent 51% attacks, private-key theft, pasting your mnemonic into a group chat, or a compromised device.

### 1.3 Positioning: how it differs from two existing categories

| Dimension | Traditional ECC chains | PoW-based quantum-resistant chains | Basalt |
|---|---|---|---|
| Account signature | secp256k1 / ed25519, broken by quantum | Quantum-resistant (lattice / hash) | ML-DSA-87 (FIPS 204), since genesis |
| Historical signatures | Large public-key archive already exists; migration cannot undo it | Depends on launch date | No elliptic-curve signatures since genesis |
| Block time / finality | Depends on consensus | Slow blocks, many confirmations (minutes to hours) | 12-second blocks, GRANDPA instant finality |
| Governance | Often an admin key / multisig | Miners or core team | Technical-collective referenda, no sudo |
| Upgrades | Hard fork or emergency multisig | Hard fork | On-chain referendum + hash-then-apply, no hard fork |
| Validator expansion | Depends on design | Mining threshold | Referendum to add, effective next session |
| Feature layer | Relies on smart contracts; contract bugs are the main source of loss | Usually payments only | Assets / governance / agent accounts / privacy pool built in |
| Wallet | Extension or hardware wallet | Usually CLI | Single HTML file, offline signing |

The point of this table is the **combination**: each individual item has been done well by some chain, but "post-quantum from genesis + instant finality + sudo-free governance + agent-native accounts" holding at the same time is rare.

---

## 2. Cryptography

### 2.1 Account signatures: ML-DSA-87

- Algorithm: ML-DSA-87 (Dilithium5), NIST FIPS 204
- Hardness: lattice problems (Module-LWE / Module-SIS)
- Public key: 2,592 bytes; signature: ~4.6 KB; a typical transaction: ~7.3 KB
- Security level: NIST Category 5 (on par with AES-256)

The cost is size: signatures grow from 64 bytes to ~4.6 KB. Basalt accepts this cost because block capacity can be addressed with block frequency and block size, while the signature algorithm is the foundation of account security.

### 2.2 Wallet

`basalt-wallet` is a ~390 KB single HTML file:

- The full signing implementation is embedded; no install, no network permission required
- Mnemonics stay on the local device and can be encrypted with a local password; nothing is sent to any server
- **Address generation and signing work offline**; only broadcasting needs connectivity
- SS58 address prefix 1338

### 2.3 Disclosure: consensus-layer signatures

Block production (Aura) and finality (GRANDPA) currently use sr25519 / ed25519 for consensus keys, while **transaction and account signatures are ML-DSA-87**. Quantum resistance therefore covers user assets and transaction authorization today; replacing consensus-layer signatures is a later roadmap phase. This is a disclosed boundary, not an omission.

---

## 3. Consensus and block production

### 3.1 Aura + GRANDPA

- **Block production**: Aura, 12-second slots, validators rotate by slot; each block is authored by the validator on duty
- **Finality**: GRANDPA, more than 2/3 of validators signing makes a block irreversible
- **Session**: 600 blocks (~2 hours); the validator set changes at session boundaries
- **Validator cap**: 32 (`MaxAuthorities` in `pallet_aura` / `pallet_grandpa`)
- **No staking, no inflation**: security is not maintained by staking or issuance

### 3.2 Validator set and governance

The validator set is managed by `pallet-validator-set` rather than hard-coded in genesis:

1. A new validator registers Aura (sr25519) and GRANDPA (ed25519) session keys on its node (`session.set_keys`)
2. A technical-collective referendum passes, dispatching `ValidatorSet.set_validators([...])` as Root
3. The change takes effect at the next session boundary (≤ 2 hours)

The set is validated twice: accounts without registered session keys are rejected up front, and re-checked before activation — a bad proposal drops the queue and keeps the current set, so **it cannot halt the chain**.

### 3.3 Fault tolerance

GRANDPA's threshold is `threshold = n - (n-1)/3`:

| Validators | Signatures needed | Faults tolerated |
|---|---|---|
| 1 | 1 | 0 |
| 3 | 3 | 0 (blocks continue, finality stalls) |
| 4 | 3 | 1 |
| 5 | 4 | 1 |
| 7 | 5 | 2 |

The minimum configuration that tolerates one validator going offline is **4 validators**. Mainnet starts with fewer than 4 (currently 1); this is a publicly known limitation, and scaling up requires only referenda, not a hard fork.

### 3.4 Boundaries and mitigations

Three boundaries are disclosed proactively, each with a clear mitigation path:

| Boundary | Current state | Mitigation / roadmap |
|---|---|---|
| No slashing | `EquivocationReportSystem` is a no-op; double-signing is not slashed | Validator behaviour is constrained by referenda (can be removed at any time); slashing is an evaluation item after launch |
| No automatic disabling | An offline validator is not removed automatically | Monitoring + referenda adjustments; from 4 validators, 1 offline is tolerated |
| Single-validator phase | Mainnet currently has 1 block-producing validator (plus 1 full node syncing); if the block-producing machine fails, the chain halts | Referendum-based expansion to 4+ is planned; no hard fork needed |

These boundaries are written here because they are verifiable facts, not details to be ignored.

---

## 4. Token economics

### 4.1 Supply and distribution

| Allocation | Amount | Share |
|---|---|---|
| Claim pool | 12,600,000 BSLT | 75% |
| Team reserve | 2,100,000 BSLT | 12.5% |
| Ecosystem reserve | 2,100,000 BSLT | 12.5% |
| **Total** | **16,800,000 BSLT** | **100%** |

- All supply exists at genesis; no further issuance (the runtime keeps a 21,000,000 `MAX_SUPPLY` ceiling, but there is no issuance path)
- No premine, no private sale
- The team reserve address actually holds 2,099,995 BSLT: 5 BSLT is pre-seeded to the five genesis technical-collective members (1 BSLT each, for proposal fees)
- The team allocation is neither locked nor vesting — it is on chain from genesis and observable by anyone

### 4.2 Claim pool rules

- The claim pool is held by a **keyless on-chain account**: nobody can transfer it out; only the claim logic pays out, by rule
- Base claim: once per 24 hours per address, 0.01–0.05 BSLT
- Promoted claim: post about Basalt on X, link verified, 1–5 BSLT
- Lifetime cap per address: 5,000 BSLT
- At most 2 claims per block chain-wide, to stop scripts draining the pool

### 4.3 Block rewards and fees

- Block rewards are paid from the ecosystem reserve as `balance ÷ 11,376,625` per block, halving roughly every 3 years, decaying but never reaching zero
- Transaction fees offset the block reward first; any excess returns to the claim pool
- Fees are scaled to 1/10 of the base (`FEE_SCALE_NUM / FEE_SCALE_DEN = 1 / 10`)

---

## 5. Features

Basalt does not deploy general-purpose smart contracts: asset issuance, governance, agent accounts, the privacy pool and high-security accounts are native runtime pallets. Behaviour is deterministic and the attack surface is small; the cost is that new features require governance upgrades — a trade-off that pays off for an asset-oriented chain.

### 5.1 Quantum-resistant wallet

See 2.2.

### 5.2 Asset issuance

`pallet-assets`: any account that can pay the 10 BSLT deposit can issue its own token, permissionlessly. The deposit is high enough to keep spam tokens from flooding indexers and low enough for small teams.

### 5.3 Governance

- **Technical collective**: 5 genesis seats (public addresses, verifiable on chain)
- **Referenda**: proposals submitted by collective members, decided by track
- **No sudo**: Root only comes from a passed collective referendum
- Supports adding/replacing members, changing validators, and runtime upgrades (`set_code`)

### 5.4 AI-agent session-key accounts

This is Basalt's core differentiator versus general-purpose L1s: restricted proxy accounts for AI agents, with rules written on chain rather than in a contract.

```
master key (ML-DSA-87, cold storage)
  └─ create_session → session key (separate account, signs and pays gas itself)
       ├─ expiry block (min 1 hour, max 30 days)
       ├─ per-transaction limit
       ├─ rolling window limit
       └─ destination whitelist (up to 32 addresses)
  └─ revoke_session → invalid immediately, no agent cooperation needed
```

- Up to 5 concurrent sessions per owner
- A session key can only call `execute`, which validates each inner `transfer_keep_alive` against limits and whitelist
- Failures roll back atomically, including quota; worst-case compromise = the session key's own gas + transfers within quota
- Composes with high-security accounts

### 5.5 High-security accounts and reversible transfers

High-security accounts schedule transfers with a 1-day delay, with a guardian able to intercept within the window — designed so a stolen key does not mean total loss. Complementary to agent session keys: one relies on delay, the other on quotas.

### 5.6 Privacy pool (Wormhole) and ZK

A zero-knowledge privacy pool (`pallet-wormhole` + `pallet-zk-tree`) supporting deposits, private transfers and withdrawals. ZK policy-compliance proofs are planned for phase two.

### 5.7 Others

Multisig, vesting, utility batching, scheduler, preimage, treasury.

---

## 6. Security model

This table is a proactive disclosure, not a list of weaknesses: ✅ is a moat (post-quantum signatures from genesis, no elliptic-curve history), ⚠️ is an engineering boundary with a clear mitigation path, ❌ is a common problem every self-custody chain faces.

| Threat | Mitigated | Notes |
|---|---|---|
| Quantum key recovery from public keys | ✅ | ML-DSA-87 account signatures from genesis |
| Retroactive breaking of historical signatures | ✅ | Lattice signatures from genesis; no ECC signature history |
| 51% / malicious validators | ⚠️ | GRANDPA needs 2/3, but validator count is low; no slashing |
| Validator machine failure | ⚠️ | Single validator halts the chain; 4+ tolerates 1 |
| Quantum break of consensus signatures | ⚠️ | Consensus keys are still sr25519 / ed25519; later roadmap phase |
| Stolen key / compromised device | ❌ | High-security accounts reduce loss; the chain cannot prevent it |
| Lost mnemonic | ❌ | Non-custodial; unrecoverable |

---

## 7. Network parameters

| Parameter | Value |
|---|---|
| Chain name / Chain ID | Basalt · `basalt` |
| Token symbol | BSLT |
| Decimals | 12 |
| Address prefix | 1338 (custom SS58 prefix) |
| Total supply | 16,800,000 BSLT (fixed) |
| Consensus | Aura (12s) + GRANDPA |
| Account signature | ML-DSA-87 (Dilithium5) |
| Session period | 600 blocks (~2 hours) |
| Existential deposit | 0.001 BSLT |
| Asset creation deposit | 10 BSLT |
| Genesis hash | `0x3b121d1033a1bc80129b1c6c74ed2bd91052ac2e37e0c33aa43e88605d932a4f` (`spec-mainnet-raw.json`, regenerated 2026-12-16) |
| RPC endpoint | `https://rpc.basaltpq.com` (HTTPS; read-only and transaction-broadcast methods open) |
| P2P endpoint | `/dns4/p2p.basaltpq.com/tcp/443/wss/p2p/QmVPBmqVhe2FQUV8teq9ANYy6CVAaEa83zRPGaC6jfvcY3` |
| Website | `https://basaltpq.com` |
| Block explorer | `https://basaltpq.com/explorer.html` |
| Wallet | `https://basaltpq.com/wallet.html` (single HTML file, downloadable for offline use) |
| Node software | `basalt-node` 1.0.5, chain spec `spec-mainnet-raw.json` |

---

## 8. Roadmap

The roadmap lists **verifiable targets per quarter**: every item states what will be built and how completion is measured. A missed target is never deleted from the roadmap — it is marked as delayed with a public reason.

### 8.1 Done (as of 2026-12-30)

| Milestone | Delivered | Acceptance |
|---|---|---|
| Mainnet launch (2026 Q4) | 1 block-producing validator (`ubuntu2204`) + 1 full node (`muse-server`); public RPC `rpc.basaltpq.com`, P2P `p2p.basaltpq.com`, website and explorer `basaltpq.com`; specVersion 154 | Genesis hash `0x3b121d10…` matches the website; external full node synced through the P2P domain |
| Core feature layer (2026 Q4) | ML-DSA-87 wallet (transfer, receive QR, claim, issue/mint/burn assets), sudo-free technical-collective governance, `pallet-validator-set` validator changes by referendum, agent session keys, privacy pool, high-security accounts, upgrade channel | End-to-end tests pass on dev chain; upgrade channel rehearsed with a real 154→155 wasm |
| Automatic verifier (2026 Q4) | Tweet verification service: fetches the tweet, checks address and website, blocks replay, then the `PromotionAuthority` hot wallet calls `grant_promotion` automatically — no manual review | Live at `https://basaltpq.com/api/health`; hot wallet funded with 30 BSLT; one grant confirmed within 90 seconds |

### 8.2 2027 Q1 (Jan–Mar): remove single points, add observability

**Targets**
- Grow validators from 1 to **≥ 4** (1 official + ≥ 3 external), across ≥ 2 cloud providers / ≥ 2 regions
- Public status page: block interval, finality latency, node uptime, claim-pool balance, verifier status
- Explorer indexer deployed publicly: block / transaction / account / asset pages, backfilled to genesis
- Replace estimated weights of `pallet-freeclaim` / `pallet-validator-set` with measured benchmarks; ship 1 runtime upgrade (specVersion 155)
- Tweet verifier handles ≥ 1,000 automated grants; alert when the hot wallet drops below 5 BSLT

**Acceptance**
- With any 1 validator offline, block interval stays 12 s and finality within ≤ 2 rounds (1 drill, logs published)
- 30-day uptime on the status page ≥ 99.5%
- Indexing latency ≤ 6 s (one block)
- Upgrade executed by on-chain referendum; all nodes switch automatically, no hard fork

### 8.3 2027 Q2 (Apr–Jun): post-quantum consensus signatures

**Targets**
- Replace Aura / GRANDPA consensus signatures (sr25519 / ed25519) with ML-DSA-87, extending quantum resistance to the consensus layer

**Acceptance**
- Devnet runs ≥ 14 consecutive days with no fork and no stalled block
- Block time stays 12 s; per-block consensus signature verification ≤ 200 ms
- Mainnet upgrade by referendum (specVersion ≥ 156); legacy-signature compatibility window ≤ 30 days, then the old path is closed

### 8.4 2027 Q2–Q3: mobile wallet and launchpad

**Targets**
- Android wallet (mnemonic import, transfer, receive QR, offline signing), package ≤ 15 MB
- Launchpad opens: asset issuance plus first liquidity pool; zero protocol fee for the first 3 months

**Acceptance**
- ≥ 20 assets on mainnet
- Create-asset-to-first-trade flow ≤ 3 minutes including wallet confirmation

### 8.5 2027 Q3 (Jul–Sep): economic security and privacy compliance

**Targets**
- Slashing goes live for double-signing and missed blocks; new staking module with a minimum validator self-bond of ≥ 10,000 BSLT
- Privacy pool phase two: ZK policy-compliance proofs

**Acceptance**
- Devnet drill covers 3 misbehaviours (double-sign, missed block, offline timeout) and slashes each correctly
- ZK proof verification ≤ 1 second for claims ≤ 1,000 BSLT
- Mainnet rollout on 10% of the pool, observation period ≥ 30 days

### 8.6 2027 Q4 (Oct–Dec): governance cadence and performance

**Targets**
- ≥ 4 on-chain referenda per year; 7-seat technical collective publicly elected
- 6-second block evaluation; EVM-facing bridge (lock/redeem + multisig + 24-hour delay)
- Mainnet v2 roadmap review

**Acceptance**
- Turnout ≥ 30% (by staked weight)
- Devnet stress test ≥ 100 TPS for 1 hour, state growth ≤ 5 GB / month
- Bridge audit report published
- Decision on switching to 6-second blocks made publicly from the previous three quarters of data

> Dates are target windows, not promises; any delay is reflected on the website and in this whitepaper.

---

## 9. Risks and disclaimer

- The project is at an early stage: mainnet is live, but the validator count is low (currently 1) and there is no slashing — known engineering boundaries
- Dev-chain assets have no value; mainnet BSLT is not an investment promise of any kind
- Crypto assets are highly volatile; nothing here is investment advice
- Quantum resistance covers the signature layer only and does not protect against 51% attacks, key leakage or user error
- On-chain code prevails over this document; parameter changes follow on-chain governance
