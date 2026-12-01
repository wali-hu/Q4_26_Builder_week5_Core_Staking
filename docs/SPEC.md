# SPEC: Core NFT staking with claim, burn-to-earn and a collection counter

Stack: Anchor 1.1.2, mpl-core crate 0.12.1 (default features), Metaplex Core program
`CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d` (devnet binary, sha256 `7e033fd2...67cf7`),
SPL Token for the reward mint, LiteSVM 0.10 tests.

## Accounts and seeds

| Account | Address | Owner / authority |
|---|---|---|
| Collection | new keypair, Core `CollectionV1` | update authority = `update_authority` PDA |
| `update_authority` | PDA `["update_authority", collection]` | no data; signs Core CPIs |
| `config` | PDA `["config", collection]` | stores admin, points_per_day, freeze_period_days, burn_bonus, bumps |
| Reward mint | PDA `["rewards", config]`, 6 decimals | mint authority = `config`, no freeze authority |
| Asset | new keypair, Core `AssetV1` | owner = user, update authority = `Collection(collection)` |
| User reward ATA | ATA(user, reward mint) | created on first payout |

Asset Attributes (authority-managed, authority `UpdateAuthority` = the PDA): `staked` ("true"/"false"),
`staked_at` (unix seconds), `last_claimed` (unix seconds).
Collection Attributes (authority-managed, authority `UpdateAuthority`): `total_staked` (decimal string).

Example config used in tests: points_per_day = 10 tokens (10,000,000 base units),
freeze_period_days = 2, burn_bonus = 1,000 tokens. DAY = 86,400 s.

## Rules

