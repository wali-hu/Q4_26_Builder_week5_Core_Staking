# Core NFT Staking: claim, burn-to-earn and a collection counter

Turbin3 Q4 2026 Builders Cohort, Week 5 (Metaplex Core). An Anchor program that stakes
Metaplex Core NFTs without moving them. Staking freezes the NFT in the owner's wallet with Core
plugins. Rewards can be claimed while the NFT stays staked. A staked NFT can be burned for a
one-time bonus. The collection itself keeps a live `total_staked` counter as an on-chain Attribute.

- Stack: Anchor 1.1.2, `mpl-core` crate 0.12.1, Metaplex Core program `CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d`, SPL Token reward mint.
- Tests: **100 passing** in LiteSVM against the Core binary dumped from devnet. Task 1: 35 spec tests (one per SPEC case) + 27 adversarial + 1 unit test. Task 2 (Oracle): 15 spec tests + 22 adversarial. Full output: [test-output.txt](test-output.txt).
- Spec: [docs/SPEC.md](docs/SPEC.md) (Task 1 rules R1 to R8, Task 2 rules R9 to R11, each with must-succeed and must-fail cases).

![tests passing](screenshots/tests-passing.png)

`cargo test -- --test-threads=1`: unit 1, Task 2 spec 15, Task 2 adversarial 22, Task 1 spec 35, Task 1 adversarial 27 = **100 passed, 0 failed**.

## Architecture

```mermaid
flowchart LR
  Admin -- initialize --> P[core_staking program]
  User -- stake / claim / unstake / burn --> P
  P -- "CPI, signs as update_authority PDA" --> Core[Metaplex Core]
  P -- "mint_to_checked, signs as config PDA" --> Token[SPL Token]
  Core --> C["Collection<br/>UA = update_authority PDA<br/>Attributes: total_staked"]
  Core --> A["Asset (in user's wallet)<br/>Attributes: staked, staked_at, last_claimed<br/>FreezeDelegate (frozen)<br/>BurnDelegate"]
  Token --> M["Reward mint<br/>authority = config PDA"]
  M --> ATA[User reward ATA]
```

| Account | Address / seeds | Role |
|---|---|---|
| Collection | new keypair (Core `CollectionV1`) | groups the NFTs; carries the `total_staked` Attribute |
| `update_authority` | PDA `["update_authority", collection]` | no data; the collection's update authority, signs every Core CPI that needs authority |
| `config` | PDA `["config", collection]` | admin, points_per_day, burn_bonus, freeze_period_days, bumps; mint authority of the reward mint |
| Reward mint | PDA `["rewards", config]`, 6 decimals | the staking reward token; no freeze authority |
| Asset | new keypair (Core `AssetV1`) | the NFT; owner = user, update authority = `Collection(collection)` |
| User reward ATA | ATA(user, reward mint) | created on the first payout (`init_if_needed`, the user pays) |

### Which plugin is owner-managed and who signs

| Plugin | Where | Type | Who adds it | Authority after add | Who changes it |
|---|---|---|---|---|---|
| Attributes `total_staked` | collection | authority-managed | PDA, at initialize | UpdateAuthority (PDA) | only the PDA (a direct update by the admin or a user fails with Core `InvalidAuthority`) |
| Attributes `staked`, `staked_at`, `last_claimed` | asset | authority-managed | PDA (`invoke_signed`) | UpdateAuthority (PDA) | only the PDA, so the owner cannot forge the reward clock |
| FreezeDelegate | asset | owner-managed | **owner signs** in `stake` | UpdateAuthority (PDA) | PDA freezes and thaws; owner removes it in `unstake` |
| BurnDelegate | asset | owner-managed | **owner signs** in `stake` | UpdateAuthority (PDA) | PDA burns with it; owner removes it in `unstake` |

