use anchor_lang::prelude::*;

pub mod constants;
pub mod errors;
pub mod helpers;
pub mod instructions;
pub mod state;

use instructions::*;

declare_id!("ASRVfPVVTktfyTgNTpAaVt9FcEHBfcH2e1AFCTUXNBB2");

#[program]
pub mod core_staking {
    use super::*;

    /// Creates the Core collection (with the `total_staked` attribute), the config PDA and
    /// the reward mint in one instruction.
    pub fn initialize(
        ctx: Context<Initialize>,
        name: String,
        uri: String,
        points_per_day: u64,
        freeze_period_days: u16,
        burn_bonus: u64,
    ) -> Result<()> {
        ctx.accounts
            .initialize(name, uri, points_per_day, freeze_period_days, burn_bonus, &ctx.bumps)
    }

    /// Admin mints a Core asset into the collection for `owner`.
    pub fn mint_nft(ctx: Context<MintNft>, name: String, uri: String) -> Result<()> {
        ctx.accounts.mint_nft(name, uri)
    }

    pub fn stake(ctx: Context<Stake>) -> Result<()> {
        ctx.accounts.stake()
    }

    /// Mint the full days earned since the last claim; the asset stays staked and frozen.
    pub fn claim_rewards(ctx: Context<StakeAction>) -> Result<()> {
        ctx.accounts.claim_rewards()
    }

    pub fn unstake(ctx: Context<StakeAction>) -> Result<()> {
        ctx.accounts.unstake()
    }

    /// Burn-to-earn: pending rewards plus the one-time burn bonus, then the asset is burned.
    pub fn burn_staked_nft(ctx: Context<StakeAction>) -> Result<()> {
        ctx.accounts.burn_staked_nft()
    }

    // ---- Task 2: Oracle time-based transfer ----

    /// Admin: creates the oracle PDA and the crank vault and adds the Oracle adapter
    /// (Transfer, CAN_REJECT) to the collection.
    pub fn init_oracle(ctx: Context<InitOracle>, crank_reward: u64, vault_funding: u64) -> Result<()> {
        ctx.accounts.init_oracle(crank_reward, vault_funding, &ctx.bumps)
    }

    /// Permissionless: syncs the Transfer result with the clock; pays a reward only for a
    /// state change made near the 09:00 / 17:00 UTC boundary.
    pub fn crank_oracle(ctx: Context<CrankOracle>) -> Result<()> {
        ctx.accounts.crank_oracle()
    }

    /// Owner transfers the NFT through Core with the oracle as a remaining account.
    pub fn transfer_nft(ctx: Context<TransferNft>) -> Result<()> {
        ctx.accounts.transfer_nft()
    }
}