### R1. initialize (admin)
Creates the collection with UA = `update_authority` PDA and an Attributes plugin `total_staked = "0"`,
the config PDA and the reward mint PDA, in one instruction (so nobody can front-run `init_config`
for someone else's collection).
- must succeed: collection UA == PDA; collection Attributes has `total_staked = "0"`; config holds
  the admin and parameters; reward mint authority == config, decimals 6, supply 0.
- must fail: running initialize again for the same collection (account already in use).

### R2. mint_nft (admin only)
Admin signs; the asset joins the collection; owner = any given user.
- must succeed: admin mints to user; asset owner == user; UA == `Collection(collection)`.
- must fail: a non-admin signer (`has_one = admin`, 2001). Reason: burn pays a bonus, so open
  minting would let anyone mint, burn and print reward tokens without limit.

### R3. stake (owner)
Checks: signer == asset owner; asset UA == `Collection(collection)`; collection UA == PDA; asset
not already staked. Effects: asset Attributes `staked=true, staked_at=now, last_claimed=now`;
FreezeDelegate `{frozen: true}` and BurnDelegate added with authority `UpdateAuthority` (owner
signs the add, both are owner-managed); collection `total_staked` +1.
- must succeed: all effects above; a direct Core transfer by the owner now fails (frozen).
- must succeed: stake, unstake, transfer to a new owner, the new owner stakes again.
- must fail: signer is not the owner (InvalidOwner).
- must fail: asset from another collection, or the wrong collection account (InvalidCollection).
- must fail: staking an already staked asset (AlreadyStaked).

### R4. claim_rewards (owner, NFT stays staked)
Checks: owner; staked. days = floor((now - last_claimed) / DAY), must be >= 1 (NothingToClaim).
Effects: mint days x points_per_day to the owner's ATA (created if missing);
`last_claimed += days x DAY` (the leftover part of a day is kept, not lost); asset stays staked
and frozen; `total_staked` unchanged.
- must succeed: stake at t0, claim at t0 + 3.5 days: 30 tokens; asset still frozen and staked.
- must succeed: then claim at t0 + 4 days: 10 tokens (the half day carried over).
- must fail: second claim right after a claim (NothingToClaim) = no double claim.
- must fail: claim before one full day (NothingToClaim).
- must fail: non-owner (InvalidOwner); asset never staked or already unstaked (NotStaked);
  wrong collection (InvalidCollection).

### R5. unstake (owner)
Checks: owner; staked; now - staked_at >= freeze_period_days x DAY (FreezePeriodNotElapsed).
Effects: mint pending full days since last_claimed (skip the CPI if 0); `staked=false`;
thaw (PDA updates FreezeDelegate), then the owner removes FreezeDelegate and BurnDelegate, so no
delegate is left on an unstaked NFT; `total_staked` -1.
- must succeed: after 2 days: 20 tokens minted, plugins gone, owner can transfer through Core,
  `total_staked` back to its old value.
- must fail: before the freeze period (FreezePeriodNotElapsed).
- must fail: non-owner (InvalidOwner); unstake twice (NotStaked).

### R6. burn_staked_nft (owner, burn-to-earn)
Checks: owner; staked. No freeze period (the NFT is destroyed, which is its own cost).
Effects: mint pending full days + burn_bonus; thaw (PDA); Core `BurnV1` with authority = PDA
(BurnDelegate approves it; a frozen asset cannot be burned, Core rejects); `total_staked` -1.
The asset account is left as 1 byte (`Key::Uninitialized`); the rent refund goes to the payer (owner).
- must succeed: stake, wait 1 day, burn: 10 + 1,000 tokens; asset data length 1; counter -1.
- must fail: non-owner (InvalidOwner); not staked (NotStaked).
- must fail: after the burn, claim_rewards, unstake and burn_staked_nft on that asset all fail
  (it is no longer an asset), so rewards cannot be claimed again.

### R7. total_staked counter (collection Attributes)
- must succeed: `"0"` right after initialize.
- must succeed (invariant): after any sequence it equals the number of currently staked assets
  (stake 3, claim, unstake 1, burn 1 -> "1").
- must fail: decrement below zero returns Underflow (unit test of the counter helper; no
  instruction path can reach it).
- must fail: anyone other than the PDA updating it: a direct Core `UpdateCollectionPluginV1`
  signed by the admin or a user is rejected by Core.
- must succeed: staking an asset of collection A never changes collection B's counter.

### R8. Account substitution
- must fail: a fake Core program account (ConstraintAddress 2012).
- must fail: a config or reward mint that is not the PDA for this collection (ConstraintSeeds 2006).

## Task 2 (optional): Oracle time-based transfer

Kept separate from Task 1: new instructions in `src/instructions/oracle/`, tests in
`tests/oracle.rs`; `initialize` is unchanged (the assignment allows adding the Oracle later).
Hours: open 09:00 to 17:00 UTC. s = now mod 86,400. Open when 32,400 <= s < 61,200.
Crank window: the first 300 s after 09:00 or after 17:00.

### R9. init_oracle (admin)
Creates the oracle PDA `["oracle", collection]` (Anchor account; bytes 8..13 are
`OracleValidation::V1 { create: Pass, transfer, burn: Pass, update: Pass }`, transfer = Pass if
open now else Rejected), the crank vault PDA `["crank_vault", collection]` funded by the admin,
and adds an Oracle external plugin adapter to the collection with the update-authority PDA:
base_address = oracle PDA, results_offset = Anchor, lifecycle check Transfer only with
CAN_REJECT (flag 0x4).
- must succeed: collection lists one Oracle with base_address = oracle PDA and offset Anchor;
  oracle bytes match the current hour; vault holds the funding.
- must fail: non-admin signer (2001); a second init_oracle for the same collection.

### R10. crank_oracle (permissionless)
Sets transfer = Pass inside hours, Rejected outside. Pays `crank_reward` lamports from the vault
to the caller only if the crank CHANGED the state AND now is inside a crank window AND the vault
stays rent-exempt after paying. Never errors just because there is nothing to do.
- must succeed: init at 08:00 (Rejected), crank at 09:01: Pass, caller gets the reward.
- must succeed: crank at 17:02 after a day of Pass: Rejected, reward paid.
- must succeed (no reward): crank again right after a paid crank (no change).
- must succeed (no reward): crank at 12:00 when already Pass.
- must succeed (no reward): stale state fixed outside a window (init 08:00, crank 11:00: Pass, no reward).
- must succeed (no reward): vault would drop below rent-exempt: state flips, nothing paid.

Note (enforcement is eventual): Core reads the oracle's STORED result, so between a boundary and
the next crank the old result applies (a stale Pass lets transfers through after 17:00, a stale
Rejected blocks them after 09:00). The crank reward exists to keep that gap short; the vault
cannot be refilled or the reward changed after init_oracle (open risk). Tested in
`ov_stale_pass_state_still_lets_transfers_through_until_cranked`.

### R11. transfer_nft (owner)
Our instruction calls Core `TransferV1` with the oracle PDA as a remaining account.
- must succeed: inside hours (Pass) the owner transfers to a new owner.
- must fail: outside hours (Rejected) Core rejects; owner unchanged.
- must fail: a staked (frozen) NFT cannot be transferred even inside hours.
- must fail: a direct Core transfer without the oracle account (Core needs the account).
- must succeed: Task 1 flows (stake, claim, unstake, burn) still work on a collection with the
  Oracle, inside and outside hours (the Oracle only checks Transfer).