Owner-managed plugins need the owner's signature to be added. The user signs `stake`, so our
program forwards that signature with a plain `invoke` and sets `init_authority = UpdateAuthority`.
From then on our PDA (the collection's update authority) controls them.

## Instructions

| Instruction | Signer | What it does |
|---|---|---|
| `initialize(name, uri, points_per_day, freeze_period_days, burn_bonus)` | admin + collection keypair | Creates the Core collection with the PDA as update authority and `total_staked = "0"`, the config PDA and the reward mint, in one transaction so nobody can front-run the config of someone else's collection. |
| `mint_nft(name, uri)` | admin + asset keypair | Mints a Core asset into the collection for any owner. Admin-only because burning pays a bonus. |
| `stake` | owner | Checks owner, collection and not already staked. Writes `staked=true, staked_at=now, last_claimed=now`, adds BurnDelegate and FreezeDelegate `{frozen: true}` (owner signs, PDA gets authority), `total_staked` +1. |
| `claim_rewards` | owner | Pays full days since `last_claimed`, moves `last_claimed` forward by those days only. The NFT stays staked and frozen; the counter does not change. |
| `unstake` | owner | Needs `freeze_period_days` since `staked_at`. Pays pending days, sets `staked=false`, PDA thaws, then the owner removes FreezeDelegate and BurnDelegate, `total_staked` -1. |
| `burn_staked_nft` | owner | Pays pending days + `burn_bonus`, PDA thaws, PDA burns the NFT as BurnDelegate authority, `total_staked` -1. |

Errors: 6000 InvalidAsset, 6001 InvalidOwner, 6002 InvalidCollection, 6003 AlreadyStaked,
6004 NotStaked, 6005 FreezePeriodNotElapsed, 6006 NothingToClaim, 6007 InvalidAttribute,
6008 Overflow, 6009 Underflow, 6010 BurnDelegateNotHeld, 6011 VaultFundingBelowRent (Task 2).

## Reward math

```
days    = floor((now - last_claimed) / 86_400)
reward  = days * points_per_day
last_claimed = last_claimed + days * 86_400     (not "now": the leftover part of a day is kept)
```

Worked example (the test config: `points_per_day` = 10 tokens = 10,000,000 base units,
`freeze_period_days` = 2, `burn_bonus` = 1,000 tokens):

| Time | Action | days | Paid | `last_claimed` after |
|---|---|---|---|---|
| t0 | stake | | | t0 |
| t0 + 3.5 days | claim_rewards | 3 | 30 tokens | t0 + 3 days |
| t0 + 3.5 days | claim_rewards again | 0 | fails `NothingToClaim` | t0 + 3 days |
| t0 + 4 days | claim_rewards | 1 | 10 tokens (the half day carried over) | t0 + 4 days |

Unstake at t0 + 2 days after no claim pays 20 tokens. Burn at t0 + 1 day pays 10 + 1,000 = 1,010 tokens.
Every multiplication and addition is checked (`Overflow` 6008 instead of wrapping).

## The `total_staked` attribute design

- Stored as a decimal string in an Attributes plugin on the **collection** account, created at `initialize` with value `"0"`.
- The plugin authority is `UpdateAuthority`, and the collection's update authority is our PDA. Nobody holds the PDA's key, so only this program can change the counter.
- `stake` adds 1; `unstake` and `burn_staked_nft` subtract 1 with `checked_sub` (`Underflow` 6009). `claim_rewards` does not touch it.
- Each update reads the current list with `fetch_plugin::<BaseCollectionV1, Attributes>`, changes only `total_staked` and writes it back with `UpdateCollectionPluginV1`. When the string grows a digit (9 to 10) Core reallocates and the user pays the extra rent.
- Invariant (tested with a pseudo-random sequence of 40 actions, 3 seeds): counter == number of staked assets, and the user's reward balance == a model of the expected payouts.

## Burn-to-earn flow

1. The user staked earlier, so the asset has BurnDelegate and FreezeDelegate with authority = PDA.
2. `burn_staked_nft`: owner check, staked check, compute `pending + burn_bonus`.
3. The PDA thaws the asset (Core refuses to burn a frozen asset: FreezeDelegate rejects `burn`).
4. The PDA calls `BurnV1` as authority; BurnDelegate approves it. Core shrinks the asset to a 1-byte account and refunds the rent to the payer (the user). Measured in the test: a 241-byte asset refunds 1,670,400 lamports (240 bytes x 6,960 in LiteSVM's rent); the 1-byte account keeps its own rent plus Core's 1,500,000 lamport create fee.
5. `total_staked` -1, reward tokens minted to the user's ATA.
6. Any later claim, unstake or burn on that address fails `InvalidAsset` (6000): it is no longer an asset, so nothing can be paid twice.

## Why unstake removes the delegates

Core resets every owner-managed plugin's authority to Owner on transfer. If the delegates stayed
on an unstaked NFT and it was sold, the PDA would lose control of them and the new owner could
never stake (this happens with the base reference). Removing them on unstake also means no
program keeps a burn right over an NFT that is not staked.

## Task 2: Oracle plugin, transfers only 09:00 to 17:00 UTC

Kept separate from Task 1 (own module `src/instructions/oracle/`, own tests `tests/oracle.rs` and
`tests/oracle_verify.rs`); `initialize` is unchanged and the Oracle is added to the collection later.

| Piece | Address / detail |
|---|---|
| Oracle account | PDA `["oracle", collection]`, Anchor account `TransferOracle`; bytes 8..13 = `OracleValidation::V1 { create: Pass, transfer, burn: Pass, update: Pass }` |
| Oracle adapter | on the collection, added by the update-authority PDA: `base_address` = oracle PDA, `results_offset = Anchor` (Core skips the 8-byte discriminator), lifecycle check **Transfer only** with **CAN_REJECT** (flag `0x4`), plugin authority UpdateAuthority |
| Crank vault | PDA `["crank_vault", collection]`, a System account funded by the admin at `init_oracle` |

| Instruction | Signer | What it does |
|---|---|---|
| `init_oracle(crank_reward, vault_funding)` | admin | Creates the oracle (state set for the current hour), funds the vault, adds the Oracle adapter to the collection. |
| `crank_oracle` | anyone | `transfer = Pass` inside 09:00 to 17:00 UTC, `Rejected` outside. Pays `crank_reward` from the vault only if the crank **changed** the state, **within 5 minutes after 09:00 or 17:00**, and the vault stays rent-exempt. Never fails just because there is nothing to do. |
| `transfer_nft` | owner | Core `TransferV1` CPI with the oracle PDA as a remaining account; Core reads it and rejects outside hours. |

Why an Oracle can only say Rejected or Pass here: an Oracle can reject but cannot approve, so
`Pass` means "no objection" and the other plugins (for example a staked asset's FreezeDelegate)
still decide. A staked NFT cannot be transferred even inside hours.

Why the reward cannot be farmed: inside a window the state is already correct after the first
crank, so later cranks change nothing and get nothing (tested with 5 crankers: only the first
is paid). A state that is fixed late (outside the window) is still fixed, just unpaid.

Measured: `transfer_nft` 16,225 CU. Direct Core transfer without the oracle account fails with
`MissingExternalPluginAdapterAccount` (34); outside hours Core returns `InvalidAuthority` (9).

Adversarial tests (`tests/oracle_verify.rs`, 22): window edges (08:59:59, 09:00:00, 09:04:59,
09:05:00, 16:59:59, 17:00:00), 5 crankers in one window (only the first paid), 3 paid boundaries
over two days, another collection's oracle or vault (2006), crank without an oracle (3012),
non-owner transfer (Core rejects), admin removing the Oracle directly through Core (9), exact Core
codes (9 outside hours, 34 without the oracle account, 9 from the freeze when staked), the
adapter's registry record (Transfer only, flag 0x4, authority UpdateAuthority), vault funding below
rent (6011), an empty cranker wallet (no payout, crank still succeeds), every Task 1 flow inside
and outside hours. An independent review found no critical or high issues; its low findings were
fixed and tested. No PermanentTransferDelegate exists on the collection or assets, so nothing can
force-approve past the Oracle.

**Known limitation (tested):** the Oracle stores the result of the **last crank**, not the clock.
If nobody cranks at 17:00, transfers keep passing until someone does. The crank reward exists to
make that window short. A stricter design would also re-sync the oracle inside `transfer_nft`
before the CPI (direct Core transfers would still see the stored state).

## Security checks proven by tests

- Owner calling Core directly while staked: thaw, remove or revoke the FreezeDelegate, burn, transfer, edit the staking Attributes: all rejected by Core; the asset stays frozen and counted.
- Owner revoking the BurnDelegate while staked: allowed by Core, so `burn_staked_nft` first checks the BurnDelegate authority and fails with `BurnDelegateNotHeld` (6010), nothing minted; `unstake` still works.
- Owner pre-adding their own FreezeDelegate or BurnDelegate before staking: stake fails with `PluginAlreadyExists`, nothing changes.
- Non-owner, asset of another collection, wrong collection accounts, fake Core program (2012) and another collection's config (2006) on every instruction, reward mint / update-authority PDA of another collection (2006), non-Core account or the collection itself as asset (6000), unknown collection (3012), missing user signature (3010).
- An independent review (fresh reviewer, spec + code only) found no critical or high issues; its low findings were fixed (claim checks `days >= 1` as the spec says, collection Key byte check, early `BurnDelegateNotHeld`, Attributes read errors no longer treated as "absent") and covered by tests.

## Trust assumptions and open risks

- **The admin is trusted with the reward supply.** The admin can mint NFTs to themselves, stake and burn them for `burn_bonus` each, and there is no supply cap and no instruction to change the config or rotate the admin. Fine for a cohort demo; a real deployment would add a minimum stake time before the bonus, a bonus budget, or a multisig admin.
- `initialize` does not validate its parameters (`points_per_day = 0` or a huge `burn_bonus` are accepted).
- Every stake, unstake and burn writes the collection account (the counter), so they are serialized per collection.
- If the cluster clock were ever earlier than `last_claimed`, claim / unstake / burn would fail `InvalidAttribute` until time catches up (no funds at risk).
- Task 2: enforcement is eventual (stale oracle state until the next crank); the vault cannot be refilled or withdrawn and the reward cannot be changed after `init_oracle`.
- Tested only in LiteSVM with the devnet Core binary; not deployed.
- Overflow on huge `points_per_day` / `burn_bonus`, `u16::MAX` freeze period, clock before `last_claimed`, exact freeze boundary.

## How to run the tests

```bash
# 1. Core program binary (read-only dump, already in programs-bin/)
solana program dump CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d programs-bin/mpl_core_devnet.so --url devnet
# 2. build the program (.so) and run all tests
anchor build
cargo test -- --test-threads=1
# only the spec tests, or only the adversarial ones
cargo test --test staking   # Task 1 spec
cargo test --test verify    # Task 1 adversarial
cargo test --test oracle    # Task 2 spec
cargo test --test oracle_verify   # Task 2 adversarial
```

Program ID (local tests only, not deployed): `ASRVfPVVTktfyTgNTpAaVt9FcEHBfcH2e1AFCTUXNBB2`.
