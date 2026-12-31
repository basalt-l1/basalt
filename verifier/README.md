# Basalt tweet verifier

Automatic verification service behind the wallet's **Promoted claim** (1 – 5 BSLT).

The chain cannot read X/Twitter, so `pallet-freeclaim` lets the configured
`PromotionAuthority` account mint a single-use, expiring credit for an address
(`grant_promotion(who)`). This service is that authority's brain: it checks the
tweet and grants the credit on-chain, with no manual review.

## Flow

```
wallet: POST https://basaltpq.com/api/verify { tweetUrl, address }
  -> parse tweet URL (x.com / twitter.com / mobile.*; /<user>/status/<id>)
  -> decode & checksum SS58 address (prefix 1338)
  -> fetch the tweet (fxtwitter, fallback vxtwitter)
  -> checks:
       author == URL user, not a retweet
       text contains exactly one valid Basalt address == submitted address
       text contains basaltpq.com
       tweet age <= 7 days
       tweet id not used before (forever)
       X handle has not applied for another address in the last 24 h
       address has not been granted in the last 7 days
       no live credit already on-chain (returns already-granted if so)
  -> sign FreeClaim.grant_promotion(who) with PromotionAuthority (ML-DSA-87, wallet wasm)
  -> submit author_submitExtrinsic, wait until PromotionCredit(who) is set
  -> persist the record, return { ok, block, expiresAt, txHash }
```

Public endpoints (behind the Cloudflare tunnel, path `/api/*`):

| Method | Path | Purpose |
|---|---|---|
| GET | `/api/health` | service status, authority address, block height, hot-wallet balance, counters |
| GET | `/api/status?address=<ss58>` | whether an address has a live/recorded credit |
| POST | `/api/verify` | `{ "tweetUrl": "...", "address": "<ss58>" }` |
| POST | `/api/claim-credit` | `{ "address": "<ss58>", "deviceId": "<uuid>" }` — free-claim anti-Sybil credential (runtime ≥ 155) |

Every response carries `Access-Control-Allow-Origin: *` so the single-HTML
wallet (`file://`) and the browser extension popup can call it too.

## Files

| File | Role |
|---|---|
| `basalt.mjs` | wasm loading, key derivation, SS58, tx framing/signing, RPC helpers, `grant_promotion` / `grant_claim_credit` |
| `verifier.mjs` | HTTP service, tweet fetch/checks, anti-replay state, rate limiting |
| `basalt_wallet_wasm.wasm` | same wasm as the wallet (built from `wallet/wasm-src`) |
| `tools/fund.mjs` | top up the hot wallet from the team reserve (run by hand) |
| `tools/grant-test.mjs` | manual grant / read for troubleshooting |
| `test-verifier.mjs` | self-test: URL parsing, content rules, live tweet fetch, HTTP errors |

## Run

```bash
node verifier.mjs          # listens on 127.0.0.1:8090
```

Environment variables: `PORT`, `RPC_URL` (default `http://127.0.0.1:9944`),
`MNEMONIC_FILE` (default `./promotion.mnemonic`), `STATE_FILE`, `LOG_FILE`,
`DRY_RUN=1` (check only, never submit), `TWEET_MAX_AGE_DAYS`,
`HANDLE_WINDOW_HOURS`, `ADDRESS_WINDOW_HOURS`.

On the production host it runs under `watchdog.sh` next to the node, the static
file server and cloudflared; the Cloudflare tunnel routes `basaltpq.com/api/*`
to `127.0.0.1:8090`.

## Free-claim anti-Sybil credential (`/api/claim-credit`)

`claim_to` / `claim_promoted_to` are unsigned calls, so deriving unlimited HD
addresses from one recovery phrase could claim repeatedly. The chain cannot
recognize a shared mnemonic, so anti-Sybil is two-layered:

1. **Wallet**: free claiming and tweet promotion are enabled only on derivation
   index 0 (main account); derived accounts #1+ are blocked in the UI and in
   `doClaim()` / verification handlers.
2. **Chain + verifier** (runtime `spec_version >= 155`): `FreeClaim` requires a
   single-use, expiring `ClaimCredit` (or `PromotionCredit`) before any claim;
   `settle()` consumes it. The wallet obtains one via `/api/claim-credit`, which
   binds **one deviceId ↔ one address** permanently in `state.json` and asks
   `PromotionAuthority` to sign `FreeClaim.grant_claim_credit(who)` (call 5).
   `deviceId` lives in the wallet's `localStorage` (`basalt.device.v1`).

Errors: `INVALID_DEVICE`, `INVALID_ADDRESS`, `DEVICE_BOUND` (409),
`ADDRESS_BOUND` (409), `HOT_WALLET_EMPTY` (503), `GRANT_FAILED` (502).
`/api/health` reports `stats.credentials` and `stats.devices`.

## Security notes

- `promotion.mnemonic` is a **hot key** that can call `grant_promotion` and
  `grant_claim_credit`; it is not the team reserve key. Keep it `chmod 600`,
  never commit it.
- Keep the hot wallet funded with a small amount of BSLT (fees are tiny); the
  service refuses to grant below 0.001 BSLT and the health endpoint reports the
  balance.
- Grants are rate-limited by the rules above, by per-IP request limits, and by
  the chain's own `MaxClaimsPerBlock`.
